//! Speech Dispatcher backend (Linux and FreeBSD): the service's own text protocol (SSIP) over
//! its socket in the user's session. No C library is linked, so Mumcord starts and works on
//! a computer without Speech Dispatcher; read aloud is then "not installed" (FR-22.47).

use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ssip_client_async::fifo::asynchronous_tokio::Builder;
use ssip_client_async::tokio::AsyncClient;
use ssip_client_async::{
    ClientName, ClientScope, MessageScope, NotificationType, OK_CLIENT_NAME_SET,
    OK_NOTIFICATION_SET, OK_RATE_SET, OK_RECEIVING_DATA, OK_VOICE_SET, OK_VOLUME_SET, Response,
};
use tokio::io::{BufReader, BufWriter};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::watch;

use crate::{
    Availability, CALL_TIMEOUT, Outcome, SPEAK_TIMEOUT, Unavailable, Utterance, Voice, timed,
};

type Client = AsyncClient<BufReader<OwnedReadHalf>, BufWriter<OwnedWriteHalf>>;

/// How long `speech-dispatcher --spawn` may take to start the service.
const SPAWN_TIMEOUT: Duration = Duration::from_secs(5);

/// The connection to Speech Dispatcher, opened on first use and again after a failure.
#[derive(Default)]
pub(crate) struct Dispatcher {
    client: Option<Client>,
    /// Voice set on the connection; `None` is the service's default.
    voice: Option<String>,
    /// The service's socket; `None` is the one in the user's runtime directory.
    socket: Option<PathBuf>,
    /// The program that starts the service; `None` is `speech-dispatcher`.
    spawner: Option<OsString>,
}

impl Dispatcher {
    pub(crate) async fn check(&mut self) -> Availability {
        // A fresh connection, so a service that was installed or restarted meanwhile is found.
        self.client = None;
        let result = self.voices().await;
        if result.is_err() {
            self.client = None;
        }
        result
    }

    async fn voices(&mut self) -> Availability {
        let client = self.connected().await?;
        let voices = timed(async {
            client.list_synthesis_voices().await.map_err(failed)?;
            client.receive_synthesis_voices().await.map_err(failed)
        })
        .await?;
        let voices: Vec<Voice> = voices
            .into_iter()
            .map(|v| Voice {
                language: language_tag(v.language.as_deref(), v.dialect.as_deref()),
                id: v.name.clone(),
                name: v.name,
            })
            .collect();
        if voices.is_empty() {
            return Err(Unavailable::NoVoice);
        }
        Ok(crate::sorted(voices))
    }

    /// The open connection, connecting (and starting the service) when there is none.
    async fn connected(&mut self) -> Result<&mut Client, Unavailable> {
        if self.client.is_none() {
            self.client = Some(connect(self.socket.as_deref(), self.spawner.as_deref()).await?);
            self.voice = None;
        }
        self.client.as_mut().ok_or(Unavailable::NotResponding)
    }

    pub(crate) async fn speak(
        &mut self,
        utterance: &Utterance,
        stop: &mut watch::Receiver<u64>,
    ) -> Outcome {
        // Going back to the default voice needs a fresh connection: SSIP has no "reset".
        if utterance.voice.is_none() && self.voice.is_some() {
            self.client = None;
        }
        match self.try_speak(utterance, stop).await {
            Ok(outcome) => outcome,
            Err(reason) => {
                self.client = None;
                Outcome::Failed(reason)
            }
        }
    }

    async fn try_speak(
        &mut self,
        utterance: &Utterance,
        stop: &mut watch::Receiver<u64>,
    ) -> Result<Outcome, Unavailable> {
        let wanted = utterance.voice.clone();
        let change_voice = wanted.is_some() && wanted != self.voice;
        let client = self.connected().await?;
        let message = timed(async {
            if let Some(voice) = wanted.as_deref().filter(|_| change_voice) {
                client
                    .set_synthesis_voice(ClientScope::Current, voice)
                    .await
                    .map_err(failed)?
                    .check_status(OK_VOICE_SET)
                    .await
                    .map_err(failed)?;
            }
            client
                .set_rate(ClientScope::Current, rate(utterance.speed_percent))
                .await
                .map_err(failed)?
                .check_status(OK_RATE_SET)
                .await
                .map_err(failed)?;
            client
                .set_volume(ClientScope::Current, volume(utterance.volume_percent))
                .await
                .map_err(failed)?
                .check_status(OK_VOLUME_SET)
                .await
                .map_err(failed)?;
            client
                .speak()
                .await
                .map_err(failed)?
                .check_status(OK_RECEIVING_DATA)
                .await
                .map_err(failed)?;
            client
                .send_lines(&[data_line(&utterance.text)])
                .await
                .map_err(failed)?;
            client.receive_message_id().await.map_err(failed)
        })
        .await?;
        if change_voice {
            self.voice = wanted;
        }
        let client = self.connected().await?;
        let message = message.to_string();
        let ended = async {
            let mut stopped = false;
            loop {
                tokio::select! {
                    response = client.receive() => match response.map_err(failed)? {
                        Response::EventEnd(id) if id.message == message => {
                            return Ok(if stopped { Outcome::Stopped } else { Outcome::Finished });
                        }
                        Response::EventCanceled(id) if id.message == message => {
                            return Ok(Outcome::Stopped);
                        }
                        // Answers to the cancel and events of earlier messages.
                        _ => {}
                    },
                    changed = stop.changed(), if !stopped => {
                        let _ = changed;
                        stopped = true;
                        // `self` is only this connection's messages: a screen reader using the
                        // same service is never cut off.
                        client.cancel(MessageScope::Last).await.map_err(failed)?;
                    }
                }
            }
        };
        tokio::time::timeout(SPEAK_TIMEOUT, ended)
            .await
            .unwrap_or(Err(Unavailable::NotResponding))
    }
}

/// Connects to the session's socket, starting the service the documented way when it does
/// not run yet. A missing `speech-dispatcher` program means "not installed".
async fn connect(socket: Option<&Path>, spawner: Option<&OsStr>) -> Result<Client, Unavailable> {
    let client = match open(socket).await {
        Ok(client) => client,
        Err(_) => {
            spawn_service(spawner.unwrap_or(OsStr::new("speech-dispatcher"))).await?;
            open(socket).await.map_err(|error| {
                tracing::info!(kind = ?error.kind(), "Speech Dispatcher did not start");
                Unavailable::NotInstalled
            })?
        }
    };
    let mut client = client;
    timed(async {
        client
            .set_client_name(ClientName::new("user", "mumcord"))
            .await
            .map_err(failed)?
            .check_status(OK_CLIENT_NAME_SET)
            .await
            .map_err(failed)?;
        for kind in [NotificationType::End, NotificationType::Cancel] {
            client
                .set_notification(kind, true)
                .await
                .map_err(failed)?
                .check_status(OK_NOTIFICATION_SET)
                .await
                .map_err(failed)?;
        }
        Ok(())
    })
    .await?;
    Ok(client)
}

async fn open(socket: Option<&Path>) -> std::io::Result<Client> {
    let mut builder = Builder::default();
    if let Some(socket) = socket {
        builder.path(socket);
    }
    tokio::time::timeout(CALL_TIMEOUT, builder.build())
        .await
        .unwrap_or_else(|_| Err(std::io::Error::from(ErrorKind::TimedOut)))
}

async fn spawn_service(program: &OsStr) -> Result<(), Unavailable> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--spawn")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(SPAWN_TIMEOUT, command.status()).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) if error.kind() == ErrorKind::NotFound => Err(Unavailable::NotInstalled),
        Ok(Err(error)) => {
            tracing::info!(kind = ?error.kind(), "starting Speech Dispatcher failed");
            Err(Unavailable::NotInstalled)
        }
        Err(_) => Err(Unavailable::NotInstalled),
    }
}

/// Any protocol or socket error: the service stopped answering. The error text can carry the
/// service's answer, never message text, but only its kind is logged.
fn failed(error: ssip_client_async::ClientError) -> Unavailable {
    tracing::debug!(
        kind = match error {
            ssip_client_async::ClientError::Io(_) => "io",
            ssip_client_async::ClientError::Ssip(_) => "status",
            _ => "protocol",
        },
        "Speech Dispatcher request failed"
    );
    Unavailable::NotResponding
}

/// SSIP rate -100..100 with 0 as the voice's normal rate: 0.5× → -100, 1.0× → 0, 2.0× → 100.
fn rate(speed_percent: u16) -> i8 {
    let speed = i32::from(speed_percent.clamp(crate::MIN_SPEED_PERCENT, crate::MAX_SPEED_PERCENT));
    let rate = if speed < 100 {
        (speed - 100) * 2
    } else {
        speed - 100
    };
    i8::try_from(rate).unwrap_or(0)
}

/// SSIP volume -100..100: 0 % → -100, 50 % → 0, 100 % → 100.
fn volume(volume_percent: u8) -> i8 {
    let volume = i32::from(volume_percent.min(crate::MAX_VOLUME_PERCENT));
    i8::try_from(volume * 2 - 100).unwrap_or(0)
}

/// The text as one SSIP data line. Line breaks would start new lines and a line of only "."
/// would end the data early, so text can never smuggle protocol commands in.
fn data_line(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if line.starts_with('.') {
        format!(".{line}")
    } else {
        line
    }
}

fn language_tag(language: Option<&str>, dialect: Option<&str>) -> String {
    match (language, dialect) {
        (Some(language), Some(dialect)) if !dialect.is_empty() && dialect != "none" => {
            format!("{language}-{}", dialect.to_uppercase())
        }
        (Some(language), _) => language.to_owned(),
        (None, _) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_maps_to_the_ssip_rate_with_normal_at_zero() {
        assert_eq!(rate(50), -100);
        assert_eq!(rate(100), 0);
        assert_eq!(rate(150), 50);
        assert_eq!(rate(200), 100);
        assert_eq!(rate(10), -100);
        assert_eq!(rate(500), 100);
    }

    #[test]
    fn volume_maps_to_the_ssip_range() {
        assert_eq!(volume(0), -100);
        assert_eq!(volume(70), 40);
        assert_eq!(volume(100), 100);
        assert_eq!(volume(255), 100);
    }

    #[test]
    fn text_cannot_end_the_data_block_or_add_lines() {
        assert_eq!(data_line("."), "..");
        assert_eq!(data_line(".hi"), "..hi");
        assert_eq!(
            data_line("a\r\n.\r\nSET self RATE 100"),
            "a  .  SET self RATE 100"
        );
    }

    #[test]
    fn languages_get_their_dialect() {
        assert_eq!(language_tag(Some("en"), Some("us")), "en-US");
        assert_eq!(language_tag(Some("de"), Some("none")), "de");
        assert_eq!(language_tag(None, None), "");
    }
}

/// The service's protocol against a scripted SSIP server on a socket in a temporary directory.
#[cfg(test)]
mod protocol {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    use tokio::net::UnixListener;

    use super::*;
    use crate::{Backend, Speech};

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Ending {
        /// The message ends right after it was queued.
        End,
        /// Events of other messages come first.
        NoiseThenEnd,
        /// Nothing happens until the client cancels; then the cancel is reported.
        CanceledEvent,
        /// Nothing happens until the client cancels; the message then ends normally.
        EndAfterCancel,
        /// Nothing ever happens.
        Silence,
    }

    #[derive(Clone)]
    struct Script {
        voices: Vec<&'static str>,
        ending: Ending,
        /// A command starting like this is answered with an error status.
        refuse: Option<&'static str>,
        /// A command starting like this makes the server drop the connection.
        hang_up_on: Option<&'static str>,
    }

    impl Script {
        fn new(ending: Ending) -> Self {
            Self {
                voices: vec!["Zed\ten\tuk", "Anna\tde\tnone", "Plain"],
                ending,
                refuse: None,
                hang_up_on: None,
            }
        }
    }

    struct Server {
        _dir: tempfile::TempDir,
        socket: PathBuf,
        commands: Arc<Mutex<Vec<String>>>,
        connections: Arc<AtomicUsize>,
    }

    impl Server {
        fn commands(&self) -> Vec<String> {
            self.commands.lock().expect("log").clone()
        }

        fn dispatcher(&self) -> Dispatcher {
            Dispatcher {
                socket: Some(self.socket.clone()),
                spawner: Some("/nonexistent/speech-dispatcher".into()),
                ..Dispatcher::default()
            }
        }
    }

    fn start(script: Script) -> Server {
        let dir = tempfile::tempdir().expect("dir");
        let socket = dir.path().join("speechd.sock");
        let listener = UnixListener::bind(&socket).expect("bind");
        let commands = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(AtomicUsize::new(0));
        let next_message = Arc::new(AtomicUsize::new(1));
        tokio::spawn({
            let (commands, connections) = (commands.clone(), connections.clone());
            async move {
                while let Ok((stream, _)) = listener.accept().await {
                    connections.fetch_add(1, Ordering::SeqCst);
                    tokio::spawn(serve(
                        stream,
                        script.clone(),
                        commands.clone(),
                        next_message.clone(),
                    ));
                }
            }
        });
        Server {
            _dir: dir,
            socket,
            commands,
            connections,
        }
    }

    async fn serve(
        stream: tokio::net::UnixStream,
        script: Script,
        commands: Arc<Mutex<Vec<String>>>,
        next_message: Arc<AtomicUsize>,
    ) {
        let (read, mut write) = stream.into_split();
        let mut read = tokio::io::BufReader::new(read);
        let mut message = 0;
        loop {
            let mut line = String::new();
            if read.read_line(&mut line).await.unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end().to_owned();
            commands.lock().expect("log").push(line.clone());
            if script.hang_up_on.is_some_and(|p| line.starts_with(p)) {
                return;
            }
            let reply = if script.refuse.is_some_and(|p| line.starts_with(p)) {
                "300 ERR INTERNAL\r\n".to_owned()
            } else if line.starts_with("SET self CLIENT_NAME") {
                "208 OK CLIENT NAME SET\r\n".into()
            } else if line.starts_with("SET self NOTIFICATION") {
                "220 OK NOTIFICATION SET\r\n".into()
            } else if line.starts_with("LIST SYNTHESIS_VOICES") {
                let voices: String = script
                    .voices
                    .iter()
                    .map(|v| format!("249-{v}\r\n"))
                    .collect();
                format!("{voices}249 OK VOICE LIST SENT\r\n")
            } else if line.starts_with("SET self SYNTHESIS_VOICE") {
                "209 OK VOICE SET\r\n".into()
            } else if line.starts_with("SET self RATE") {
                "203 OK RATE SET\r\n".into()
            } else if line.starts_with("SET self VOLUME") {
                "218 OK VOLUME SET\r\n".into()
            } else if line == "SPEAK" {
                write
                    .write_all(b"230 OK RECEIVING DATA\r\n")
                    .await
                    .expect("write");
                loop {
                    let mut data = String::new();
                    read.read_line(&mut data).await.expect("data");
                    let data = data.trim_end().to_owned();
                    if data == "." {
                        break;
                    }
                    commands.lock().expect("log").push(format!("DATA {data}"));
                }
                message = next_message.fetch_add(1, Ordering::SeqCst);
                let mut reply = format!("225-{message}\r\n225 OK MESSAGE QUEUED\r\n");
                if script.ending == Ending::NoiseThenEnd {
                    reply += &format!("701-{message}\r\n701-0\r\n701 BEGIN\r\n");
                    reply += "702-9999\r\n702-0\r\n702 END\r\n";
                }
                if matches!(script.ending, Ending::End | Ending::NoiseThenEnd) {
                    reply += &format!("702-{message}\r\n702-0\r\n702 END\r\n");
                }
                reply
            } else if line.starts_with("CANCEL") {
                let mut reply = "213 OK CANCELED\r\n".to_owned();
                if script.ending == Ending::CanceledEvent {
                    reply += &format!("703-{message}\r\n703-0\r\n703 CANCELED\r\n");
                } else if script.ending == Ending::EndAfterCancel {
                    reply += &format!("702-{message}\r\n702-0\r\n702 END\r\n");
                }
                reply
            } else {
                "299 OK NOT IMPLEMENTED\r\n".into()
            };
            write.write_all(reply.as_bytes()).await.expect("write");
        }
    }

    fn utterance(text: &str, voice: Option<&str>) -> Utterance {
        Utterance {
            text: text.into(),
            voice: voice.map(str::to_owned),
            speed_percent: 150,
            volume_percent: 70,
        }
    }

    async fn speak(dispatcher: &mut Dispatcher, utterance: &Utterance) -> Outcome {
        let (_keep, mut stop) = watch::channel(0_u64);
        dispatcher.speak(utterance, &mut stop).await
    }

    #[tokio::test]
    async fn the_voices_come_sorted_with_their_language_tags() {
        let server = start(Script::new(Ending::End));
        let voices = server.dispatcher().check().await.expect("voices");
        let tags: Vec<_> = voices
            .iter()
            .map(|v| (v.id.as_str(), v.name.as_str(), v.language.as_str()))
            .collect();
        assert_eq!(
            tags,
            [
                ("Plain", "Plain", ""),
                ("Anna", "Anna", "de"),
                ("Zed", "Zed", "en-UK")
            ]
        );
        let commands = server.commands();
        assert!(commands[0].starts_with("SET self CLIENT_NAME user:mumcord"));
        assert!(
            commands
                .iter()
                .any(|c| c.starts_with("SET self NOTIFICATION end"))
        );
        assert!(
            commands
                .iter()
                .any(|c| c.starts_with("SET self NOTIFICATION cancel"))
        );
    }

    #[tokio::test]
    async fn a_service_without_voices_is_reported() {
        let mut script = Script::new(Ending::End);
        script.voices.clear();
        let server = start(script);
        assert_eq!(server.dispatcher().check().await, Err(Unavailable::NoVoice));
    }

    #[tokio::test]
    async fn every_check_connects_afresh() {
        let server = start(Script::new(Ending::End));
        let mut dispatcher = server.dispatcher();
        dispatcher.check().await.expect("first");
        dispatcher.check().await.expect("second");
        assert_eq!(server.connections.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_service_that_hangs_up_during_the_check_is_not_responding() {
        let mut script = Script::new(Ending::End);
        script.hang_up_on = Some("LIST");
        let server = start(script);
        assert_eq!(
            server.dispatcher().check().await,
            Err(Unavailable::NotResponding)
        );
    }

    #[tokio::test]
    async fn a_refused_client_name_is_not_responding() {
        let mut script = Script::new(Ending::End);
        script.refuse = Some("SET self CLIENT_NAME");
        let server = start(script);
        assert_eq!(
            server.dispatcher().check().await,
            Err(Unavailable::NotResponding)
        );
    }

    #[tokio::test]
    async fn speaking_sets_voice_rate_and_volume_then_sends_the_text() {
        let server = start(Script::new(Ending::End));
        let mut dispatcher = server.dispatcher();
        let first = utterance("Hello\r\n.\r\nthere", Some("Anna"));
        assert_eq!(speak(&mut dispatcher, &first).await, Outcome::Finished);
        assert_eq!(
            server.commands()[3..],
            [
                "SET self SYNTHESIS_VOICE Anna",
                "SET self RATE 50",
                "SET self VOLUME 40",
                "SPEAK",
                "DATA Hello  .  there",
            ]
        );
        // The same voice stays set on the connection.
        assert_eq!(speak(&mut dispatcher, &first).await, Outcome::Finished);
        let voice_sets = server
            .commands()
            .iter()
            .filter(|c| c.contains("SYNTHESIS_VOICE"))
            .count();
        assert_eq!(voice_sets, 1);
        assert_eq!(server.connections.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn the_default_voice_after_a_chosen_one_needs_a_new_connection() {
        let server = start(Script::new(Ending::End));
        let mut dispatcher = server.dispatcher();
        speak(&mut dispatcher, &utterance("a", Some("Anna"))).await;
        assert_eq!(
            speak(&mut dispatcher, &utterance("b", None)).await,
            Outcome::Finished
        );
        assert_eq!(server.connections.load(Ordering::SeqCst), 2);
        // Another voice is set on the open connection without reconnecting.
        speak(&mut dispatcher, &utterance("c", Some("Zed"))).await;
        speak(&mut dispatcher, &utterance("d", Some("Anna"))).await;
        assert_eq!(server.connections.load(Ordering::SeqCst), 2);
        let voices: Vec<_> = server
            .commands()
            .into_iter()
            .filter(|c| c.contains("SYNTHESIS_VOICE"))
            .collect();
        assert_eq!(voices.len(), 3);
        assert!(voices[2].ends_with("Anna"));
    }

    #[tokio::test]
    async fn events_of_other_messages_are_ignored() {
        let server = start(Script::new(Ending::NoiseThenEnd));
        let mut dispatcher = server.dispatcher();
        assert_eq!(
            speak(&mut dispatcher, &utterance("x", None)).await,
            Outcome::Finished
        );
    }

    #[tokio::test]
    async fn stopping_cancels_only_this_connections_last_message() {
        for ending in [Ending::CanceledEvent, Ending::EndAfterCancel] {
            let server = start(Script::new(ending));
            let mut dispatcher = server.dispatcher();
            // A stop that is already pending when the message is queued.
            let (tx, mut stop) = watch::channel(0_u64);
            tx.send_modify(|generation| *generation += 1);
            let outcome = dispatcher.speak(&utterance("x", None), &mut stop).await;
            assert_eq!(outcome, Outcome::Stopped);
            assert!(server.commands().contains(&"CANCEL self".to_owned()));
        }
    }

    #[tokio::test]
    async fn a_refused_setting_fails_the_utterance_and_the_next_one_reconnects() {
        let mut script = Script::new(Ending::End);
        script.refuse = Some("SET self RATE");
        let server = start(script);
        let mut dispatcher = server.dispatcher();
        let outcome = speak(&mut dispatcher, &utterance("x", None)).await;
        assert_eq!(outcome, Outcome::Failed(Unavailable::NotResponding));
        speak(&mut dispatcher, &utterance("x", None)).await;
        assert_eq!(server.connections.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_refused_voice_fails_the_utterance() {
        let mut script = Script::new(Ending::End);
        script.refuse = Some("SET self SYNTHESIS_VOICE");
        let server = start(script);
        let mut dispatcher = server.dispatcher();
        assert_eq!(
            speak(&mut dispatcher, &utterance("x", Some("Anna"))).await,
            Outcome::Failed(Unavailable::NotResponding)
        );
    }

    #[tokio::test]
    async fn a_service_that_hangs_up_while_speaking_fails_the_utterance() {
        let mut script = Script::new(Ending::Silence);
        script.hang_up_on = Some("SPEAK");
        let server = start(script);
        let mut dispatcher = server.dispatcher();
        assert_eq!(
            speak(&mut dispatcher, &utterance("x", None)).await,
            Outcome::Failed(Unavailable::NotResponding)
        );
    }

    #[tokio::test]
    async fn a_failed_cancel_fails_the_utterance() {
        let mut script = Script::new(Ending::Silence);
        script.hang_up_on = Some("CANCEL");
        let server = start(script);
        let mut dispatcher = server.dispatcher();
        let (tx, mut stop) = watch::channel(0_u64);
        tx.send_modify(|generation| *generation += 1);
        assert_eq!(
            dispatcher.speak(&utterance("x", None), &mut stop).await,
            Outcome::Failed(Unavailable::NotResponding)
        );
    }

    // Paused time makes the timeouts elapse at once; the server answers over a local socket,
    // so nothing else is pending when the clock jumps.
    #[tokio::test(start_paused = true)]
    async fn an_utterance_that_never_ends_times_out() {
        let server = start(Script::new(Ending::Silence));
        let mut dispatcher = server.dispatcher();
        assert_eq!(
            speak(&mut dispatcher, &utterance("x", None)).await,
            Outcome::Failed(Unavailable::NotResponding)
        );
    }

    #[tokio::test]
    async fn without_a_socket_and_without_the_program_it_is_not_installed() {
        let dir = tempfile::tempdir().expect("dir");
        let mut dispatcher = Dispatcher {
            socket: Some(dir.path().join("none.sock")),
            spawner: Some("/nonexistent/speech-dispatcher".into()),
            ..Dispatcher::default()
        };
        assert_eq!(dispatcher.check().await, Err(Unavailable::NotInstalled));
        assert_eq!(
            speak(&mut dispatcher, &utterance("x", None)).await,
            Outcome::Failed(Unavailable::NotInstalled)
        );
    }

    #[tokio::test]
    async fn a_program_that_starts_but_opens_no_socket_is_not_installed() {
        let dir = tempfile::tempdir().expect("dir");
        let mut dispatcher = Dispatcher {
            socket: Some(dir.path().join("none.sock")),
            spawner: Some("true".into()),
            ..Dispatcher::default()
        };
        assert_eq!(dispatcher.check().await, Err(Unavailable::NotInstalled));
    }

    #[tokio::test]
    async fn a_program_that_cannot_run_is_not_installed() {
        let dir = tempfile::tempdir().expect("dir");
        let not_executable = dir.path().join("speech-dispatcher");
        std::fs::write(&not_executable, "#!/bin/sh\n").expect("write");
        let mut dispatcher = Dispatcher {
            socket: Some(dir.path().join("none.sock")),
            spawner: Some(not_executable.into_os_string()),
            ..Dispatcher::default()
        };
        assert_eq!(dispatcher.check().await, Err(Unavailable::NotInstalled));
    }

    #[tokio::test(start_paused = true)]
    async fn a_program_that_never_returns_is_not_installed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("dir");
        let slow = dir.path().join("speech-dispatcher");
        std::fs::write(&slow, "#!/bin/sh\nexec sleep 600\n").expect("write");
        std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let mut dispatcher = Dispatcher {
            socket: Some(dir.path().join("none.sock")),
            spawner: Some(slow.into_os_string()),
            ..Dispatcher::default()
        };
        assert_eq!(dispatcher.check().await, Err(Unavailable::NotInstalled));
    }

    #[tokio::test]
    async fn the_worker_speaks_through_this_backend() {
        let server = start(Script::new(Ending::End));
        let speech = Speech::with_backend(
            &tokio::runtime::Handle::current(),
            Backend::Dispatcher(server.dispatcher()),
        );
        assert_eq!(speech.check().await.expect("voices").len(), 3);
        assert_eq!(speech.speak(utterance("x", None)).await, Outcome::Finished);
        assert!(matches!(Backend::system(), Backend::Dispatcher(_)));
    }

    #[test]
    fn errors_of_every_kind_count_as_not_responding() {
        use ssip_client_async::ClientError;
        let io = ClientError::Io(std::io::Error::from(ErrorKind::BrokenPipe));
        assert_eq!(failed(io), Unavailable::NotResponding);
        assert_eq!(failed(ClientError::TooFewLines), Unavailable::NotResponding);
    }
}

/// Talks to the real Speech Dispatcher of this computer at volume 0; run by hand with
/// `cargo test -p mumcord-speech -- --ignored`.
#[cfg(test)]
mod live {
    use super::*;

    #[tokio::test]
    #[ignore = "needs a running Speech Dispatcher"]
    async fn lists_voices_speaks_and_stops() {
        let mut dispatcher = Dispatcher::default();
        let voices = dispatcher.check().await.expect("voices");
        assert!(!voices.is_empty());
        let (stop_tx, mut stop) = watch::channel(0_u64);
        let utterance = Utterance {
            text: "Read aloud test".into(),
            voice: None,
            speed_percent: 200,
            volume_percent: 0,
        };
        assert_eq!(
            dispatcher.speak(&utterance, &mut stop).await,
            Outcome::Finished
        );
        let long = Utterance {
            text: "This is a long sentence that is stopped before its end. ".repeat(5),
            voice: Some(voices[0].id.clone()),
            ..utterance
        };
        stop.mark_unchanged();
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stop_tx.send_modify(|g| *g += 1);
            stop_tx
        });
        let started = std::time::Instant::now();
        assert_eq!(dispatcher.speak(&long, &mut stop).await, Outcome::Stopped);
        assert!(started.elapsed() < Duration::from_secs(3));
        drop(stopper.await);
    }
}
