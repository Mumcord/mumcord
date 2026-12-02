//! Third-party Mumble plugins (spec 19): native libraries written against Mumble's plugin
//! interface.
//!
//! [`abi`] declares that C interface for the versions 1.0.x to 1.2.x. It is shared with
//! `mumcord-positional`, which loads the official game plugins through it.

pub mod abi;

pub mod helper;
pub mod protocol;
pub mod spawn;
