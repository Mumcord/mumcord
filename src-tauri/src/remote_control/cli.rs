//! The command-line side: `mumcord rpc <command>`, `mumcord --help` and `mumcord --version`
//! (FR-23.12 – FR-23.16). Runs at the very start of the program, before the window system, the
//! database, logging or the single-instance hand-over, sends one command, waits for the answer
//! and exits. It never becomes the running Mumcord and never starts one (FR-23.17).
//!
//! All output is English and never translated: scripts read it (FR-23.15).

use std::ffi::OsString;
use std::time::Duration;

use super::channel::{self, ClientError};
use super::protocol::{self, Command, Exit};

/// How long the command line waits for the running Mumcord (FR-23.16, code 8).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq)]
enum Invocation {
    Help,
    Version,
    RpcHelp,
    Rpc(Command),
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
        [flag] if matches!(flag.as_str(), "--help" | "-h" | "help") => Invocation::RpcHelp,
        [name] => match Command::parse(name) {
            Some(command) => Invocation::Rpc(command),
            None => Invocation::Usage(format!("unknown command '{name}'")),
        },
        [_, ..] => Invocation::Usage("too many arguments".to_owned()),
    })
}

/// Handles the command-line forms of `args` (without the program name). `Some(code)`: the
/// process should exit with it; `None`: start the app.
pub fn run(args: Vec<OsString>) -> Option<i32> {
    let args: Vec<String> = args
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let invocation = parse(&args)?;
    Some(match invocation {
        Invocation::Help => {
            print!("{}", app_help());
            Exit::Done.code()
        }
        Invocation::Version => {
            println!("Mumcord {}", crate::version::DISPLAY);
            Exit::Done.code()
        }
        Invocation::RpcHelp => {
            print!("{}", protocol::rpc_help());
            Exit::Done.code()
        }
        Invocation::Usage(reason) => {
            eprintln!("mumcord: {reason}");
            eprint!("{}", protocol::rpc_help());
            Exit::Usage.code()
        }
        Invocation::Rpc(command) => {
            let exit = send(command);
            if let Some(message) = exit.message() {
                eprintln!("mumcord: {message}");
            } else if exit == Exit::Usage {
                eprintln!("mumcord: this Mumcord does not know '{}'", command.name());
            }
            exit.code()
        }
    })
}

fn send(command: Command) -> Exit {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => return Exit::Internal,
    };
    let line = protocol::encode_request(command);
    runtime.block_on(async {
        match tokio::time::timeout(ANSWER_TIMEOUT, channel::request(&line)).await {
            Ok(Ok(response)) => Exit::from_response(response),
            Ok(Err(ClientError::NotRunning)) => Exit::NotRunning,
            Ok(Err(ClientError::NoAnswer)) | Err(_) => Exit::NoAnswer,
        }
    })
}

fn app_help() -> String {
    format!(
        "Mumcord {}\n\n\
         Usage:\n  \
         mumcord [--hidden] [mumble://… link]\n  \
         mumcord rpc <command>      control the running Mumcord (see 'mumcord rpc --help')\n  \
         mumcord --help\n  \
         mumcord --version\n\n\
         Options:\n  \
         --hidden   start without showing the window (in the tray)\n",
        crate::version::DISPLAY
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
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
        for command in Command::ALL {
            assert_eq!(
                parse(&args(&["rpc", command.name()])),
                Some(Invocation::Rpc(command))
            );
        }
        assert_eq!(
            parse(&args(&["rpc", "togglemute"])),
            Some(Invocation::Rpc(Command::ToggleMute))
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
        assert_eq!(run(os(&["rpc", "--help"])), Some(0));
        assert_eq!(run(os(&["--version"])), Some(0));
        assert_eq!(run(os(&["rpc", "nonsense"])), Some(2));
        assert_eq!(run(os(&["mumble://example.org/"])), None);
    }
}
