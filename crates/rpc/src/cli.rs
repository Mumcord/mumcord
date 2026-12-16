//! The command-line side: `mumcord rpc <command>`, `mumcord --help` and `mumcord --version`
//! (FR-23.12 – FR-23.16). Runs at the very start of the program, before the window system, the
//! database, logging or the single-instance hand-over, sends one command, waits for the answer
//! and exits. It never becomes the running Mumcord and never starts one (FR-23.17).
//!
//! The Windows console helper `mumcord-rpc` takes the same commands without the word `rpc`
//! (spec 23 §8.3) through [`run_helper`].
//!
//! All output is English and never translated: scripts read it (FR-23.15).

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use crate::channel::{self, ClientError};
use crate::protocol::{self, Call, Command, Exit, Response, Status};

/// How long the command line waits for the running Mumcord (FR-23.16, code 8).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq)]
enum Invocation {
    Help,
    Version,
    RpcHelp,
    Rpc(Call),
    /// `status [field] [--json]`.
    Status {
        field: Option<String>,
        json: bool,
    },
    /// Wrong arguments; the reason is printed above the usage text.
    Usage(String),
}

/// Recognises the command-line forms that do not start the app; `None` for a normal start
/// (with or without links and flags).
fn parse(args: &[String]) -> Option<Invocation> {
    let (first, rest) = args.split_first()?;
    if first != "rpc" {
        return match (first.as_str(), rest) {
            ("--help" | "-h", []) => Some(Invocation::Help),
            ("--version" | "-V", []) => Some(Invocation::Version),
            _ => None,
        };
    }
    Some(match rest {
        [] => Invocation::Usage("missing command".to_owned()),
        [name, options @ ..] if name == Command::Status.name() => parse_status(options),
        [flag] if matches!(flag.as_str(), "--help" | "-h" | "help") => Invocation::RpcHelp,
        [name] => match Command::parse(name) {
            Some(command) if command.takes_link() => {
                Invocation::Usage(format!("'{name}' needs a mumble:// link"))
            }
            Some(command) => Invocation::Rpc(Call::new(command)),
            None => Invocation::Usage(format!("unknown command '{name}'")),
        },
        [name, link] if Command::parse(name).is_some_and(Command::takes_link) => {
            if protocol::is_openable_link(link) {
                Invocation::Rpc(Call {
                    command: Command::Open,
                    link: Some(link.clone()),
                })
            } else {
                Invocation::Usage("only mumble:// and mumcord:// links can be opened".to_owned())
            }
        }
        [_, ..] => Invocation::Usage("too many arguments".to_owned()),
    })
}

/// `status [field] [--json]`, in either order.
fn parse_status(options: &[String]) -> Invocation {
    let mut field = None;
    let mut json = false;
    for option in options {
        if option == "--json" && !json {
            json = true;
        } else if Status::FIELDS.contains(&option.as_str()) && field.is_none() {
            field = Some(option.clone());
        } else {
            return Invocation::Usage(format!(
                "status takes one of {} and --json, not '{option}'",
                Status::FIELDS.join(", ")
            ));
        }
    }
    Invocation::Status { field, json }
}

/// Handles the command-line forms of the app's `args` (without the program name), with
/// `version` for `--version`. `Some(code)`: the process should exit with it; `None`: start the
/// app.
pub fn run(args: Vec<OsString>, version: &str, app_folder: Option<&Path>) -> Option<i32> {
    let args = strings(args);
    let invocation = parse(&args)?;
    Some(execute(invocation, version, "mumcord rpc", app_folder))
}

/// The Windows console helper `mumcord-rpc <command>`: the commands of `mumcord rpc` without
/// the word `rpc`. Returns the exit code.
pub fn run_helper(args: Vec<OsString>, version: &str) -> i32 {
    let mut args = strings(args);
    let invocation = match args.as_slice() {
        [flag] if matches!(flag.as_str(), "--version" | "-V") => Invocation::Version,
        _ => {
            args.insert(0, "rpc".to_owned());
            parse(&args).unwrap_or(Invocation::RpcHelp)
        }
    };
    execute(invocation, version, "mumcord-rpc", None)
}

fn strings(args: Vec<OsString>) -> Vec<String> {
    args.into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

/// `app_folder`: the app's own fallback folder for the control socket, see
/// [`crate::private_dir::socket_path`]; Windows needs none.
fn execute(invocation: Invocation, version: &str, program: &str, app_folder: Option<&Path>) -> i32 {
    execute_with(invocation, version, program, &|call| send(call, app_folder))
}

/// [`execute`] with the way to reach the running Mumcord passed in.
fn execute_with(
    invocation: Invocation,
    version: &str,
    program: &str,
    send: &dyn Fn(&Call) -> Result<Response, Exit>,
) -> i32 {
    match invocation {
        Invocation::Help => {
            print!("{}", app_help(version));
            Exit::Done.code()
        }
        Invocation::Version => {
            println!("Mumcord {version}");
            Exit::Done.code()
        }
        Invocation::RpcHelp => {
            print!("{}", protocol::rpc_help(program));
            Exit::Done.code()
        }
        Invocation::Usage(reason) => {
            eprintln!("mumcord: {reason}");
            eprint!("{}", protocol::rpc_help(program));
            Exit::Usage.code()
        }
        Invocation::Rpc(call) => {
            let exit = send(&call).map_or_else(|exit| exit, Exit::from_response);
            if let Some(message) = exit.message() {
                eprintln!("mumcord: {message}");
            } else if exit == Exit::Usage {
                eprintln!(
                    "mumcord: this Mumcord does not know '{}'",
                    call.command.name()
                );
            }
            exit.code()
        }
        Invocation::Status { field, json } => {
            match send(&Call::new(Command::Status)).map(|r| (Exit::from_response(r), r.status)) {
                Ok((Exit::Done, Some(status))) => {
                    print!("{}", format_status(&status, field.as_deref(), json));
                    Exit::Done.code()
                }
                Ok((Exit::Done, None)) | Ok((Exit::Usage, _)) => {
                    eprintln!("mumcord: this Mumcord does not know 'status'");
                    Exit::Usage.code()
                }
                Ok((exit, _)) | Err(exit) => {
                    if let Some(message) = exit.message() {
                        eprintln!("mumcord: {message}");
                    }
                    exit.code()
                }
            }
        }
    }
}

/// The output of `status`: all fields as `key=value` lines or JSON, or one value.
fn format_status(status: &Status, field: Option<&str>, json: bool) -> String {
    match (field.and_then(|f| status.field(f).map(|v| (f, v))), json) {
        (None, false) => status.lines(),
        (None, true) => format!("{}\n", status.json()),
        (Some(("talk_mode", value)), true) => format!("\"{value}\"\n"),
        (Some((_, value)), _) => format!("{value}\n"),
    }
}

/// Sends `call` and returns the answer, or the exit code when there is none.
fn send(call: &Call, app_folder: Option<&Path>) -> Result<Response, Exit> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Exit::Internal)?;
    let line = protocol::encode_request(call);
    runtime.block_on(async {
        match tokio::time::timeout(ANSWER_TIMEOUT, channel::request(&line, app_folder)).await {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(ClientError::NotRunning)) => Err(Exit::NotRunning),
            Ok(Err(ClientError::NoAnswer)) | Err(_) => Err(Exit::NoAnswer),
        }
    })
}

fn app_help(version: &str) -> String {
    format!(
        "Mumcord {version}\n\n\
         Usage:\n  \
         mumcord [--hidden] [mumble://… link]\n  \
         mumcord rpc <command> [argument]\n                            control the running Mumcord (see 'mumcord rpc --help')\n  \
         mumcord --help\n  \
         mumcord --version\n\n\
         Options:\n  \
         --hidden   start without showing the window (in the tray)\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Failure;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn answer(response: Response) -> impl Fn(&Call) -> Result<Response, Exit> {
        move |_| Ok(response)
    }

    fn rpc(command: Command) -> Invocation {
        Invocation::Rpc(Call::new(command))
    }

    fn status_call() -> Invocation {
        Invocation::Status {
            field: None,
            json: false,
        }
    }

    fn exec(invocation: Invocation, send: &dyn Fn(&Call) -> Result<Response, Exit>) -> i32 {
        execute_with(invocation, "1.0.0", "mumcord rpc", send)
    }

    #[test]
    fn the_exit_code_follows_the_answer() {
        assert_eq!(exec(rpc(Command::Mute), &answer(Response::OK)), 0);
        assert_eq!(
            exec(rpc(Command::Mute), &answer(Response::failed(Failure::Busy))),
            Exit::Busy.code()
        );
        assert_eq!(
            exec(
                rpc(Command::Mute),
                &answer(Response::failed(Failure::UnknownCommand))
            ),
            Exit::Usage.code()
        );
        assert_eq!(
            exec(rpc(Command::Mute), &|_| Err(Exit::NotRunning)),
            Exit::NotRunning.code()
        );
        assert_eq!(
            exec(rpc(Command::Mute), &|_| Err(Exit::NoAnswer)),
            Exit::NoAnswer.code()
        );
    }

    #[test]
    fn status_prints_on_success_and_fails_otherwise() {
        let with_status = Response {
            status: Some(Status::default()),
            ..Response::OK
        };
        assert_eq!(exec(status_call(), &answer(with_status)), 0);
        assert_eq!(
            exec(status_call(), &answer(Response::OK)),
            Exit::Usage.code(),
            "an answer without status comes from an older Mumcord"
        );
        assert_eq!(
            exec(
                status_call(),
                &answer(Response::failed(Failure::UnknownCommand))
            ),
            Exit::Usage.code()
        );
        assert_eq!(
            exec(
                status_call(),
                &answer(Response::failed(Failure::NotAllowed))
            ),
            Exit::NotAllowed.code()
        );
        assert_eq!(
            exec(status_call(), &|_| Err(Exit::NotRunning)),
            Exit::NotRunning.code()
        );
    }

    #[test]
    fn help_and_usage_are_printed_without_asking_mumcord() {
        let never = |_: &Call| -> Result<Response, Exit> { panic!("must not connect") };
        assert_eq!(exec(Invocation::Help, &never), 0);
        assert_eq!(exec(Invocation::Version, &never), 0);
        assert_eq!(exec(Invocation::RpcHelp, &never), 0);
        assert_eq!(
            exec(Invocation::Usage("bad".to_owned()), &never),
            Exit::Usage.code()
        );
    }

    #[test]
    fn app_help_names_the_version() {
        let help = app_help("9.9.9");
        assert!(help.starts_with("Mumcord 9.9.9\n"));
        assert!(help.contains("mumcord rpc <command>"));
    }

    fn run_app(args: Vec<OsString>) -> Option<i32> {
        run(args, "1.0.0-test", None)
    }

    #[test]
    fn the_helper_takes_the_commands_without_rpc() {
        let os = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(run_helper(os(&["--help"]), "1.0.0"), 0);
        assert_eq!(run_helper(os(&[]), "1.0.0"), 2, "a command is needed");
        assert_eq!(run_helper(os(&["--version"]), "1.0.0"), 0);
        assert_eq!(run_helper(os(&["nonsense"]), "1.0.0"), 2);
        assert_eq!(run_helper(os(&["status", "server"]), "1.0.0"), 2);
        assert!(protocol::rpc_help("mumcord-rpc").starts_with("Usage: mumcord-rpc <command>"));
    }

    #[test]
    fn a_normal_start_is_left_alone() {
        for list in [
            &[][..],
            &["mumble://example.org/"],
            &["--hidden"],
            &["--autostart"],
            &["--help", "extra"],
            &["mumble://example.org/", "rpc"],
        ] {
            assert_eq!(parse(&args(list)), None, "{list:?}");
        }
    }

    #[test]
    fn rpc_commands_are_recognised_by_their_exact_names() {
        for command in Command::ALL
            .into_iter()
            .filter(|c| !c.takes_link() && *c != Command::Status)
        {
            assert_eq!(
                parse(&args(&["rpc", command.name()])),
                Some(Invocation::Rpc(Call::new(command)))
            );
        }
        assert_eq!(
            parse(&args(&["rpc", "togglemute"])),
            Some(Invocation::Rpc(Call::new(Command::ToggleMute)))
        );
    }

    #[test]
    fn open_takes_one_mumble_link() {
        assert_eq!(
            parse(&args(&["rpc", "open", "mumble://example.org/Lobby"])),
            Some(Invocation::Rpc(Call {
                command: Command::Open,
                link: Some("mumble://example.org/Lobby".to_owned()),
            }))
        );
        for list in [
            &["rpc", "open"][..],
            &["rpc", "open", "https://example.org"],
            &["rpc", "open", "mumble://a", "mumble://b"],
            &["rpc", "mute", "mumble://example.org"],
        ] {
            assert!(
                matches!(parse(&args(list)), Some(Invocation::Usage(_))),
                "{list:?}"
            );
        }
        let os = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(
            run_app(os(&["rpc", "open", "https://example.org"])),
            Some(2)
        );
    }

    #[test]
    fn wrong_rpc_arguments_are_usage_errors() {
        assert!(matches!(
            parse(&args(&["rpc", "nonsense"])),
            Some(Invocation::Usage(_))
        ));
        assert!(matches!(parse(&args(&["rpc"])), Some(Invocation::Usage(_))));
        assert!(matches!(
            parse(&args(&["rpc", "mute", "now"])),
            Some(Invocation::Usage(_))
        ));
        assert!(matches!(
            parse(&args(&["rpc", "MUTE"])),
            Some(Invocation::Usage(_))
        ));
    }

    #[test]
    fn help_and_version_need_no_running_mumcord() {
        assert_eq!(parse(&args(&["--help"])), Some(Invocation::Help));
        assert_eq!(parse(&args(&["-h"])), Some(Invocation::Help));
        assert_eq!(parse(&args(&["--version"])), Some(Invocation::Version));
        assert_eq!(parse(&args(&["rpc", "--help"])), Some(Invocation::RpcHelp));
        assert_eq!(parse(&args(&["rpc", "help"])), Some(Invocation::RpcHelp));
        let os = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(run_app(os(&["rpc", "--help"])), Some(0));
        assert_eq!(run_app(os(&["--version"])), Some(0));
        assert_eq!(run_app(os(&["rpc", "nonsense"])), Some(2));
        assert_eq!(run_app(os(&["mumble://example.org/"])), None);
    }

    #[test]
    fn status_takes_an_optional_field_and_json() {
        let status = |field: Option<&str>, json| {
            Some(Invocation::Status {
                field: field.map(str::to_owned),
                json,
            })
        };
        assert_eq!(parse(&args(&["rpc", "status"])), status(None, false));
        assert_eq!(
            parse(&args(&["rpc", "status", "muted"])),
            status(Some("muted"), false)
        );
        assert_eq!(
            parse(&args(&["rpc", "status", "--json"])),
            status(None, true)
        );
        assert_eq!(
            parse(&args(&["rpc", "status", "--json", "talk_mode"])),
            status(Some("talk_mode"), true)
        );
        for list in [
            &["rpc", "status", "server"][..],
            &["rpc", "status", "muted", "voice"],
            &["rpc", "status", "--json", "--json"],
        ] {
            assert!(
                matches!(parse(&args(list)), Some(Invocation::Usage(_))),
                "{list:?}"
            );
        }
    }

    #[test]
    fn status_output_is_lines_json_or_one_value() {
        let status = Status {
            muted: true,
            ..Status::default()
        };
        assert!(format_status(&status, None, false).starts_with("connected=false\nvoice=false\n"));
        assert_eq!(format_status(&status, Some("muted"), false), "true\n");
        assert_eq!(format_status(&status, Some("muted"), true), "true\n");
        assert_eq!(
            format_status(&status, Some("talk_mode"), false),
            "voice_activation\n"
        );
        assert_eq!(
            format_status(&status, Some("talk_mode"), true),
            "\"voice_activation\"\n"
        );
        let json: serde_json::Value =
            serde_json::from_str(&format_status(&status, None, true)).expect("valid JSON");
        assert_eq!(json["version"], 1);
        assert_eq!(json["muted"], true);
    }
}
