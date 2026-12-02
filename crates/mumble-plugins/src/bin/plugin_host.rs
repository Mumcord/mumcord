//! `mumcord-mumble-plugin-host`: the process one third-party Mumble plugin runs in, started
//! by Mumcord (spec 19, FR-19.54). Everything it does is in `mumcord_mumble_plugins::helper`.

fn main() {
    mumcord_mumble_plugins::helper::run(std::env::args().skip(1))
}
