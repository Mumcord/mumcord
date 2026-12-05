//! The reactions under a message as the UI shows them (section 5.3, 5.4): one chip per emoji,
//! ordered by the first reaction to it this client learned of, with who reacted.

use std::collections::HashMap;

use mumcord_store::{ReactionSource, ReactionTarget, ServerId, StoredReaction};
use serde::Serialize;

use crate::chat::ChatMessageView;
use crate::session::{Engine, EngineEvent, SessionCtx, lock};

/// One person who reacted with an emoji.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReactorView {
    /// The current name when a session with that certificate is online, else the last one
    /// seen (FR-27.61). Plain text from the server: untrusted.
    pub name: String,
    /// The user (on any device with the own certificate, FR-27.36).
    pub own: bool,
}

/// One chip: an emoji and who reacted with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReactionView {
    pub emoji: String,
    pub count: u32,
    /// Whether the user's own reaction is among them.
    pub own: bool,
    /// The user first, then the others in the order they reacted (section 5.4).
    pub reactors: Vec<ReactorView>,
    /// Holders whose history some of these reactions came from (FR-27.34), in order.
    pub reporters: Vec<String>,
}

/// What a reactor key (`cert:<hash>` or `name:<name>`) says about the person.
fn reactor_cert(reactor: &str) -> Option<&str> {
    reactor.strip_prefix("cert:")
}

/// Groups stored reactions into chips. `own` is the user's reactor key, `online` the current
/// names by certificate, and `hidden` says which reactors are blocked (FR-27.37).
pub(crate) fn chips(
    rows: Vec<StoredReaction>,
    own: Option<&str>,
    online: &HashMap<String, String>,
    hidden: impl Fn(Option<&str>, &str) -> bool,
) -> Vec<ReactionView> {
    let mut chips: Vec<ReactionView> = Vec::new();
    for row in rows {
        let state = row.state;
        let cert = reactor_cert(&state.reactor);
        if hidden(cert, &state.reactor_name) {
            continue;
        }
        let is_own = own == Some(state.reactor.as_str());
        let name = cert
            .and_then(|c| online.get(c))
            .cloned()
            .unwrap_or(state.reactor_name);
        let index = match chips.iter().position(|c| c.emoji == state.emoji) {
            Some(index) => index,
            None => {
                chips.push(ReactionView {
                    emoji: state.emoji,
                    count: 0,
                    own: false,
                    reactors: Vec::new(),
                    reporters: Vec::new(),
                });
                chips.len() - 1
            }
        };
        let chip = &mut chips[index];
        chip.count += 1;
        let reactor = ReactorView { name, own: is_own };
        if is_own {
            chip.own = true;
            chip.reactors.insert(0, reactor);
        } else {
            chip.reactors.push(reactor);
        }
        if state.source == ReactionSource::SecondHand
            && let Some(reporter) = state.reporter
            && !chip.reporters.contains(&reporter)
        {
            chip.reporters.push(reporter);
        }
    }
    chips
}

impl Engine {
    /// The chips of each of the stored messages `ids` on the connected server of `ctx`.
    pub(crate) fn reaction_chips(
        &self,
        ctx: &SessionCtx,
        ids: &[i64],
    ) -> HashMap<i64, Vec<ReactionView>> {
        let rows = match lock(&self.store_handle()).message_reactions(ids) {
            Ok(rows) => rows,
            Err(e) => {
                // The messages then show without chips; better than failing to load them.
                tracing::warn!(error = %e, "reading reactions failed");
                return HashMap::new();
            }
        };
        if rows.is_empty() {
            return HashMap::new();
        }
        let (own, own_cert, online) = ctx.handle.with_state(|s| {
            let me = s.own_user();
            let own_cert = me.and_then(|u| u.cert_hash.clone());
            let own = me.map(|u| match &u.cert_hash {
                Some(cert) => format!("cert:{cert}"),
                None => format!("name:{}", u.name),
            });
            let online: HashMap<String, String> = s
                .users
                .values()
                .filter_map(|u| u.cert_hash.clone().map(|c| (c, u.name.clone())))
                .collect();
            (own, own_cert, online)
        });
        let blocked = lock(self.blocked_state()).clone();
        let server = ctx.server_id;
        rows.into_iter()
            .map(|(id, rows)| {
                let hidden = |cert: Option<&str>, name: &str| {
                    crate::blocking::blocks(&blocked, own_cert.as_deref(), server, cert, name)
                };
                (id, chips(rows, own.as_deref(), &online, hidden))
            })
            .collect()
    }

    /// Tells the UI the new chips of every stored message `target` names. Nothing else: no
    /// notification, sound, unread count or announcement (FR-27.59).
    pub(crate) fn emit_reactions(&self, server_id: ServerId, target: &ReactionTarget) {
        let Ok(ctx) = self.session_ctx_for(server_id) else {
            return;
        };
        let ids = match lock(&self.store_handle()).messages_for_reaction(server_id, target) {
            Ok(ids) => ids,
            Err(e) => {
                tracing::warn!(error = %e, "finding the messages of a reaction failed");
                return;
            }
        };
        let mut chips = self.reaction_chips(&ctx, &ids);
        for id in ids {
            self.events()
                .for_server(server_id)
                .emit(EngineEvent::ReactionsChanged {
                    server_id,
                    message_id: id.to_string(),
                    reactions: chips.remove(&id).unwrap_or_default(),
                });
        }
    }
}

/// Puts the chips onto the views of stored messages of the connected server of `ctx`.
pub(crate) fn with_reactions(engine: &Engine, ctx: &SessionCtx, views: &mut [ChatMessageView]) {
    let ids: Vec<i64> = views.iter().filter_map(|v| v.id.parse().ok()).collect();
    let mut chips = engine.reaction_chips(ctx, &ids);
    for view in views {
        if let Some(found) = view.id.parse().ok().and_then(|id: i64| chips.remove(&id)) {
            view.reactions = found;
        }
    }
}

#[cfg(test)]
mod tests {
    use mumcord_store::ReactionState;

    use super::*;

    fn row(
        reactor: &str,
        emoji: &str,
        source: ReactionSource,
        reporter: Option<&str>,
    ) -> StoredReaction {
        StoredReaction {
            state: ReactionState {
                reactor: reactor.into(),
                reactor_name: reactor.trim_start_matches("cert:").into(),
                emoji: emoji.into(),
                added: true,
                at: 1,
                source,
                reporter: reporter.map(Into::into),
            },
            first_seen: 1,
        }
    }

    #[test]
    fn chips_keep_their_order_and_put_the_user_first() {
        let first = ReactionSource::FirstHand;
        let rows = vec![
            row("cert:bb", "👍", first, None),
            row("cert:cc", "🎉", first, None),
            row("cert:me", "👍", ReactionSource::Own, None),
            row("cert:dd", "👍", ReactionSource::SecondHand, Some("Holder")),
            row("cert:blocked", "😢", first, None),
        ];
        let online = HashMap::from([("bb".to_owned(), "Bea now".to_owned())]);
        let chips = chips(rows, Some("cert:me"), &online, |cert, _| {
            cert == Some("blocked")
        });
        assert_eq!(chips.len(), 2);
        assert_eq!(chips[0].emoji, "👍");
        assert_eq!(chips[0].count, 3);
        assert!(chips[0].own);
        let names: Vec<_> = chips[0].reactors.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["me", "Bea now", "dd"]);
        assert_eq!(chips[0].reporters, ["Holder"]);
        assert_eq!(chips[1].emoji, "🎉");
        assert!(!chips[1].own);
    }
}
