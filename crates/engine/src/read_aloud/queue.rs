//! The read-aloud queue and its flood rules (spec 22 section 4.7) as plain logic. Time comes
//! in as an argument, so tests drive it.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use mumcord_store::ServerId;
use tokio::time::Instant;

/// Items waiting behind the one being spoken (FR-22.31).
pub const MAX_WAITING: usize = 5;
/// Waiting longer than this drops an item unspoken (FR-22.32).
pub const MAX_AGE: Duration = Duration::from_secs(30);
/// Messages accepted from one person within [`FLOOD_WINDOW`] (FR-22.33).
pub const MAX_PER_PERSON: usize = 3;
/// Window of the per-person limit and of the duplicate rule (FR-22.33, FR-22.35).
pub const FLOOD_WINDOW: Duration = Duration::from_secs(10);

/// One line waiting to be spoken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The server the item came from; its items go when it disconnects (FR-22.37).
    pub server: Option<ServerId>,
    /// Who sent it, for the per-person rules; `None` for items without a person.
    pub sender: Option<String>,
    /// The finished, cleaned line.
    pub line: String,
    pub arrived: Instant,
    /// The UI's key of the chat message, so the chat can mark it while it waits or is spoken
    /// (section 5.3); `None` for events.
    pub id: Option<String>,
    /// Set on joins and leaves: the line that replaces them when they come in a burst
    /// (FR-22.34).
    pub burst: Option<String>,
}

/// Why an item was not queued or left the queue unspoken. Logged without any text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropped {
    /// The person sent more than [`MAX_PER_PERSON`] within [`FLOOD_WINDOW`].
    Flood,
    /// The same text from the same person again within [`FLOOD_WINDOW`].
    Duplicate,
    /// The oldest waiting item made room for a new one.
    QueueFull,
    /// It waited longer than [`MAX_AGE`].
    TooOld,
    /// A join or leave merged into the burst line of one already waiting.
    Burst,
}

#[derive(Debug)]
struct Sender {
    accepted: VecDeque<Instant>,
    /// Over the limit: dropped until a quiet [`FLOOD_WINDOW`].
    flooding: bool,
    last_seen: Instant,
    last_line: String,
    last_line_at: Instant,
}

#[derive(Debug, Default)]
pub struct Queue {
    waiting: VecDeque<Item>,
    senders: HashMap<String, Sender>,
}

impl Queue {
    /// Queues `item` unless a flood rule drops it. A full queue drops its oldest item, which is
    /// returned so the caller can count it.
    pub fn push(&mut self, item: Item) -> Result<Option<Item>, Dropped> {
        let now = item.arrived;
        self.senders
            .retain(|_, s| now.saturating_duration_since(s.last_seen) < FLOOD_WINDOW);
        if let Some(sender) = item.sender.clone() {
            self.admit(sender, &item.line, now)?;
        }
        // A join or leave while another one waits: both become the one burst line (FR-22.34).
        if let Some(burst) = &item.burst
            && let Some(waiting) = self.waiting.iter_mut().find(|w| w.burst.is_some())
        {
            burst.clone_into(&mut waiting.line);
            return Err(Dropped::Burst);
        }
        let dropped = if self.waiting.len() >= MAX_WAITING {
            self.waiting.pop_front()
        } else {
            None
        };
        self.waiting.push_back(item);
        Ok(dropped)
    }

    fn admit(&mut self, sender: String, line: &str, now: Instant) -> Result<(), Dropped> {
        let Some(state) = self.senders.get_mut(&sender) else {
            self.senders.insert(
                sender,
                Sender {
                    accepted: VecDeque::from([now]),
                    flooding: false,
                    last_seen: now,
                    last_line: line.to_owned(),
                    last_line_at: now,
                },
            );
            return Ok(());
        };
        if state.last_line == line
            && now.saturating_duration_since(state.last_line_at) < FLOOD_WINDOW
        {
            state.last_line_at = now;
            return Err(Dropped::Duplicate);
        }
        state.last_seen = now;
        state
            .accepted
            .retain(|t| now.saturating_duration_since(*t) < FLOOD_WINDOW);
        if state.flooding || state.accepted.len() >= MAX_PER_PERSON {
            state.flooding = true;
            return Err(Dropped::Flood);
        }
        state.accepted.push_back(now);
        line.clone_into(&mut state.last_line);
        state.last_line_at = now;
        Ok(())
    }

    /// The next item to speak; items that waited too long are dropped and counted.
    pub fn next(&mut self, now: Instant) -> (Option<Item>, usize) {
        let before = self.waiting.len();
        self.waiting
            .retain(|item| now.saturating_duration_since(item.arrived) <= MAX_AGE);
        let too_old = before - self.waiting.len();
        (self.waiting.pop_front(), too_old)
    }

    /// The keys of the waiting items in the order they will be spoken; `None` for events.
    pub fn waiting_ids(&self) -> Vec<Option<String>> {
        self.waiting.iter().map(|i| i.id.clone()).collect()
    }

    /// Empties the queue (Stop all, turning off, Do Not Disturb, deafen).
    pub fn clear(&mut self) {
        self.waiting.clear();
    }

    /// Drops the items of a server that disconnected (FR-22.37).
    pub fn forget_server(&mut self, server: ServerId) {
        self.waiting.retain(|item| item.server != Some(server));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.waiting.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(sender: &str, line: &str, at: Instant) -> Item {
        Item {
            server: Some(1),
            sender: Some(sender.into()),
            line: line.into(),
            arrived: at,
            id: Some(line.into()),
            burst: None,
        }
    }

    fn presence(line: &str, at: Instant) -> Item {
        Item {
            server: Some(1),
            sender: None,
            line: line.into(),
            arrived: at,
            id: None,
            burst: Some("burst".into()),
        }
    }

    #[test]
    fn joins_and_leaves_while_one_waits_become_one_burst_line() {
        let t = Instant::now();
        let mut q = Queue::default();
        q.push(presence("Mara joined.", t)).expect("queued");
        q.push(item("a", "hi", t)).expect("queued");
        for name in ["Jonas", "Tess", "Alex", "Ben"] {
            let joined = format!("{name} joined.");
            assert_eq!(q.push(presence(&joined, t)), Err(Dropped::Burst));
        }
        assert_eq!(q.next(t).0.map(|i| i.line), Some("burst".into()));
        assert_eq!(q.next(t).0.map(|i| i.line), Some("hi".into()));
        // Nothing waits any more: the next join is read as itself.
        q.push(presence("Ben left.", t)).expect("queued");
        assert_eq!(q.next(t).0.map(|i| i.line), Some("Ben left.".into()));
    }

    #[test]
    fn waiting_ids_name_the_waiting_messages_in_order() {
        let t = Instant::now();
        let mut q = Queue::default();
        q.push(item("a", "one", t)).expect("queued");
        q.push(presence("Mara joined.", t)).expect("queued");
        q.push(item("b", "two", t)).expect("queued");
        assert_eq!(
            q.waiting_ids(),
            vec![Some("one".to_owned()), None, Some("two".to_owned())]
        );
    }

    #[test]
    fn at_most_five_wait_and_the_oldest_makes_room() {
        let t = Instant::now();
        let mut q = Queue::default();
        for n in 0..8 {
            let dropped = q
                .push(item(&format!("p{n}"), &format!("m{n}"), t))
                .expect("queued");
            assert_eq!(dropped.is_some(), n >= MAX_WAITING, "push {n}");
        }
        assert_eq!(q.len(), MAX_WAITING);
        assert_eq!(q.next(t).0.map(|i| i.line), Some("m3".into()));
    }

    #[test]
    fn items_older_than_thirty_seconds_are_dropped_unspoken() {
        let t = Instant::now();
        let mut q = Queue::default();
        q.push(item("a", "old", t)).expect("queued");
        q.push(item("b", "new", t + Duration::from_secs(20)))
            .expect("queued");
        let (next, too_old) = q.next(t + Duration::from_secs(31));
        assert_eq!(next.map(|i| i.line), Some("new".into()));
        assert_eq!(too_old, 1);
    }

    #[test]
    fn three_messages_per_person_until_ten_quiet_seconds() {
        let t = Instant::now();
        let mut q = Queue::default();
        let mut accepted = 0;
        for n in 0..10_u64 {
            let at = t + Duration::from_millis(n * 300);
            if q.push(item("spam", &format!("m{n}"), at)).is_ok() {
                accepted += 1;
            }
        }
        assert_eq!(accepted, MAX_PER_PERSON);
        // Still flooding: less than ten seconds since the last message.
        let at = t + Duration::from_millis(2700 + 9000);
        assert_eq!(q.push(item("spam", "again", at)), Err(Dropped::Flood));
        // Ten quiet seconds later, the next one is read again.
        let at = at + FLOOD_WINDOW;
        assert!(q.push(item("spam", "after", at)).is_ok());
        // Other people are not affected.
        assert!(q.push(item("other", "hi", t)).is_ok());
    }

    #[test]
    fn the_same_text_twice_in_a_row_is_read_once() {
        let t = Instant::now();
        let mut q = Queue::default();
        assert!(q.push(item("a", "gg", t)).is_ok());
        assert_eq!(
            q.push(item("a", "gg", t + Duration::from_secs(2))),
            Err(Dropped::Duplicate)
        );
        assert!(q.push(item("b", "gg", t)).is_ok(), "another person");
        assert!(q.push(item("a", "gg", t + Duration::from_secs(13))).is_ok());
    }

    #[test]
    fn a_disconnected_server_loses_its_items() {
        let t = Instant::now();
        let mut q = Queue::default();
        q.push(item("a", "x", t)).expect("queued");
        q.push(Item {
            server: Some(2),
            ..item("b", "y", t)
        })
        .expect("queued");
        q.forget_server(1);
        assert_eq!(q.next(t).0.map(|i| i.line), Some("y".into()));
        assert!(q.next(t).0.is_none());
    }
}
