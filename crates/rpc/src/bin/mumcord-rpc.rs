//! `mumcord-rpc.exe`, the console helper next to `Mumcord.exe` on Windows (spec 23 §8.3): it
//! prints into the terminal, waits for the answer and returns the documented exit codes, which
//! the window program `Mumcord.exe` cannot. Same commands as `mumcord rpc`, without the `rpc`.

fn main() {
    let code = mumcord_rpc::cli::run_helper(
        std::env::args_os().skip(1).collect(),
        env!("CARGO_PKG_VERSION"),
    );
    std::process::exit(code);
}
