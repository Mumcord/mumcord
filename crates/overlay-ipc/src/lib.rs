//! Mumcord's side of the in-game overlay (FR-1.46b): what it shows inside games. The generic
//! parts (the Linux Vulkan layer and OpenGL hook, the local IPC channel) live in the
//! `ingame-overlay` crate (<https://github.com/Mumcord/ingame-overlay>).
//!
//! Mumcord listens on the per-user endpoint named by [`APP`]. A game that loaded the layer
//! connects and says who it is; Mumcord answers with [`content`]: the per-game options
//! ([`Config`]) and, while allowed, who is talking ([`Scene`]). The renderer that turns this
//! into pixels is behind the `render` feature; the Linux layer and the Windows overlay window
//! both use it.

pub mod content;
#[cfg(feature = "render")]
pub mod render;

pub use content::{Config, Person, Scene};
pub use ingame_overlay::{Api, Corner, Hello};

/// Mumcord's overlay names. The layer manifest (`src-tauri/src/ingame_overlay/manifest.rs`)
/// names [`App::disable_env`] as its `disable_environment`.
pub const APP: ingame_overlay::App = ingame_overlay::App {
    id: "mumcord-overlay",
    socket_env: "MUMCORD_OVERLAY_SOCKET",
    debug_env: "MUMCORD_OVERLAY_DEBUG",
    disable_env: "MUMCORD_OVERLAY_DISABLE",
};
