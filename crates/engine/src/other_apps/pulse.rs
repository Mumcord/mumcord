//! Linux: other applications' playback streams through the PulseAudio protocol, which PipeWire
//! answers through `pipewire-pulse` (FR-28.18). A plain blocking connection with timeouts on the
//! worker thread; the `pulseaudio` crate's protocol types do the encoding.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use pulseaudio::protocol::{self, ChannelVolume, Command, Prop, Volume};

use super::{Backend, Stream};

/// How long the sound server may take for one request (FR-28.17).
const TIMEOUT: Duration = Duration::from_secs(1);
/// The client's process id as PipeWire checked it on the socket (not what the app claims).
const SECURE_PID: &CStr = c"pipewire.sec.pid";
/// How long the list of Mumcord's own child processes is reused.
const OWN_PROCESSES_TTL: Duration = Duration::from_secs(5);

/// Whether a PulseAudio protocol socket (PipeWire or PulseAudio) is there.
pub(super) fn server_present() -> bool {
    pulseaudio::socket_path_from_env().is_some()
}

pub(super) struct Pulse {
    socket: BufReader<UnixStream>,
    version: u16,
    seq: u32,
    /// A request failed in a way that leaves the connection out of step; reconnect.
    broken: bool,
    own: Option<(Instant, HashSet<u32>)>,
}

impl Pulse {
    pub(super) fn connect() -> Result<Self, String> {
        let path = pulseaudio::socket_path_from_env().ok_or("no PulseAudio protocol socket")?;
        let socket = UnixStream::connect(path).map_err(|e| e.to_string())?;
        let cookie = pulseaudio::cookie_path_from_env()
            .and_then(|p| std::fs::read(p).ok())
            .unwrap_or_default();
        Self::handshake(socket, cookie)
    }

    /// Authenticates on a connected socket and names the client.
    fn handshake(socket: UnixStream, cookie: Vec<u8>) -> Result<Self, String> {
        socket
            .set_read_timeout(Some(TIMEOUT))
            .and_then(|()| socket.set_write_timeout(Some(TIMEOUT)))
            .map_err(|e| e.to_string())?;
        let mut pulse = Self {
            socket: BufReader::new(socket),
            version: protocol::MAX_VERSION,
            seq: 0,
            broken: false,
            own: None,
        };
        let auth: protocol::AuthReply = pulse.request(&Command::Auth(protocol::AuthParams {
            version: protocol::MAX_VERSION,
            supports_shm: false,
            supports_memfd: false,
            cookie,
        }))?;
        pulse.version = protocol::MAX_VERSION.min(auth.version);
        let mut props = protocol::Props::new();
        props.set(Prop::ApplicationName, c"Mumcord");
        if let Ok(pid) = CString::new(std::process::id().to_string()) {
            props.set(Prop::ApplicationProcessId, pid);
        }
        let _: protocol::SetClientNameReply = pulse.request(&Command::SetClientName(props))?;
        Ok(pulse)
    }

    fn send(&mut self, command: &Command) -> Result<u32, String> {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        protocol::write_command_message(self.socket.get_mut(), seq, command, self.version)
            .map_err(|e| self.fail(e))?;
        Ok(seq)
    }

    fn request<R: protocol::CommandReply>(&mut self, command: &Command) -> Result<R, String> {
        let seq = self.send(command)?;
        let (reply_seq, reply) = protocol::read_reply_message::<R>(&mut self.socket, self.version)
            .map_err(|e| self.fail(e))?;
        if reply_seq != seq {
            self.broken = true;
            return Err("sound server answered out of order".into());
        }
        Ok(reply)
    }

    fn fail(&mut self, error: protocol::ProtocolError) -> String {
        // The server's own error reply leaves the connection in step; anything else does not.
        if !matches!(error, protocol::ProtocolError::ServerError(_)) {
            self.broken = true;
        }
        error.to_string()
    }

    /// Mumcord and every process it started (its WebView with the watch-party video, helper
    /// processes): their streams are never lowered (FR-28.9).
    fn own_processes(&mut self) -> HashSet<u32> {
        match &self.own {
            Some((at, own)) if at.elapsed() < OWN_PROCESSES_TTL => own.clone(),
            _ => {
                let own = own_processes();
                self.own = Some((Instant::now(), own.clone()));
                own
            }
        }
    }
}

impl Backend for Pulse {
    fn streams(&mut self) -> Result<Vec<Stream>, String> {
        if self.broken {
            return Err("sound server connection lost".into());
        }
        let inputs: protocol::SinkInputInfoList = self.request(&Command::GetSinkInputInfoList)?;
        // Native PipeWire streams (cpal, browsers) carry the process only on their client.
        let clients: protocol::ClientInfoList = self.request(&Command::GetClientInfoList)?;
        let clients: HashMap<u32, protocol::Props> =
            clients.into_iter().map(|c| (c.index, c.props)).collect();
        let own = self.own_processes();
        Ok(inputs
            .into_iter()
            .filter(|i| i.has_volume && i.volume_writable)
            .filter_map(|input| {
                let client = input.client_index.and_then(|i| clients.get(&i));
                let find = |key: &CStr| {
                    get(&input.props, key).or_else(|| client.and_then(|c| get(c, key)))
                };
                // The pid the sound server checked itself comes first; the one the app
                // claims is the fallback.
                let pid = client
                    .and_then(|c| get(c, SECURE_PID))
                    .or_else(|| find(Prop::ApplicationProcessId.to_c_str()))
                    .and_then(|p| p.parse::<u32>().ok());
                if pid.is_some_and(|pid| own.contains(&pid)) {
                    return None;
                }
                let program = find(Prop::ApplicationProcessBinary.to_c_str()).unwrap_or_default();
                let name = find(Prop::ApplicationName.to_c_str())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| program.clone());
                let app_key = if program.is_empty() {
                    name.clone()
                } else {
                    program.clone()
                };
                Some(Stream {
                    id: format!("{}:{}", input.index, pid.unwrap_or(0)),
                    app_key,
                    name,
                    program,
                    playing: !input.corked,
                    volume: input
                        .cvolume
                        .channels()
                        .iter()
                        .map(|v| to_linear(*v))
                        .collect(),
                })
            })
            .collect())
    }

    fn set_volume(&mut self, stream: &Stream, volume: &[f64]) -> Result<(), String> {
        if self.broken {
            return Err("sound server connection lost".into());
        }
        let index = stream
            .id
            .split(':')
            .next()
            .and_then(|i| i.parse::<u32>().ok())
            .ok_or("bad stream id")?;
        let mut channels = ChannelVolume::empty();
        for v in volume {
            channels.push(from_linear(*v));
        }
        let seq = self.send(&Command::SetSinkInputVolume(
            protocol::SetStreamVolumeParams {
                index,
                volume: channels,
            },
        ))?;
        let reply_seq = protocol::read_ack_message(&mut self.socket).map_err(|e| self.fail(e))?;
        if reply_seq != seq {
            self.broken = true;
            return Err("sound server answered out of order".into());
        }
        Ok(())
    }
}

/// PulseAudio volumes are cubic: `NORM` is full volume, the amplitude is `(v / NORM)³`.
fn to_linear(volume: Volume) -> f64 {
    (f64::from(volume.as_u32()) / f64::from(Volume::NORM.as_u32())).powi(3)
}

fn from_linear(linear: f64) -> Volume {
    let raw = (linear.max(0.0).cbrt() * f64::from(Volume::NORM.as_u32())).round();
    // In range: the cube root of a gain up to the stream's own (at most 1.5 × NORM in
    // practice) stays far below u32::MAX.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Volume::from_u32_clamped(raw as u32)
}

fn get(props: &protocol::Props, key: &CStr) -> Option<String> {
    props
        .get_bytes(key)
        .and_then(|bytes| CStr::from_bytes_until_nul(bytes).ok())
        .map(|s| s.to_string_lossy().into_owned())
}

/// The own process and all its descendants, from `/proc`.
fn own_processes() -> HashSet<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            if let Some(ppid) = std::fs::read_to_string(entry.path().join("stat"))
                .ok()
                .as_deref()
                .and_then(parent_pid)
            {
                children.entry(ppid).or_default().push(pid);
            }
        }
    }
    descendants(std::process::id(), &children)
}

/// The parent pid from `/proc/<pid>/stat`: the fourth field, after the name in parentheses
/// (which may itself contain spaces and parentheses).
fn parent_pid(stat: &str) -> Option<u32> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(1)?.parse().ok()
}

fn descendants(root: u32, children: &HashMap<u32, Vec<u32>>) -> HashSet<u32> {
    let mut out = HashSet::from([root]);
    let mut queue = vec![root];
    while let Some(pid) = queue.pop() {
        for child in children.get(&pid).into_iter().flatten() {
            if out.insert(*child) {
                queue.push(*child);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use pulseaudio::protocol::{
        AuthReply, ClientInfo, ClientInfoList, PulseError, SetClientNameReply, SinkInputInfo,
        SinkInputInfoList,
    };

    use super::*;

    const V: u16 = protocol::MAX_VERSION;

    /// A sound server on the other end of a socket pair. It authenticates and names the client
    /// like PipeWire does and hands every later request to `answer`.
    fn serve(mut answer: impl FnMut(&mut UnixStream, u32, Command) + Send + 'static) -> Pulse {
        let (client, server) = UnixStream::pair().expect("pair");
        std::thread::spawn(move || {
            let mut writer = server.try_clone().expect("clone");
            let mut reader = BufReader::new(server);
            while let Ok((seq, command)) = protocol::read_command_message(&mut reader, V) {
                match command {
                    Command::Auth(_) => {
                        let reply = AuthReply {
                            version: V,
                            ..AuthReply::default()
                        };
                        protocol::write_reply_message(&mut writer, seq, &reply, V).expect("auth");
                    }
                    Command::SetClientName(_) => {
                        let reply = SetClientNameReply { client_id: 1 };
                        protocol::write_reply_message(&mut writer, seq, &reply, V).expect("name");
                    }
                    other => answer(&mut writer, seq, other),
                }
            }
        });
        Pulse::handshake(client, Vec::new()).expect("handshake")
    }

    fn props(pairs: &[(&CStr, &str)]) -> protocol::Props {
        let mut props = protocol::Props::new();
        for (key, value) in pairs {
            let value = CString::new(*value).expect("value");
            props.set_bytes(*key, value.as_bytes_with_nul());
        }
        props
    }

    fn input(index: u32, client: Option<u32>, pairs: &[(&CStr, &str)]) -> SinkInputInfo {
        let mut cvolume = ChannelVolume::empty();
        cvolume.push(Volume::NORM);
        SinkInputInfo {
            index,
            client_index: client,
            has_volume: true,
            volume_writable: true,
            cvolume,
            props: props(pairs),
            ..SinkInputInfo::default()
        }
    }

    /// Answers the two list requests of `streams()` with these inputs and clients.
    fn lists(
        inputs: SinkInputInfoList,
        clients: ClientInfoList,
    ) -> impl FnMut(&mut UnixStream, u32, Command) + Send + 'static {
        move |w, seq, command| match command {
            Command::GetSinkInputInfoList => {
                protocol::write_reply_message(w, seq, &inputs, V).expect("inputs");
            }
            Command::GetClientInfoList => {
                protocol::write_reply_message(w, seq, &clients, V).expect("clients");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn streams_carry_the_checked_pid_and_the_names_of_their_app() {
        let name = Prop::ApplicationName.to_c_str();
        let binary = Prop::ApplicationProcessBinary.to_c_str();
        let claimed = Prop::ApplicationProcessId.to_c_str();
        let own = std::process::id().to_string();
        let mut corked = input(6, None, &[(name, "  "), (binary, "mpv")]);
        corked.corked = true;
        let mut fixed = input(8, None, &[(name, "Fixed")]);
        fixed.volume_writable = false;
        let inputs = vec![
            // The pid PipeWire checked wins over the one the app claims.
            input(5, Some(1), &[(claimed, "1111")]),
            corked,
            input(7, None, &[(name, "Game")]),
            fixed,
            input(9, None, &[(name, "Mumcord"), (claimed, &own)]),
        ];
        let clients = vec![ClientInfo {
            index: 1,
            props: props(&[(SECURE_PID, "4242"), (binary, "firefox"), (name, "Firefox")]),
            ..ClientInfo::default()
        }];
        let mut pulse = serve(lists(inputs, clients));
        let streams = pulse.streams().expect("streams");
        let got: Vec<_> = streams
            .iter()
            .map(|s| {
                (
                    s.id.as_str(),
                    s.app_key.as_str(),
                    s.name.as_str(),
                    s.program.as_str(),
                    s.playing,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("5:4242", "firefox", "Firefox", "firefox", true),
                ("6:0", "mpv", "mpv", "mpv", false),
                ("7:0", "Game", "Game", "", true),
            ]
        );
        assert_eq!(streams[0].volume, vec![1.0]);
    }

    fn stream(id: &str) -> Stream {
        Stream {
            id: id.into(),
            app_key: "mpv".into(),
            name: "mpv".into(),
            program: "mpv".into(),
            playing: true,
            volume: vec![1.0],
        }
    }

    #[test]
    fn set_volume_sends_the_cubic_volume_of_every_channel_to_the_stream() {
        let (tx, rx) = mpsc::channel();
        let mut pulse = serve(move |w, seq, command| {
            let Command::SetSinkInputVolume(params) = command else {
                panic!("unexpected {command:?}");
            };
            tx.send(params).expect("send");
            protocol::write_ack_message(w, seq).expect("ack");
        });
        pulse
            .set_volume(&stream("12:4242"), &[1.0, 0.125])
            .expect("set");
        let params = rx.recv().expect("params");
        assert_eq!(params.index, 12);
        assert_eq!(
            params.volume.channels(),
            [
                Volume::NORM,
                Volume::from_u32_clamped(Volume::NORM.as_u32() / 2)
            ]
        );
        assert_eq!(
            pulse.set_volume(&stream("x"), &[1.0]),
            Err("bad stream id".into())
        );
    }

    #[test]
    fn an_error_from_the_server_keeps_the_connection_usable() {
        let mut first = true;
        let mut pulse = serve(move |w, seq, command| {
            assert!(matches!(command, Command::SetSinkInputVolume(_)));
            if std::mem::take(&mut first) {
                protocol::write_error(w, seq, &PulseError::NoEntity).expect("error");
            } else {
                protocol::write_ack_message(w, seq).expect("ack");
            }
        });
        assert!(pulse.set_volume(&stream("1:0"), &[1.0]).is_err());
        assert!(!pulse.broken);
        assert_eq!(pulse.set_volume(&stream("1:0"), &[1.0]), Ok(()));
    }

    #[test]
    fn an_answer_out_of_order_breaks_the_connection() {
        let mut pulse = serve(|w, seq, _| {
            protocol::write_ack_message(w, seq.wrapping_add(7)).expect("ack");
        });
        assert_eq!(
            pulse.set_volume(&stream("1:0"), &[1.0]),
            Err("sound server answered out of order".into())
        );
        assert_eq!(
            pulse.set_volume(&stream("1:0"), &[1.0]),
            Err("sound server connection lost".into())
        );
        assert_eq!(pulse.streams(), Err("sound server connection lost".into()));

        let mut pulse = serve(|w, seq, _| {
            let empty: SinkInputInfoList = Vec::new();
            protocol::write_reply_message(w, seq + 1, &empty, V).expect("reply");
        });
        assert_eq!(
            pulse.streams(),
            Err("sound server answered out of order".into())
        );
        assert!(pulse.broken);
    }

    #[test]
    fn a_server_that_hangs_up_breaks_the_connection() {
        let mut pulse = serve(|w, _, _| {
            w.shutdown(std::net::Shutdown::Both).expect("shutdown");
        });
        assert!(pulse.streams().is_err());
        assert!(pulse.broken);
    }

    #[test]
    fn own_processes_contain_this_process_and_are_reused_for_a_while() {
        let mut pulse = serve(|_, _, _| {});
        let own = pulse.own_processes();
        assert!(own.contains(&std::process::id()));
        let at = pulse.own.as_ref().expect("cached").0;
        assert_eq!(pulse.own_processes(), own);
        assert_eq!(pulse.own.as_ref().expect("cached").0, at, "reused");
    }

    #[test]
    fn cubic_volumes_round_trip_exactly() {
        for raw in [0, 1, 20_000, 0x1_0000, 0x1_8000] {
            let v = Volume::from_u32_clamped(raw);
            assert_eq!(from_linear(to_linear(v)).as_u32(), raw);
        }
        assert!((to_linear(Volume::NORM) - 1.0).abs() < 1e-12);
        let lowered = from_linear(to_linear(Volume::NORM) * 0.3);
        assert!((to_linear(lowered) - 0.3).abs() < 1e-4);
    }

    #[test]
    fn the_parent_pid_survives_odd_process_names() {
        assert_eq!(parent_pid("123 (web (content) x) S 77 123 123 0"), Some(77));
        assert_eq!(parent_pid("garbage"), None);
    }

    #[test]
    fn descendants_include_grandchildren_only_of_the_root() {
        let children = HashMap::from([(1, vec![2, 3]), (2, vec![4]), (9, vec![10])]);
        assert_eq!(descendants(1, &children), HashSet::from([1, 2, 3, 4]));
    }
}
