// Prevents an additional console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `mumcord rpc …`, `--help` and `--version` answer and exit before the app starts.
    if let Some(code) = mumcord_lib::run_command_line() {
        std::process::exit(code);
    }
    mumcord_lib::run();
}
