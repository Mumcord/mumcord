//! What Mumcord shows in a game: its options for that game ([`Config`]) and who is in the
//! channel ([`Scene`]). Travels as the opaque content of the `ingame-overlay` protocol; the
//! in-game layer decodes it and draws it with [`crate::render`].
//!
//! Format: `u8` corner, `u8` size %, `u8` opacity %, `u8` flags (bit 0 whole channel, bit 1
//! channel name), str channel name, `u8` count (≤ [`MAX_PEOPLE`]), per person: `u8` flags
//! (bit 0 talking, bit 1 muted, bit 2 deafened, bit 3 self), str name. Strings as in
//! `ingame_overlay::wire::put_str`. Mumcord sends empty content (draw nothing) while the overlay
//! is off for the game, so an encoded content always means "enabled".

use ingame_overlay::Corner;
use ingame_overlay::wire::{DecodeError, Reader, put_str};

/// At most this many people are listed.
pub const MAX_PEOPLE: usize = 16;

/// Mumcord's decision and options for one game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// Draw at all. False: Mumcord sends empty content and the game side draws nothing.
    pub enabled: bool,
    pub corner: Corner,
    /// Size in percent of the default (50–200).
    pub size_percent: u8,
    /// Opacity in percent (20–100).
    pub opacity_percent: u8,
    /// List everyone in the own channel, not only who is talking.
    pub show_whole_channel: bool,
    pub show_channel_name: bool,
}

impl Config {
    /// "Draw nothing".
    pub const DISABLED: Config = Config {
        enabled: false,
        corner: Corner::TopLeft,
        size_percent: 100,
        opacity_percent: 90,
        show_whole_channel: false,
        show_channel_name: true,
    };
}

/// One person shown in the overlay. `name` is plain text from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub talking: bool,
    pub muted: bool,
    pub deafened: bool,
    pub is_self: bool,
}

/// What the overlay shows right now. Empty `people`: nothing to draw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scene {
    /// Own channel name, empty when it should not be shown.
    pub channel: String,
    pub people: Vec<Person>,
}

fn corner_code(corner: Corner) -> u8 {
    match corner {
        Corner::TopLeft => 0,
        Corner::TopRight => 1,
        Corner::BottomLeft => 2,
        Corner::BottomRight => 3,
    }
}

fn corner_from_code(code: u8) -> Option<Corner> {
    Some(match code {
        0 => Corner::TopLeft,
        1 => Corner::TopRight,
        2 => Corner::BottomLeft,
        3 => Corner::BottomRight,
        _ => return None,
    })
}

/// The content for a game: empty while `config` is disabled. Over [`MAX_PEOPLE`] people are cut.
/// At most 5 + 256 + 16 × 256 bytes, well below the protocol's content limit.
pub fn encode(config: &Config, scene: &Scene) -> Vec<u8> {
    if !config.enabled {
        return Vec::new();
    }
    let mut out = vec![
        corner_code(config.corner),
        config.size_percent,
        config.opacity_percent,
        u8::from(config.show_whole_channel) | (u8::from(config.show_channel_name) << 1),
    ];
    put_str(&mut out, &scene.channel);
    let people = &scene.people[..scene.people.len().min(MAX_PEOPLE)];
    // At most MAX_PEOPLE (16), fits a u8.
    out.push(u8::try_from(people.len()).unwrap_or(0));
    for p in people {
        out.push(
            u8::from(p.talking)
                | (u8::from(p.muted) << 1)
                | (u8::from(p.deafened) << 2)
                | (u8::from(p.is_self) << 3),
        );
        put_str(&mut out, &p.name);
    }
    out
}

/// Decodes non-empty content; the result is always enabled.
pub fn decode(content: &[u8]) -> Result<(Config, Scene), DecodeError> {
    let mut r = Reader::new(content);
    let corner = corner_from_code(r.u8()?).ok_or(DecodeError::Invalid)?;
    let size_percent = r.u8()?;
    let opacity_percent = r.u8()?;
    let flags = r.u8()?;
    let config = Config {
        enabled: true,
        corner,
        size_percent,
        opacity_percent,
        show_whole_channel: flags & 1 != 0,
        show_channel_name: flags & 2 != 0,
    };
    let channel = r.str()?;
    let count = usize::from(r.u8()?);
    if count > MAX_PEOPLE {
        return Err(DecodeError::Invalid);
    }
    let mut people = Vec::with_capacity(count);
    for _ in 0..count {
        let flags = r.u8()?;
        people.push(Person {
            talking: flags & 1 != 0,
            muted: flags & 2 != 0,
            deafened: flags & 4 != 0,
            is_self: flags & 8 != 0,
            name: r.str()?,
        });
    }
    r.finish()?;
    Ok((config, Scene { channel, people }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config {
            enabled: true,
            corner: Corner::BottomRight,
            size_percent: 150,
            opacity_percent: 40,
            show_whole_channel: true,
            show_channel_name: false,
        }
    }

    fn person(name: &str) -> Person {
        Person {
            name: name.into(),
            talking: true,
            muted: false,
            deafened: true,
            is_self: true,
        }
    }

    #[test]
    fn content_round_trips() {
        let scene = Scene {
            channel: "Lobby".into(),
            people: vec![person("Ana"), person("Bö")],
        };
        let content = encode(&config(), &scene);
        assert_eq!(decode(&content), Ok((config(), scene)));
    }

    #[test]
    fn disabled_configs_send_nothing() {
        assert!(encode(&Config::DISABLED, &Scene::default()).is_empty());
    }

    #[test]
    fn scenes_are_capped() {
        let scene = Scene {
            channel: String::new(),
            people: (0..40).map(|i| person(&format!("P{i}"))).collect(),
        };
        let (_, decoded) = decode(&encode(&config(), &scene)).expect("decode");
        assert_eq!(decoded.people.len(), MAX_PEOPLE);
    }

    #[test]
    fn malformed_content_is_rejected() {
        let content = encode(&config(), &Scene::default());
        assert_eq!(decode(&[]), Err(DecodeError::Length));
        assert_eq!(decode(&[9, 100, 100, 0, 0, 0]), Err(DecodeError::Invalid));
        let mut extra = content.clone();
        extra.push(0);
        assert_eq!(decode(&extra), Err(DecodeError::Length));
        let mut too_many = content;
        *too_many.last_mut().expect("count") = 17;
        assert_eq!(decode(&too_many), Err(DecodeError::Invalid));
    }
}
