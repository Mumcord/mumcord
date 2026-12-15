//! Key-value storage, plus helpers that store values as JSON.
//!
//! ```no_run
//! use mumcord_plugin_sdk::storage::{self, Scope};
//!
//! # fn demo() -> Result<(), mumcord_plugin_sdk::JsonError> {
//! let wins: u32 = storage::get_json(Scope::Identity, "wins")?.unwrap_or(0);
//! storage::set_json(Scope::Identity, "wins", &(wins + 1))?;
//! # Ok(())
//! # }
//! ```

use serde::{Serialize, de::DeserializeOwned};

use crate::JsonError;
pub use crate::bindings::mumcord::plugin::storage::*;

/// Reads `key` and decodes it from JSON. `Ok(None)` if the key does not exist.
pub fn get_json<T: DeserializeOwned>(scope: Scope, key: &str) -> Result<Option<T>, JsonError> {
    decode_stored(get(scope, key)?)
}

/// Encodes `value` as JSON and stores it under `key`.
pub fn set_json<T: Serialize + ?Sized>(
    scope: Scope,
    key: &str,
    value: &T,
) -> Result<(), JsonError> {
    set(scope, key, &serde_json::to_vec(value)?)?;
    Ok(())
}

fn decode_stored<T: DeserializeOwned>(stored: Option<Vec<u8>>) -> Result<Option<T>, JsonError> {
    match stored {
        Some(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_key_decodes_to_none() {
        assert!(matches!(decode_stored::<u32>(None), Ok(None)));
    }

    #[test]
    fn stored_json_is_decoded() {
        assert!(
            matches!(decode_stored::<Vec<u8>>(Some(b"[1,2]".to_vec())), Ok(Some(v)) if v == [1, 2])
        );
    }

    #[test]
    fn corrupt_json_is_an_error_not_none() {
        assert!(matches!(
            decode_stored::<u32>(Some(b"nope".to_vec())),
            Err(JsonError::Json(_))
        ));
    }
}
