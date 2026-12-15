//! The system capture on Linux: a PipeWire capture stream on the sink Mumcord plays to
//! (specs/20, section 6.3).
//!
//! The stream asks for the sink's sound (`stream.capture.sink`) as 48 kHz mono, so PipeWire
//! mixes down and converts. Without a target the session manager links it to the default sink
//! and moves it when the default changes; with a target it stays on that sink. Sound mixers
//! list it as a recording stream named "Mumcord echo reference".
//!
//! The PipeWire loop runs on its own thread. Its process callback only cuts samples into 10 ms
//! frames on the lock-free ring: no allocation, locks, I/O or logging.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use mumcord_codec::SAMPLE_RATE;
use mumcord_codec::dsp::EchoRefProducer;
use pipewire as pw;
use pw::context::ContextRc;
use pw::core::CoreRc;
use pw::main_loop::MainLoopRc;
use pw::properties::PropertiesBox;
use pw::spa;
use pw::stream::{StreamFlags, StreamRc, StreamState};

use super::{CaptureError, CaptureUnavailable, Framer, Lost, Running, Shared};
use crate::io::sound_server::ID_PREFIX;

/// How long connecting and opening the stream may take.
const START_TIMEOUT: Duration = Duration::from_secs(3);
/// What sound mixers show for the stream.
const STREAM_NAME: &str = "Mumcord echo reference";

/// Whether a PipeWire daemon answers. libpipewire itself is always linked; what can be missing
/// is the running daemon, e.g. on a PulseAudio-only system.
pub(super) fn running() -> bool {
    connect().is_ok()
}

fn connect() -> Result<(MainLoopRc, CoreRc), pw::Error> {
    pw::init();
    let mainloop = MainLoopRc::new(None)?;
    let context = ContextRc::new(&mainloop, None)?;
    let core = context.connect_rc(None)?;
    Ok((mainloop, core))
}

/// The PipeWire node a device id of the device list names. Ids of the ALSA host (no sound
/// server list) name no node; the capture then follows the default sink.
fn target_node(output: Option<&str>) -> Option<&str> {
    output?
        .strip_prefix(ID_PREFIX)
        .filter(|node| !node.is_empty())
}

struct PipeWireCapture {
    quit: pw::channel::Sender<()>,
    thread: JoinHandle<Option<EchoRefProducer>>,
}

impl Running for PipeWireCapture {
    fn close(self: Box<Self>) -> Option<EchoRefProducer> {
        // The loop may already be gone after a failure; joining still returns the ring end.
        let _ = self.quit.send(());
        self.thread.join().ok().flatten()
    }
}

pub(super) fn open(
    framer: Box<Framer>,
    output: Option<&str>,
) -> Result<Box<dyn Running>, (Box<Framer>, CaptureError)> {
    let target = target_node(output).map(str::to_owned);
    let (quit, quit_rx) = pw::channel::channel();
    let (ready, ready_rx) = mpsc::sync_channel(1);
    // The framer follows the thread through a channel, so a failed spawn does not lose it.
    let (hand_over, handed) = mpsc::sync_channel::<Box<Framer>>(1);
    let spawned = std::thread::Builder::new()
        .name("mumcord-echo-ref".into())
        .spawn(move || {
            let framer = handed.recv().ok()?;
            let shared = framer.shared.clone();
            let framer = Rc::new(RefCell::new(*framer));
            if let Err(error) = run(&framer, &shared, target.as_deref(), quit_rx, &ready) {
                // After `ready` reported success this tells the owner the capture has ended.
                shared.fail(error);
                let _ = ready.send(Err(error));
            }
            // Every listener is gone once `run` returned, so this is the last reference.
            Rc::try_unwrap(framer)
                .ok()
                .map(|framer| framer.into_inner().into_producer())
        });
    let Ok(thread) = spawned else {
        return Err((framer, CaptureError::OpenFailed));
    };
    if let Err(mpsc::SendError(framer)) = hand_over.send(framer) {
        return Err((framer, CaptureError::OpenFailed));
    }
    let capture = Box::new(PipeWireCapture { quit, thread });
    let started = ready_rx
        .recv_timeout(START_TIMEOUT)
        .unwrap_or(Err(CaptureError::OpenFailed));
    match started {
        Ok(()) => Ok(capture),
        Err(error) => {
            let shared = Arc::new(Shared::default());
            match capture.close() {
                Some(producer) => Err((Box::new(Framer::new(producer, shared)), error)),
                // The thread panicked and the ring end is lost; the caller cannot retry, and
                // has nothing to retry with. Reported as a capture that runs but has failed.
                None => Ok(Box::new(Lost)),
            }
        }
    }
}

/// The capture thread: connects, opens the stream, reports `ready` and runs until told to quit
/// or PipeWire goes away.
fn run(
    framer: &Rc<RefCell<Framer>>,
    shared: &Arc<Shared>,
    target: Option<&str>,
    quit: pw::channel::Receiver<()>,
    ready: &mpsc::SyncSender<Result<(), CaptureError>>,
) -> Result<(), CaptureError> {
    let (mainloop, core) =
        connect().map_err(|_| CaptureError::Unavailable(CaptureUnavailable::NoPipeWire))?;
    let broken = |_: pw::Error| CaptureError::OpenFailed;
    let stream = StreamRc::new(core.clone(), STREAM_NAME, capture_props(target)).map_err(broken)?;

    let _quit = quit.attach(mainloop.loop_(), {
        let mainloop = mainloop.downgrade();
        move |()| {
            if let Some(mainloop) = mainloop.upgrade() {
                mainloop.quit();
            }
        }
    });
    let stop = Rc::new({
        let (mainloop, shared) = (mainloop.downgrade(), shared.clone());
        move |error: CaptureError| {
            shared.fail(error);
            if let Some(mainloop) = mainloop.upgrade() {
                mainloop.quit();
            }
        }
    });
    let _core_listener = core
        .add_listener_local()
        .error({
            let stop = stop.clone();
            move |id, _, _, _| {
                if id == pw::core::PW_ID_CORE {
                    stop(CaptureError::ServerLost);
                }
            }
        })
        .register();
    let _stream_listener = stream
        .add_local_listener_with_user_data(framer.clone())
        .state_changed(move |_, _, _, new| {
            if matches!(new, StreamState::Error(_)) {
                stop(CaptureError::StreamError);
            }
        })
        .process(|stream, framer| {
            // Real-time path: no allocation, locks, I/O or logging.
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            let chunk = data.chunk();
            let (offset, size) = (chunk.offset() as usize, chunk.size() as usize);
            let Some(bytes) = data.data().and_then(|d| d.get(offset..offset + size)) else {
                return;
            };
            // Only this loop's thread touches the framer, so the borrow never fails.
            if let Ok(mut framer) = framer.try_borrow_mut() {
                framer.push_mono_le(bytes);
            }
        })
        .register()
        .map_err(broken)?;
    let format = format_pod().ok_or(CaptureError::OpenFailed)?;
    let pod = spa::pod::Pod::from_bytes(&format).ok_or(CaptureError::OpenFailed)?;
    stream
        .connect(
            spa::utils::Direction::Input,
            None,
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
            &mut [pod],
        )
        .map_err(broken)?;
    // The receiver is gone when the start timed out; the owner then closes this capture.
    let _ = ready.send(Ok(()));
    mainloop.run();
    Ok(())
}

fn capture_props(target: Option<&str>) -> PropertiesBox {
    let mut props = PropertiesBox::new();
    props.insert("media.type", "Audio");
    props.insert("media.category", "Capture");
    props.insert("node.name", "mumcord-echo-reference");
    props.insert("node.description", STREAM_NAME);
    // The sound the sink plays, not a microphone.
    props.insert("stream.capture.sink", "true");
    if let Some(target) = target {
        props.insert("target.object", target);
    }
    props
}

/// 48 kHz mono f32: PipeWire mixes down and converts whatever the sink runs at.
fn format_pod() -> Option<Vec<u8>> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(SAMPLE_RATE);
    info.set_channels(1);
    let mut position = [0; spa::sys::SPA_AUDIO_MAX_CHANNELS as usize];
    position[0] = spa::sys::SPA_AUDIO_CHANNEL_MONO;
    info.set_position(position);
    let object = spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(object),
    )
    .ok()
    .map(|(cursor, _)| cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sound_server_ids_name_a_node() {
        assert_eq!(target_node(None), None);
        assert_eq!(
            target_node(Some("pipewire:alsa_output.pci-0000_08_00.1.hdmi-stereo")),
            Some("alsa_output.pci-0000_08_00.1.hdmi-stereo")
        );
        assert_eq!(target_node(Some("alsa:default")), None);
        assert_eq!(target_node(Some("pipewire:")), None);
    }

    #[test]
    fn the_stream_asks_for_the_sinks_sound_and_follows_a_target() {
        let props = capture_props(None);
        assert_eq!(props.get("stream.capture.sink"), Some("true"));
        assert_eq!(props.get("media.category"), Some("Capture"));
        assert_eq!(props.get("node.description"), Some(STREAM_NAME));
        assert_eq!(
            props.get("target.object"),
            None,
            "no target follows the default sink"
        );
        let targeted = capture_props(Some("alsa_output.pci"));
        assert_eq!(targeted.get("target.object"), Some("alsa_output.pci"));
    }

    #[test]
    fn the_format_request_is_a_serialized_pod() {
        let bytes = format_pod().expect("pod serializes");
        assert!(!bytes.is_empty());
        assert!(
            spa::pod::Pod::from_bytes(&bytes).is_some(),
            "it parses back"
        );
    }

    /// Without a daemon the open reports why and hands the ring end back; with one it runs and
    /// closing returns the ring end. Either way the ring end is never lost.
    #[test]
    fn opening_never_loses_the_ring_end() {
        let (producer, _consumer) = mumcord_codec::dsp::echo_reference();
        let framer = Box::new(Framer::new(producer, Arc::new(Shared::default())));
        match open(framer, None) {
            Ok(running) => assert!(running.close().is_some()),
            Err((framer, error)) => {
                assert!(matches!(
                    error,
                    CaptureError::Unavailable(CaptureUnavailable::NoPipeWire)
                        | CaptureError::OpenFailed
                ));
                drop(framer.into_producer());
            }
        }
    }
}
