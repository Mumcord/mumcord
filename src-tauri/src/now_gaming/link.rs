//! The join target from the Mumble Link context of the running game (FR-2.34). Games that
//! can be joined put the server address into the context, either bare (`host:port`, as Source
//! games do) or as a `steam://connect/host:port` link. The bytes come from another process, so
//! they are only used when they form exactly one plain address; everything else is ignored.

use std::time::Instant;

use mumcord_engine::now_gaming::payload::{STEAM_CONNECT, join_link};
use mumcord_engine::positional_sources::{LinkSource, PositionSource};
use mumcord_engine::{GameSource, LocalGame};

/// Prefix of the context on the wire (`"Link\0" + context`, see the positional crate).
const WIRE_PREFIX: &[u8] = b"Link\0";
/// Longest address worth looking at: a host name (253) plus `:65535`.
const ADDRESS_MAX: usize = 260;

/// The `steam://connect/…` link for the context bytes of the positional crate, if they hold a
/// joinable address.
fn join_from_context(context: &[u8]) -> Option<String> {
    let raw = context.strip_prefix(WIRE_PREFIX).unwrap_or(context);
    if raw.len() > ADDRESS_MAX + STEAM_CONNECT.len() {
        return None;
    }
    // Games pad the context with NULs; anything after the first one is not part of it.
    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    let text = std::str::from_utf8(&raw[..end]).ok()?.trim();
    let link = if text.starts_with(STEAM_CONNECT) {
        text.to_owned()
    } else {
        format!("{STEAM_CONNECT}{text}")
    };
    join_link(&link)
}

/// Adds the join target of the Link context to what `inner` finds; without any other game,
/// a game that names itself through Link is reported on its own.
pub struct LinkJoinSource<S> {
    inner: S,
    link: LinkSource,
}

impl<S> LinkJoinSource<S> {
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            link: LinkSource::new(),
        }
    }
}

impl<S: GameSource> GameSource for LinkJoinSource<S> {
    fn detect(&mut self) -> Option<LocalGame> {
        let found = self.inner.detect();
        let fetch = self.link.fetch(Instant::now());
        let join = fetch
            .as_ref()
            .and_then(|f| join_from_context(&f.data.context));
        with_link(found, fetch.and_then(|f| f.game), join)
    }
}

/// The game `found` with the Link `join` target where it has none of its own; without one,
/// the game Link names (`link_game`).
fn with_link(
    found: Option<LocalGame>,
    link_game: Option<String>,
    join: Option<String>,
) -> Option<LocalGame> {
    match found {
        Some(game) => Some(LocalGame {
            join: game.join.or(join),
            ..game
        }),
        None => Some(LocalGame {
            name: link_game?,
            steam_app_id: None,
            join,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(context: &[u8]) -> Vec<u8> {
        [WIRE_PREFIX, context].concat()
    }

    #[test]
    fn bare_address() {
        assert_eq!(
            join_from_context(&wire(b"203.0.113.7:27015")).as_deref(),
            Some("steam://connect/203.0.113.7:27015")
        );
        assert_eq!(
            join_from_context(b"play.example.org:27016").as_deref(),
            Some("steam://connect/play.example.org:27016")
        );
    }

    #[test]
    fn steam_link_and_padding() {
        assert_eq!(
            join_from_context(&wire(b"steam://connect/10.0.0.1:27015\0\0junk")).as_deref(),
            Some("steam://connect/10.0.0.1:27015")
        );
    }

    #[test]
    fn garbage_is_ignored() {
        for bad in [
            &b""[..],
            b"Link\0",
            b"hello",
            b"1.2.3.4",
            b"1.2.3.4:0",
            b"1.2.3.4:70000",
            b"1.2.3.4:27015/../x",
            b"user:pw@host:27015",
            b"http://evil.example/x:80",
            b"steam://run/440",
            b"host name:27015",
            b"\xff\xfe\x00\x01",
            b"-host:27015",
        ] {
            assert_eq!(join_from_context(&wire(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn oversized_is_ignored() {
        let mut long = vec![b'a'; 300];
        long.extend_from_slice(b":27015");
        assert_eq!(join_from_context(&wire(&long)), None);
        assert_eq!(join_from_context(&vec![b'1'; 100_000]), None);
    }

    fn game(name: &str, join: Option<&str>) -> LocalGame {
        LocalGame {
            name: name.into(),
            steam_app_id: Some(730),
            join: join.map(Into::into),
        }
    }

    #[test]
    fn the_link_join_target_completes_a_found_game() {
        let link_join = Some("steam://connect/10.0.0.2:27015".to_owned());
        let found = with_link(
            Some(game("CS2", None)),
            Some("Link".into()),
            link_join.clone(),
        );
        assert_eq!(
            found,
            Some(game("CS2", Some("steam://connect/10.0.0.2:27015")))
        );

        let own = with_link(
            Some(game("CS2", Some("steam://connect/1.2.3.4:1"))),
            None,
            link_join.clone(),
        );
        assert_eq!(own, Some(game("CS2", Some("steam://connect/1.2.3.4:1"))));

        let named = with_link(None, Some("Source game".into()), link_join).expect("game");
        assert_eq!(named.name, "Source game");
        assert_eq!(named.steam_app_id, None);
        assert!(named.join.is_some());

        assert_eq!(with_link(None, None, None), None);
    }
}
