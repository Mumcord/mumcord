//! Geometry and snapshot of the positional audio viewer (spec 25, FR-25.3–FR-25.10).
//!
//! Everything is computed against the listener the playback mixer uses, so the viewer shows
//! exactly what is heard. Coordinates follow Mumble's convention: left-handed, X right, Y up,
//! Z forward, in metres.

use std::time::Duration;

use mumcord_audio::spatial::ListenerState;

/// A person is drawn faded from this long after their last positional packet on (FR-25.7);
/// the same span the "3D" icon uses.
pub const STALE_AFTER: Duration = super::SENDING_TIMEOUT;
/// A person is removed this long after their last positional packet (FR-25.7, Q5).
pub const REMOVE_AFTER: Duration = Duration::from_secs(30);
/// Height difference from which "above" or "below" is added (FR-25.4).
const HEIGHT_WORD: f32 = 2.0;
/// Below this horizontal distance a person counts as straight ahead.
const SAME_SPOT: f32 = 1e-3;

/// One of eight 45° sectors around the listener (FR-25.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sector {
    Ahead,
    AheadRight,
    Right,
    BehindRight,
    Behind,
    BehindLeft,
    Left,
    AheadLeft,
}

/// Whether a person is clearly above or below the listener (FR-25.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Height {
    Level,
    Above,
    Below,
}

/// Where a person is relative to the listener.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Relative {
    /// Metres to the listener's right (negative: left).
    pub side: f32,
    /// Metres in the listener's view direction (negative: behind).
    pub ahead: f32,
    /// Metres above the listener's head direction (negative: below).
    pub up: f32,
    /// Metres along the game's X axis ("North up" map, FR-25.9).
    pub east: f32,
    /// Metres along the game's Z axis ("North up" map).
    pub north: f32,
    /// Straight-line distance in metres, as the mixer uses it.
    pub distance: f32,
    pub sector: Sector,
    pub height: Height,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The sector of a direction given by its right and ahead parts.
pub fn sector(side: f32, ahead: f32) -> Sector {
    if side.hypot(ahead) < SAME_SPOT {
        return Sector::Ahead;
    }
    // Clockwise from ahead, in eighths of a turn.
    let eighths = side.atan2(ahead).to_degrees().rem_euclid(360.0) / 45.0;
    match eighths.round() as u32 % 8 {
        0 => Sector::Ahead,
        1 => Sector::AheadRight,
        2 => Sector::Right,
        3 => Sector::BehindRight,
        4 => Sector::Behind,
        5 => Sector::BehindLeft,
        6 => Sector::Left,
        _ => Sector::AheadLeft,
    }
}

pub fn height(up: f32) -> Height {
    if up >= HEIGHT_WORD {
        Height::Above
    } else if up <= -HEIGHT_WORD {
        Height::Below
    } else {
        Height::Level
    }
}

/// Places `source` relative to `listener`; `None` for invalid positions, which the mixer
/// ignores too.
pub fn relative(listener: &ListenerState, source: [f32; 3]) -> Option<Relative> {
    if !source.iter().all(|c| c.is_finite()) {
        return None;
    }
    let offset = sub(source, listener.position);
    // Left-handed: right = top × front, so top = front × right.
    let top = cross(listener.front, listener.right);
    let side = dot(offset, listener.right);
    let ahead = dot(offset, listener.front);
    let up = dot(offset, top);
    Some(Relative {
        side,
        ahead,
        up,
        east: offset[0],
        north: offset[2],
        distance: dot(offset, offset).sqrt(),
        sector: sector(side, ahead),
        height: height(up),
    })
}

/// The listener's view direction on the game's ground plane, in radians clockwise from the
/// game's forward (+Z) axis; turns the map ("Facing up") or the cone ("North up").
pub fn heading(listener: &ListenerState) -> f32 {
    listener.front[0].atan2(listener.front[2])
}

/// A pose of the own game data, for "Details" (FR-25.10).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ViewerPose {
    pub position: [f32; 3],
    pub front: [f32; 3],
}

/// The own raw game data (FR-25.10). Only ever shown to the user.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewerOwn {
    pub avatar: ViewerPose,
    pub camera: ViewerPose,
    /// The game context as plain text (control characters replaced by spaces).
    pub context: String,
    pub identity: String,
}

/// One person in the viewer (FR-25.4–FR-25.7).
#[derive(Debug, Clone, PartialEq)]
pub struct ViewerPerson {
    pub session: u32,
    /// Plain text from the server.
    pub name: String,
    pub relative: Relative,
    pub in_range: bool,
    /// Whole seconds since the last positional packet.
    pub seconds_since_heard: u32,
    /// Heard longer ago than [`STALE_AFTER`]: drawn faded.
    pub stale: bool,
}

/// What the viewer shows (FR-25.2, FR-25.11–FR-25.14).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewerSnapshot {
    pub enabled: bool,
    pub source: Option<String>,
    pub game: Option<String>,
    /// A voice server is connected.
    pub connected: bool,
    pub min_distance: f32,
    pub max_distance: f32,
    /// See [`heading`]; `None` while no game delivers positions.
    pub heading: Option<f32>,
    pub own: Option<ViewerOwn>,
    /// Alphabetical by name, people out of range last (section 5.1).
    pub people: Vec<ViewerPerson>,
}

/// Sorts people in the stable list order: in range first, then by name, then by session.
pub fn sort_people(people: &mut [ViewerPerson]) {
    people.sort_by(|a, b| {
        b.in_range
            .cmp(&a.in_range)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.session.cmp(&b.session))
    });
}

/// The game context bytes as plain text for "Details".
pub fn context_text(context: &[u8]) -> String {
    String::from_utf8_lossy(context)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facing(front: [f32; 3]) -> ListenerState {
        ListenerState::new([0.0; 3], front, [0.0, 1.0, 0.0], 1.0, 15.0).expect("listener")
    }

    #[test]
    fn eight_sectors_clockwise_from_ahead() {
        let cases = [
            ((0.0, 1.0), Sector::Ahead),
            ((1.0, 1.0), Sector::AheadRight),
            ((1.0, 0.0), Sector::Right),
            ((1.0, -1.0), Sector::BehindRight),
            ((0.0, -1.0), Sector::Behind),
            ((-1.0, -1.0), Sector::BehindLeft),
            ((-1.0, 0.0), Sector::Left),
            ((-1.0, 1.0), Sector::AheadLeft),
            // Sector borders lie at 22.5°.
            ((0.40, 1.0), Sector::Ahead),
            ((0.42, 1.0), Sector::AheadRight),
            ((-0.40, 1.0), Sector::Ahead),
            ((0.0, 0.0), Sector::Ahead),
        ];
        for ((side, ahead), want) in cases {
            assert_eq!(sector(side, ahead), want, "side {side}, ahead {ahead}");
        }
    }

    #[test]
    fn height_words_from_two_metres() {
        assert_eq!(height(1.9), Height::Level);
        assert_eq!(height(2.0), Height::Above);
        assert_eq!(height(-2.0), Height::Below);
        assert_eq!(height(-1.0), Height::Level);
    }

    #[test]
    fn positions_relative_to_the_listener() {
        let l = facing([0.0, 0.0, 1.0]);
        let left = relative(&l, [-3.0, 0.0, 0.0]).expect("valid");
        assert_eq!(left.sector, Sector::Left);
        assert!((left.distance - 3.0).abs() < 1e-5);
        assert_eq!(
            relative(&l, [0.0, 0.0, 8.0]).expect("valid").sector,
            Sector::Ahead
        );

        // AC-25.4: ahead and 5 m up.
        let above = relative(&l, [0.0, 5.0, 4.0]).expect("valid");
        assert_eq!((above.sector, above.height), (Sector::Ahead, Height::Above));
        assert!((above.distance - 41f32.sqrt()).abs() < 1e-5);

        assert!(relative(&l, [f32::NAN, 0.0, 0.0]).is_none());
    }

    #[test]
    fn turning_the_camera_turns_the_sectors_not_the_game_axes() {
        // AC-25.6: facing +X, a person at -X is behind.
        let l = facing([1.0, 0.0, 0.0]);
        let r = relative(&l, [-3.0, 0.0, 0.0]).expect("valid");
        assert_eq!(r.sector, Sector::Behind);
        assert!((r.east + 3.0).abs() < 1e-5 && r.north.abs() < 1e-5);
        assert!((heading(&l) - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        assert!(heading(&facing([0.0, 0.0, 1.0])).abs() < 1e-5);
    }

    #[test]
    fn list_order_is_alphabetical_with_out_of_range_last() {
        let person = |session, name: &str, in_range| ViewerPerson {
            session,
            name: name.into(),
            relative: relative(&facing([0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]).expect("valid"),
            in_range,
            seconds_since_heard: 0,
            stale: false,
        };
        let mut people = vec![
            person(1, "far", false),
            person(2, "mira", true),
            person(3, "Ayla", true),
        ];
        sort_people(&mut people);
        let names: Vec<_> = people.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Ayla", "mira", "far"]);
    }

    #[test]
    fn context_is_plain_text() {
        assert_eq!(context_text(b"Link\0game"), "Link game");
        assert_eq!(context_text(&[0xff, b'a']), "\u{fffd}a");
    }
}
