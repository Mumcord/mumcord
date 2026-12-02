//! A "helper" that breaks the message protocol on purpose: the supervisor tests start it in
//! place of `mumcord-mumble-plugin-host` to prove that nothing a helper sends can crash or
//! stall Mumcord. `MUMCORD_TEST_HOSTILE_MODE` picks the misbehaviour.

use std::io::Write;
use std::time::Duration;

use mumcord_mumble_plugins::abi;
use mumcord_mumble_plugins::protocol::{
    ApiRequest, HelperMessage, PROTOCOL_VERSION, ReportedInfo, write_frame,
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
    }
}

fn main() {
    let end = std::env::args().nth(2).expect("the channel argument");
    let Channel { mut writer, .. } = Channel::from_arg(&end).expect("the channel");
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
            send(&mut writer, &HelperMessage::Done { seq: 99 });
        }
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
