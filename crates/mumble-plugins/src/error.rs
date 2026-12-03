//! Why a plugin file is refused or an install fails.

use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("the plugin file could not be read or written: {0}")]
    Io(#[from] std::io::Error),
    /// Neither a `.mumble_plugin` bundle nor a library with this system's file extension.
    #[error("this is not a Mumble plugin file")]
    UnsupportedFile,
    #[error("the plugin file is too large")]
    FileTooLarge,
    #[error("the plugin bundle is not a readable zip file")]
    BundleUnreadable,
    #[error("the plugin bundle is too large")]
    BundleTooLarge,
    #[error("the plugin bundle holds too many files")]
    BundleTooManyEntries,
    /// An absolute path, a `..` part or another path that could leave the bundle.
    #[error("the plugin bundle holds a file with an unsafe path")]
    BundleUnsafePath,
    #[error("the plugin bundle holds a link")]
    BundleLink,
    #[error("the plugin bundle unpacks to too much data")]
    BundleUnpackedTooLarge,
    #[error("the plugin bundle has no valid manifest.xml: {0}")]
    BundleManifest(&'static str),
    /// No library for this operating system and processor (FR-19.9).
    #[error("This plugin has no version for this computer")]
    NoVersionForThisComputer,
    /// Not a library, or one without the mandatory plugin functions (FR-19.10).
    #[error("this file is not a Mumble plugin")]
    NotAMumblePlugin,
    /// The file name gives no usable plugin id; renaming the file helps.
    #[error("the plugin's file name cannot be used as its id")]
    InvalidId,
    #[error("the fingerprint is not a SHA-256 value")]
    InvalidFingerprint,
}
