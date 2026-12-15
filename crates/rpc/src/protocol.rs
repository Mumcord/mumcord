//! The commands, the wire format of the control channel and the exit codes (FR-23.12,
//! FR-23.16, FR-23.19).
//!
//! The wire format is internal: one line of JSON per request (`{"v":1,"cmd":"togglemute"}`,
//! `{"v":1,"cmd":"open","link":"mumble://…"}`) and one per answer (`{"ok":true}` or `{"ok":false,"error":"not_allowed"}`). Scripts use the
//! command line, never the socket directly.

use serde::{Deserialize, Serialize};

/// Format version sent with every request.
pub const VERSION: u32 = 1;

/// Largest accepted request, newline included (FR-23.10).
pub const MAX_REQUEST: usize = 4 * 1024;

/// One remote command. The names are exactly Mumble's `rpc` names, plus the window commands and
/// `open`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Mute,
    Unmute,
    ToggleMute,
    Deaf,
    Undeaf,
    ToggleDeaf,
    StartTalking,
    StopTalking,
    Show,
    Hide,
    ToggleWindow,
    Open,
    Status,
}

impl Command {
    pub const ALL: [Self; 13] = [
        Self::Mute,
        Self::Unmute,
        Self::ToggleMute,
        Self::Deaf,
        Self::Undeaf,
        Self::ToggleDeaf,
        Self::StartTalking,
        Self::StopTalking,
        Self::Show,
        Self::Hide,
        Self::ToggleWindow,
        Self::Open,
        Self::Status,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mute => "mute",
            Self::Unmute => "unmute",
            Self::ToggleMute => "togglemute",
            Self::Deaf => "deaf",
            Self::Undeaf => "undeaf",
            Self::ToggleDeaf => "toggledeaf",
            Self::StartTalking => "starttalking",
            Self::StopTalking => "stoptalking",
            Self::Show => "show",
            Self::Hide => "hide",
            Self::ToggleWindow => "togglewindow",
            Self::Open => "open",
            Self::Status => "status",
        }
    }

    /// `open` is the only command with an argument: the link.
    pub fn takes_link(self) -> bool {
        self == Self::Open
    }

    /// The command with exactly this name; no aliases, no other spelling.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }

    /// Commands that can only close the microphone. They are never refused as "busy", so a
    /// runaway script can never keep the user from going quiet (FR-23.9, FR-23.31).
    pub fn only_closes(self) -> bool {
        matches!(self, Self::Mute | Self::Deaf | Self::StopTalking)
    }

    /// One-line description for `mumcord rpc --help`.
    fn help(self) -> &'static str {
        match self {
            Self::Mute => "Mute yourself",
            Self::Unmute => "Unmute yourself (needs the microphone permission)",
            Self::ToggleMute => "Mute or unmute (unmuting needs the microphone permission)",
            Self::Deaf => "Deafen yourself (also mutes)",
            Self::Undeaf => "Undeafen yourself (needs the microphone permission)",
            Self::ToggleDeaf => "Deafen or undeafen (undeafening needs the microphone permission)",
            Self::StartTalking => "Hold push-to-talk (needs the microphone permission)",
            Self::StopTalking => "Release push-to-talk",
            Self::Show => "Bring the main window to the front",
            Self::Hide => "Hide the main window",
            Self::ToggleWindow => "Show the window if hidden, hide it if shown",
            Self::Open => "Open a mumble:// link: connect or join, and show the window",
            Self::Status => "Print your own state (status [field] [--json])",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    pub v: u32,
    pub cmd: String,
    /// The link of `open`; never logged, it can hold a password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// A decoded request: the command and, for `open`, its link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub command: Command,
    pub link: Option<String>,
}

impl Call {
    pub fn new(command: Command) -> Self {
        Self {
            command,
            link: None,
        }
    }
}

/// Whether `link` is one `open` hands on: a `mumble://` or `mumcord://` link (FR-23.24).
pub fn is_openable_link(link: &str) -> bool {
    let lower = link.get(..10).unwrap_or(link).to_ascii_lowercase();
    lower.starts_with("mumble://") || lower.starts_with("mumcord://")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
    /// The answer of `status`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
}

impl Response {
    pub const OK: Self = Self {
        ok: true,
        error: None,
        status: None,
    };

    pub fn failed(failure: Failure) -> Self {
        Self {
            ok: false,
            error: Some(failure),
            status: None,
        }
    }
}

/// The active talk mode as `status` names it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkMode {
    #[default]
    VoiceActivation,
    PushToTalk,
    Continuous,
}

impl TalkMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::VoiceActivation => "voice_activation",
            Self::PushToTalk => "push_to_talk",
            Self::Continuous => "continuous",
        }
    }
}

/// The user's own state, and nothing about anyone else (FR-23.23, FR-23.5). A public promise:
/// fields are only ever added at the end, never changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// At least one server connection is up.
    pub connected: bool,
    /// One of them carries voice.
    pub voice: bool,
    /// The user's own mute choice, not a mute imposed by the server.
    pub muted: bool,
    pub deafened: bool,
    /// Mumcord is transmitting the user's voice right now.
    pub talking: bool,
    pub talk_mode: TalkMode,
    /// Push-to-talk is held by a remote command.
    pub remote_talk: bool,
}

/// The format version of `status --json`.
pub const STATUS_VERSION: u32 = 1;

impl Status {
    /// The field names, in the fixed order of the output.
    pub const FIELDS: [&'static str; 7] = [
        "connected",
        "voice",
        "muted",
        "deafened",
        "talking",
        "talk_mode",
        "remote_talk",
    ];

    /// The value of one field as printed: `true`, `false` or the mode.
    pub fn field(&self, name: &str) -> Option<&'static str> {
        let flag = |on: bool| if on { "true" } else { "false" };
        Some(match name {
            "connected" => flag(self.connected),
            "voice" => flag(self.voice),
            "muted" => flag(self.muted),
            "deafened" => flag(self.deafened),
            "talking" => flag(self.talking),
            "talk_mode" => self.talk_mode.name(),
            "remote_talk" => flag(self.remote_talk),
            _ => return None,
        })
    }

    /// `key=value` per line, in the fixed order.
    pub fn lines(&self) -> String {
        Self::FIELDS
            .iter()
            .filter_map(|name| Some(format!("{name}={}\n", self.field(name)?)))
            .collect()
    }

    /// One JSON object with `"version": 1` and the fields in order.
    pub fn json(&self) -> String {
        #[derive(Serialize)]
        struct Versioned<'a> {
            version: u32,
            #[serde(flatten)]
            status: &'a Status,
        }
        serde_json::to_string(&Versioned {
            version: STATUS_VERSION,
            status: self,
        })
        .unwrap_or_default()
    }
}

/// Why a command was not carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    UnknownCommand,
    NotAllowed,
    NotInVoice,
    NotApplicable,
    Busy,
    /// `open` with something other than a `mumble://` or `mumcord://` link.
    BadLink,
    /// Also stands for any reason a newer Mumcord may add later.
    #[serde(other)]
    Internal,
}

impl Failure {
    /// Short English word for the log.
    pub fn name(self) -> &'static str {
        match self {
            Self::Internal => "internal error",
            Self::UnknownCommand => "unknown command",
            Self::NotAllowed => "not allowed",
            Self::NotInVoice => "not in voice",
            Self::NotApplicable => "not applicable",
            Self::Busy => "busy",
            Self::BadLink => "not a mumble:// link",
        }
    }
}

/// Decodes one request line into a call. `None` for anything that is not a request at all (it
/// is dropped without an answer, FR-23.10); `Err` for a well-formed request naming a command
/// this version does not know (FR-23.19) or with the wrong argument.
pub fn decode_request(line: &[u8]) -> Option<Result<Call, Failure>> {
    let request: Request = serde_json::from_slice(line).ok()?;
    if request.v == 0 {
        return None;
    }
    let Some(command) = Command::parse(&request.cmd) else {
        return Some(Err(Failure::UnknownCommand));
    };
    Some(match (command.takes_link(), request.link) {
        (true, Some(link)) if is_openable_link(&link) => Ok(Call {
            command,
            link: Some(link),
        }),
        (true, _) => Err(Failure::BadLink),
        (false, None) => Ok(Call::new(command)),
        (false, Some(_)) => Err(Failure::UnknownCommand),
    })
}

/// The request line for `call`, newline included.
pub fn encode_request(call: &Call) -> Vec<u8> {
    let mut line = serde_json::to_vec(&Request {
        v: VERSION,
        cmd: call.command.name().to_owned(),
        link: call.link.clone(),
    })
    .unwrap_or_default();
    line.push(b'\n');
    line
}

/// The answer line, newline included.
pub fn encode_response(response: Response) -> Vec<u8> {
    let mut line = serde_json::to_vec(&response).unwrap_or_else(|_| b"{\"ok\":false}".to_vec());
    line.push(b'\n');
    line
}

/// Process exit codes of `mumcord rpc` (FR-23.16). Stable: scripts depend on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Done = 0,
    Internal = 1,
    Usage = 2,
    NotRunning = 3,
    NotAllowed = 4,
    NotInVoice = 5,
    NotApplicable = 6,
    Busy = 7,
    NoAnswer = 8,
}

impl Exit {
    pub fn code(self) -> i32 {
        self as i32
    }

    /// The fixed English line printed as `mumcord: <message>`; never translated (FR-23.15).
    pub fn message(self) -> Option<&'static str> {
        match self {
            Self::Done | Self::Usage => None,
            Self::Internal => Some("internal error"),
            Self::NotRunning => Some(
                "Mumcord is not running, or remote control is turned off (Settings → Remote control)",
            ),
            Self::NotAllowed => {
                Some("this command opens the microphone; allow it in Settings → Remote control")
            }
            Self::NotInVoice => Some("not in voice"),
            Self::NotApplicable => Some("push-to-talk is not the active talk mode"),
            Self::Busy => Some("busy, try again"),
            Self::NoAnswer => Some("no answer from Mumcord"),
        }
    }

    pub fn from_response(response: Response) -> Self {
        if response.ok {
            return Self::Done;
        }
        match response.error.unwrap_or(Failure::Internal) {
            Failure::Internal => Self::Internal,
            Failure::UnknownCommand | Failure::BadLink => Self::Usage,
            Failure::NotAllowed => Self::NotAllowed,
            Failure::NotInVoice => Self::NotInVoice,
            Failure::NotApplicable => Self::NotApplicable,
            Failure::Busy => Self::Busy,
        }
    }
}

/// `mumcord rpc --help`; `program` is how the commands are called (`mumcord rpc`, or the
/// Windows console helper `mumcord-rpc`).
pub fn rpc_help(program: &str) -> String {
    let mut text = format!(
        "Usage: {program} <command> [argument]\n\n\
         Sends a command to the running Mumcord of this user on this computer.\n\
         Turn it on first: Settings → Remote control.\n\nCommands:\n",
    );
    for command in Command::ALL {
        let name = if command.takes_link() {
            format!("{} <link>", command.name())
        } else {
            command.name().to_owned()
        };
        text.push_str(&format!("  {name:<14}{}\n", command.help()));
    }
    text.push_str("\nExit codes:\n");
    for (code, meaning) in [
        (Exit::Done, "done"),
        (Exit::Internal, "internal error"),
        (Exit::Usage, "unknown command or wrong arguments"),
        (
            Exit::NotRunning,
            "Mumcord is not running, or remote control is off",
        ),
        (Exit::NotAllowed, "not allowed by the settings"),
        (Exit::NotInVoice, "voice is not active on any server"),
        (
            Exit::NotApplicable,
            "push-to-talk is not the active talk mode",
        ),
        (Exit::Busy, "too many commands, try again"),
        (Exit::NoAnswer, "Mumcord did not answer within 2 seconds"),
    ] {
        text.push_str(&format!("  {}  {meaning}\n", code.code()));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_round_trips_by_its_exact_name() {
        for command in Command::ALL {
            assert_eq!(Command::parse(command.name()), Some(command));
            let call = Call {
                command,
                link: command
                    .takes_link()
                    .then(|| "mumble://example.org/".to_owned()),
            };
            let line = encode_request(&call);
            assert!(line.ends_with(b"\n"));
            assert_eq!(decode_request(line.trim_ascii_end()), Some(Ok(call)));
        }
        for wrong in ["Mute", "toggle-mute", "Status", "OPEN", "", " mute"] {
            assert_eq!(Command::parse(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn only_mute_deafen_and_stop_talking_only_close() {
        let closing: Vec<_> = Command::ALL
            .into_iter()
            .filter(|c| c.only_closes())
            .collect();
        assert_eq!(
            closing,
            [Command::Mute, Command::Deaf, Command::StopTalking]
        );
    }

    #[test]
    fn malformed_requests_are_dropped_and_unknown_commands_answered() {
        assert_eq!(decode_request(b"garbage"), None);
        assert_eq!(decode_request(b"{\"cmd\":\"mute\"}"), None, "no version");
        assert_eq!(decode_request(b"{\"v\":0,\"cmd\":\"mute\"}"), None);
        assert_eq!(decode_request(b"[\"mute\"]"), None);
        // A newer command line talking to this version.
        assert_eq!(
            decode_request(b"{\"v\":2,\"cmd\":\"watch\"}"),
            Some(Err(Failure::UnknownCommand))
        );
        assert_eq!(
            decode_request(b"{\"v\":2,\"cmd\":\"mute\",\"extra\":1}"),
            Some(Ok(Call::new(Command::Mute))),
            "known commands keep working across versions"
        );
    }

    #[test]
    fn open_takes_exactly_one_mumble_or_mumcord_link() {
        let open = |link: &str| {
            decode_request(
                &serde_json::to_vec(&Request {
                    v: 1,
                    cmd: "open".to_owned(),
                    link: Some(link.to_owned()),
                })
                .expect("encodes"),
            )
        };
        for link in [
            "mumble://example.org/Lobby",
            "MUMBLE://example.org",
            "mumcord://plugins/example",
        ] {
            assert!(matches!(open(link), Some(Ok(_))), "{link}");
        }
        for link in [
            "https://example.org",
            "mumble:example.org",
            "",
            "file:///etc/passwd",
        ] {
            assert_eq!(open(link), Some(Err(Failure::BadLink)), "{link}");
        }
        assert_eq!(
            decode_request(b"{\"v\":1,\"cmd\":\"open\"}"),
            Some(Err(Failure::BadLink)),
            "open needs its link"
        );
        assert_eq!(
            decode_request(b"{\"v\":1,\"cmd\":\"mute\",\"link\":\"mumble://x\"}"),
            Some(Err(Failure::UnknownCommand)),
            "no other command takes an argument"
        );
        assert_eq!(
            Exit::from_response(Response::failed(Failure::BadLink)),
            Exit::Usage
        );
    }

    #[test]
    fn answers_map_to_the_documented_exit_codes() {
        let cases = [
            (Response::OK, 0),
            (Response::failed(Failure::Internal), 1),
            (Response::failed(Failure::UnknownCommand), 2),
            (Response::failed(Failure::NotAllowed), 4),
            (Response::failed(Failure::NotInVoice), 5),
            (Response::failed(Failure::NotApplicable), 6),
            (Response::failed(Failure::Busy), 7),
        ];
        for (response, code) in cases {
            let line = encode_response(response);
            let decoded: Response = serde_json::from_slice(&line).expect("decodes");
            assert_eq!(Exit::from_response(decoded).code(), code, "{response:?}");
        }
        let future: Response =
            serde_json::from_str("{\"ok\":false,\"error\":\"something_new\"}").expect("decodes");
        assert_eq!(Exit::from_response(future), Exit::Internal);
        assert_eq!(Exit::NotRunning.code(), 3);
        assert_eq!(Exit::NoAnswer.code(), 8);
    }

    #[test]
    fn messages_are_the_specified_english_lines() {
        assert_eq!(
            Exit::NotRunning.message(),
            Some(
                "Mumcord is not running, or remote control is turned off (Settings → Remote control)"
            )
        );
        assert_eq!(
            Exit::NotAllowed.message(),
            Some("this command opens the microphone; allow it in Settings → Remote control")
        );
        assert_eq!(Exit::Done.message(), None);
        let help = rpc_help("mumcord rpc");
        for command in Command::ALL {
            assert!(help.contains(command.name()), "{}", command.name());
        }
        assert!(help.contains("  8  "));
    }

    #[test]
    fn status_prints_the_seven_fields_in_their_fixed_order() {
        let status = Status {
            connected: true,
            voice: true,
            muted: false,
            deafened: false,
            talking: false,
            talk_mode: TalkMode::PushToTalk,
            remote_talk: false,
        };
        assert_eq!(
            status.lines(),
            "connected=true\nvoice=true\nmuted=false\ndeafened=false\ntalking=false\n\
             talk_mode=push_to_talk\nremote_talk=false\n"
        );
        assert_eq!(status.field("muted"), Some("false"));
        assert_eq!(status.field("talk_mode"), Some("push_to_talk"));
        assert_eq!(status.field("server"), None, "nothing about anyone else");
        assert_eq!(
            status.json(),
            "{\"version\":1,\"connected\":true,\"voice\":true,\"muted\":false,\
             \"deafened\":false,\"talking\":false,\"talk_mode\":\"push_to_talk\",\
             \"remote_talk\":false}"
        );
        let answer = Response {
            status: Some(status),
            ..Response::OK
        };
        let decoded: Response = serde_json::from_slice(&encode_response(answer)).expect("decodes");
        assert_eq!(decoded, answer);
    }

    #[test]
    fn every_failure_has_a_distinct_log_name() {
        let failures = [
            Failure::Internal,
            Failure::UnknownCommand,
            Failure::NotAllowed,
            Failure::NotInVoice,
            Failure::NotApplicable,
            Failure::Busy,
            Failure::BadLink,
        ];
        let names: std::collections::HashSet<_> = failures.iter().map(|f| f.name()).collect();
        assert_eq!(names.len(), failures.len());
        assert_eq!(Failure::BadLink.name(), "not a mumble:// link");
    }

    #[test]
    fn failures_map_to_exit_codes_and_messages() {
        let cases = [
            (Failure::Internal, Exit::Internal),
            (Failure::UnknownCommand, Exit::Usage),
            (Failure::BadLink, Exit::Usage),
            (Failure::NotAllowed, Exit::NotAllowed),
            (Failure::NotInVoice, Exit::NotInVoice),
            (Failure::NotApplicable, Exit::NotApplicable),
            (Failure::Busy, Exit::Busy),
        ];
        for (failure, exit) in cases {
            assert_eq!(Exit::from_response(Response::failed(failure)), exit);
        }
        let silent = [Exit::Done, Exit::Usage];
        let spoken = [
            Exit::Internal,
            Exit::NotRunning,
            Exit::NotAllowed,
            Exit::NotInVoice,
            Exit::NotApplicable,
            Exit::Busy,
            Exit::NoAnswer,
        ];
        assert!(silent.iter().all(|e| e.message().is_none()));
        assert!(spoken.iter().all(|e| e.message().is_some()));
        assert_eq!(Exit::NotInVoice.message(), Some("not in voice"));
        assert!(
            Exit::NotRunning
                .message()
                .is_some_and(|m| m.contains("Settings"))
        );
    }
}
