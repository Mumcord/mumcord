//! Remote control of Mumcord from scripts (spec 23): the parts that need no app around them.
//!
//! - [`protocol`]: the commands, the internal wire format, the status data and the exit codes.
//! - [`channel`]: the local control channel — a Unix socket in a private folder, or a named pipe
//!   on Windows — for both the listening app and the command line. Never a network port.
//! - [`cli`]: `mumcord rpc …`, run at the very start of the app, and the Windows console helper
//!   `mumcord-rpc`.
//!
//! The rules (switches, rate limits, the push-to-talk safety limit) and the D-Bus service live in
//! the app (`src-tauri/src/remote_control`).

pub mod channel;
pub mod cli;
#[cfg(unix)]
pub mod private_dir;
pub mod protocol;
