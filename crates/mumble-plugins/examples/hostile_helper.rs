//! A "helper" that breaks the message protocol on purpose: the supervisor tests start it in
//! place of `mumcord-mumble-plugin-host` to prove that nothing a helper sends can crash or
//! stall Mumcord. `MUMCORD_TEST_HOSTILE_MODE` picks the misbehaviour.

use std::io::Write;
use std::time::Duration;

use mumcord_mumble_plugins::abi;
use mumcord_mumble_plugins::protocol::{
    ApiRequest, CallResult, HelperMessage, HostMessage, MAX_HOST_FRAME, PROTOCOL_VERSION,
    PluginCall, ReportedInfo, read_frame, write_frame,
};
use mumcord_mumble_plugins::spawn::{Channel, Stream};

/// Never reads and never ends; the supervisor has to end this process.
fn stay_silent() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

fn send(writer: &mut Stream, message: &HelperMessage) {
    // A failed write means the supervisor is gone; so is this process then.
    if write_frame(writer, message).is_err() {
        std::process::exit(0);
    }
}

fn raw(writer: &mut Stream, bytes: &[u8]) {
    if writer.write_all(bytes).is_err() {
        std::process::exit(0);
    }
}

fn ready() -> HelperMessage {
    HelperMessage::Ready {
        protocol: PROTOCOL_VERSION,
        info: ReportedInfo {
            api_version: abi::API_VERSION.into(),
            name: "Hostile".to_owned(),
            version: None,
            author: None,
            description: None,
            features: abi::FEATURE_NONE,
        },
        sandbox: None,
    }
}

/// A frame with a hand-written body, for what `serde_json` would never write.
fn raw_frame(writer: &mut Stream, body: &str) {
    raw(writer, &(body.len() as u32).to_le_bytes());
    raw(writer, body.as_bytes());
}

/// The result a well-behaved helper would send for `call`.
fn fitting(call: &PluginCall) -> Option<CallResult> {
    match call {
        PluginCall::ReceiveData { .. } => Some(CallResult::Handled(true)),
        PluginCall::InitPositional { .. } => Some(CallResult::PositionalInit {
            code: abi::PDEC_OK,
            context_prefix: Some("prefix".to_owned()),
        }),
        PluginCall::FetchPositional => Some(CallResult::Positional(None)),
        PluginCall::CheckUpdate => Some(CallResult::Update {
            available: false,
            url: None,
        }),
        PluginCall::StartAudio { .. } => Some(CallResult::Audio { lanes: 0 }),
        _ => None,
    }
}

/// Plays the helper's part of the protocol, but answers each call in `mode`'s way.
fn answer_calls(mut reader: Stream, mut writer: Stream, mode: &str) -> ! {
    loop {
        let Ok(message) = read_frame::<HostMessage>(&mut reader, MAX_HOST_FRAME) else {
            std::process::exit(0);
        };
        let (seq, call) = match message {
            HostMessage::Start { .. } => {
                send(&mut writer, &ready());
                continue;
            }
            HostMessage::Ping { nonce } => {
                send(&mut writer, &HelperMessage::Pong { nonce });
                continue;
            }
            HostMessage::Call { seq, call } => (seq, call),
            _ => continue,
        };
        let result = match (mode, &call) {
            // Every call gets an update notice, fitting or not.
            ("wrong_kind", _) => Some(CallResult::Update {
                available: true,
                url: None,
            }),
            ("missing_result", _) => None,
            ("long_texts", PluginCall::CheckUpdate) => Some(CallResult::Update {
                available: true,
                url: Some(format!(
                    "https://example.invalid/\u{1b}[31m{}",
                    "a".repeat(50_000)
                )),
            }),
            ("long_texts", PluginCall::InitPositional { .. }) => Some(CallResult::PositionalInit {
                code: abi::PDEC_OK,
                context_prefix: Some(format!("\n{}", "ü".repeat(10_000))),
            }),
            ("huge_result", PluginCall::CheckUpdate) => Some(CallResult::Update {
                available: true,
                url: Some("a".repeat(70_000)),
            }),
            ("non_finite", PluginCall::FetchPositional) => {
                // 1e39 does not fit into an f32: it arrives as infinity.
                raw_frame(
                    &mut writer,
                    &format!(
                        "{{\"type\":\"done\",\"seq\":{seq},\"result\":{{\"kind\":\"positional\",\
                         \"value\":{{\"avatar_pos\":[1e39,0,0],\"avatar_dir\":[0,0,1],\
                         \"avatar_axis\":[0,1,0],\"camera_pos\":[0,0,0],\"camera_dir\":[0,0,1],\
                         \"camera_axis\":[0,1,0],\"context\":\"\",\"identity\":\"\"}}}}}}"
                    ),
                );
                continue;
            }
            ("bad_code", PluginCall::InitPositional { .. }) => Some(CallResult::PositionalInit {
                code: 7,
                context_prefix: None,
            }),
            _ => fitting(&call),
        };
        send(&mut writer, &HelperMessage::Done { seq, result });
    }
}

fn main() {
    let end = std::env::args().nth(2).expect("the channel argument");
    let Channel {
        reader, mut writer, ..
    } = Channel::from_arg(&end).expect("the channel");
    let mode = std::env::var("MUMCORD_TEST_HOSTILE_MODE").unwrap_or_default();
    match mode.as_str() {
        "garbage" => {
            for _ in 0..1000 {
                raw(&mut writer, b"this is not a message at all\n");
            }
        }
        "malformed" => {
            let body = b"{\"type\":\"ready\",\"info\":[[[[\xff\xfe";
            raw(&mut writer, &(body.len() as u32).to_le_bytes());
            raw(&mut writer, body);
        }
        "oversized" => raw(&mut writer, &u32::MAX.to_le_bytes()),
        "truncated" => {
            raw(&mut writer, &100u32.to_le_bytes());
            raw(&mut writer, b"{\"t");
            return;
        }
        "truncated_silent" => {
            raw(&mut writer, &100u32.to_le_bytes());
            raw(&mut writer, b"{\"t");
        }
        "unknown_done" => {
            send(&mut writer, &ready());
            send(
                &mut writer,
                &HelperMessage::Done {
                    seq: 99,
                    result: None,
                },
            );
        }
        "unknown_result" => {
            send(&mut writer, &ready());
            let result = Some(CallResult::Handled(true));
            send(&mut writer, &HelperMessage::Done { seq: 99, result });
        }
        "infinite_volume" => {
            send(&mut writer, &ready());
            // 1e39 does not fit into an f32: it arrives as infinity.
            raw_frame(
                &mut writer,
                r#"{"type":"api_request","id":1,"request":{"function":"play_sample","path":"/a.ogg","volume":1e39}}"#,
            );
        }
        "big_data" => {
            send(&mut writer, &ready());
            let request = ApiRequest::SendData {
                connection: 1,
                users: vec![1],
                data: vec![0; 1025],
                data_id: "x".to_owned(),
            };
            send(&mut writer, &HelperMessage::ApiRequest { id: 1, request });
        }
        "wrong_kind" | "missing_result" | "long_texts" | "huge_result" | "non_finite"
        | "bad_code" => answer_calls(reader, writer, &mode),
        "ready_twice" => {
            send(&mut writer, &ready());
            send(&mut writer, &ready());
        }
        "log_flood" => {
            send(&mut writer, &ready());
            let line = "x".repeat(4000);
            loop {
                send(&mut writer, &HelperMessage::Log { line: line.clone() });
            }
        }
        "request_flood" => loop {
            let request = ApiRequest::GetAllUsers { connection: 1 };
            send(&mut writer, &HelperMessage::ApiRequest { id: 1, request });
        },
        // "silent" and anything unknown.
        _ => {}
    }
    stay_silent()
}
