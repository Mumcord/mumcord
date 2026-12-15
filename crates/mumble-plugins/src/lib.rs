//! Third-party Mumble plugins (spec 19): native libraries written against Mumble's plugin
//! interface.
//!
//! [`abi`] declares that C interface for the versions 1.0.x to 1.2.x. It is shared with
//! `mumcord-positional`, which loads the official game plugins through it.
//!
//! A plugin the user installed runs in a helper process of its own
//! (`mumcord-mumble-plugin-host`, [`helper`]). [`supervisor`] is Mumcord's side of it and
//! the interface for the engine: it starts ([`spawn`]), watches and ends the helper and
//! speaks [`protocol`] with it.
//!
//! [`audio`] hands audio to a plugin's audio callbacks in its helper without ever making
//! Mumcord's audio threads wait (phase C).
//!
//! [`sandbox`] is the opt-in OS sandbox the helper can restrict itself with.
//!
//! [`install`] is the install store: it reads a plugin file ([`bundle`], [`inspect`]) without
//! running anything of it and keeps the approved libraries in Mumcord's own folder.

pub mod abi;
pub mod audio;
pub mod bundle;
mod error;
pub mod helper;
pub mod inspect;
pub mod install;
pub mod protocol;
pub mod sandbox;
pub mod spawn;
pub mod supervisor;

pub use error::{Error, Result};
