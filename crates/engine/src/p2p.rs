//! Peer-to-peer connections between Mumcord users (FR-2.35, FR-2.36, spec 04).
//!
//! One encrypted connection per pair of users on a server ([`mumcord_p2p`]), introduced over
//! plugin data ([`DATA_ID`]) and shared by every P2P feature. A feature asks for a stream with
//! [`Engine::p2p_open_stream`] and a stream kind of its own; the other side's accept loop routes
//! each incoming stream by that first byte ([`STREAM_FULL_IMAGE`], …).
//!
//! The connection goes direct or through the relay the server's relay bot announces
//! ([`crate::peer`]). The effective `p2p_mode` of the server, the relay's availability and the
//! consent decide what an offer or answer reveals ([`plan`]); after offer and answer both sides
//! pick the same way ([`route`], FR-4.14): direct first when both sent addresses, else, or when
//! direct finds no path, the relay when both can use it. The offering side asks the bot for the
//! token, the answering side waits for it.
//!
//! Consent: a direct offer or answer reveals this machine's addresses and may open a router
//! port, so neither happens before the user allowed direct connections. While the setting is
//! still unset, the first direct attempt asks the UI once
//! ([`EngineEvent::DirectConsentRequired`]) and waits for [`Engine::p2p_consent_decide`]; an
//! offer that arrives meanwhile is answered through the relay only, or declined without one.
//! "No" never stops the relay (FR-4.5).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use mumble_client_protocol::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use mumble_client_protocol::{ClientIdentity, PluginData};
use mumcord_p2p::quinn::{self, RecvStream, SendStream};
pub use mumcord_p2p::{
    ConnectionPath, DATA_ID, P2pConfig, P2pError, PeerConnection, RelayTransport,
};
use mumcord_p2p::{DeclineReason, P2p, Reveal, SessionId, Side, Signal};
use mumcord_store::{Consent, P2pMode, Store};
use tokio::sync::{Notify, oneshot};

use crate::ServerId;
use crate::files::transfer::Incoming;
use crate::peer::{RelayUnavailable, RelayUse};
use crate::session::{Engine, EngineEvent, EngineResult, SessionCtx, WeakEngine, lock};

/// Feature announced in the Mumcord hello; direct connections are only offered to peers that
/// announced it.
pub const FEATURE: &str = "p2p";

/// First byte of a stream on a direct connection: what it carries.
pub const STREAM_FULL_IMAGE: u8 = 1;
pub const STREAM_SCREEN: u8 = 2;
/// A shared file, on a unidirectional stream of a relayed connection only (FR-7.32).
pub const STREAM_FILE: u8 = 3;
/// Plugin data to one person (spec 09 FR-9.59), on a one-way stream.
pub const STREAM_PLUGIN_DATA: u8 = 4;
/// A direct camera stream, opened by the sharer to one admitted viewer (spec 08 FR-8.92).
pub const STREAM_CAMERA: u8 = 5;
/// History sync v2 between clients (spec 16 FR-16.4): one request and its answer per stream.
pub const STREAM_HISTORY: u8 = crate::history_sync::v2::wire::STREAM_KIND;

/// What a stream of `kind` uses the relay for (FR-7.6); `None` for an unknown kind.
pub(crate) fn stream_use(kind: u8) -> Option<RelayUse> {
    match kind {
        STREAM_FULL_IMAGE => Some(RelayUse::Images),
        STREAM_SCREEN => Some(RelayUse::ScreenShare),
        STREAM_FILE => Some(RelayUse::Files),
        STREAM_PLUGIN_DATA => Some(RelayUse::PluginData),
        STREAM_CAMERA => Some(RelayUse::Camera),
        STREAM_HISTORY => Some(RelayUse::History),
        _ => None,
    }
}

/// How long an offer waits for the other side's answer or decline.
const ANSWER_WAIT: Duration = Duration::from_secs(15);
/// How long a wanted connection waits for the user's answer to the consent question; after
/// that the feature falls back to plugin data and the question stays open.
const CONSENT_WAIT: Duration = Duration::from_secs(60);
/// How long the answering side waits for the relay token. The offering side asks the bot only
/// after its own direct attempt failed, which may end a little later than this side's, and the
/// bot then has up to 5 s (FR-4.14).
const TOKEN_AWAIT: Duration = Duration::from_secs(15);

#[derive(Debug, thiserror::Error)]
pub enum DirectError {
    /// "Peer-to-peer is off" (FR-4.3).
    #[error("peer-to-peer is off")]
    Off,
    /// Direct connections are not allowed and the relay cannot be used either.
    #[error("direct connections are not allowed")]
    NotAllowed,
    /// The relay was needed but cannot be used (FR-4.4, FR-4.11, FR-4.14).
    #[error("the relay cannot be used: {0:?}")]
    Relay(RelayUnavailable),
    #[error("the other person cannot take direct connections")]
    Unsupported,
    #[error("not connected to that server")]
    NotConnected,
    #[error("the other person did not answer")]
    NoAnswer,
    #[error(transparent)]
    P2p(#[from] P2pError),
    #[error("stream on the direct connection failed: {0}")]
    Stream(String),
}

/// A person on a server; sessions are only unique per server.
type Key = (ServerId, u32);

/// How an open P2P connection travels, for the connection info (FR-4.19).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct P2pLink {
    pub path: ConnectionPath,
    /// "IP hidden": this client sent no addresses and the connection goes through the relay,
    /// so the other person does not see this client's IP address.
    pub ip_hidden: bool,
}

/// Whether a new connection may show the direct connection question (FR-2.36).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentPrompt {
    /// The user started the action (sharing, opening a full image): ask while undecided.
    Allowed,
    /// Background work (synced history images): never interrupt the user; while the consent
    /// is undecided only the relay is used, and without it the caller falls back to plugin data.
    Never,
}

/// Whether this side may connect directly (FR-4.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DirectUse {
    Yes,
    /// The consent is still unset: ask before the first direct attempt.
    Ask,
    No,
}

/// What this side may use for one connection, before talking to the peer (FR-4.3 – FR-4.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) direct: DirectUse,
    /// The relay may be used: the offer or answer carries `rl`.
    pub(crate) relay: bool,
}

impl Plan {
    /// The same plan with direct connections allowed as `consent` says, for answering the offer
    /// of a camera this client asked for (spec 08, FR-8.94).
    pub(crate) fn with_direct(self, consent: Consent) -> Self {
        let direct = match consent {
            Consent::Yes => DirectUse::Yes,
            Consent::Unset => DirectUse::Ask,
            Consent::No => DirectUse::No,
        };
        Self { direct, ..self }
    }

    /// What the offer or answer reveals once an open consent question is settled:
    /// `ask_answer` is the answer to it (ignored when nothing was asked).
    pub(crate) fn reveal(self, ask_answer: bool) -> Result<Reveal, DirectError> {
        let direct = match self.direct {
            DirectUse::Yes => true,
            DirectUse::Ask => ask_answer,
            DirectUse::No => false,
        };
        if !direct && !self.relay {
            return Err(DirectError::NotAllowed);
        }
        Ok(Reveal {
            direct,
            relay: self.relay,
        })
    }
}

/// Whether the offer of a camera this client asked for may be answered with addresses although
/// the mode would rather not go direct (spec 08, FR-8.94). The viewer wants that picture and the
/// sender may have no relay broadcast that could serve it, so `relay_first` gives way; the hard
/// "never direct" of `relay_only`, `off` and a turned-off consent still hold.
pub(crate) fn camera_direct_ok(mode: P2pMode, consent: Consent, wanted: bool) -> bool {
    wanted && consent != Consent::No && !matches!(mode, P2pMode::RelayOnly | P2pMode::Off)
}

/// What this side may use given the effective mode of the server, the relay's availability for
/// the feature and the consent (FR-4.3 – FR-4.5). Errors: P2P features are unavailable on this
/// server.
///
/// A relay that is there but does not allow the feature's use (FR-7.7) is not "no relay": "always
/// relay" does not fall back to direct then, and where only the relay could work the error names
/// the disabled use.
pub(crate) fn plan(
    mode: P2pMode,
    relay: Result<(), RelayUnavailable>,
    consent: Consent,
) -> Result<Plan, DirectError> {
    let by_consent = match consent {
        Consent::Yes => DirectUse::Yes,
        Consent::Unset => DirectUse::Ask,
        Consent::No => DirectUse::No,
    };
    let available = relay.is_ok();
    // Only a mode that would use the relay reports its disabled use.
    let use_refused = match relay {
        Err(e @ RelayUnavailable::UseNotAllowed(_)) if mode != P2pMode::DirectOnly => {
            Some(DirectError::Relay(e))
        }
        _ => None,
    };
    if mode == P2pMode::RelayFirst
        && let Some(e) = use_refused
    {
        return Err(e);
    }
    let plan = match mode {
        P2pMode::Off => return Err(DirectError::Off),
        P2pMode::DirectRelay => Plan {
            direct: by_consent,
            relay: available,
        },
        P2pMode::DirectOnly => Plan {
            direct: by_consent,
            relay: false,
        },
        P2pMode::RelayFirst if available => Plan {
            direct: DirectUse::No,
            relay: true,
        },
        // Without a relay "always relay" goes direct (FR-4.4); choosing it never asks
        // (FR-4.5), but a stored "no" still forbids direct.
        P2pMode::RelayFirst => Plan {
            direct: if consent == Consent::No {
                DirectUse::No
            } else {
                DirectUse::Yes
            },
            relay: false,
        },
        P2pMode::RelayOnly => {
            relay.map_err(DirectError::Relay)?;
            Plan {
                direct: DirectUse::No,
                relay: true,
            }
        }
    };
    if plan.direct == DirectUse::No && !plan.relay {
        return Err(use_refused.unwrap_or(DirectError::NotAllowed));
    }
    Ok(plan)
}

/// What a relay-only connection (files, FR-7.31) reveals: no addresses, only `rl`. Needs a
/// mode that allows the relay (not off, not direct only; FR-7.9) and a relay that allows
/// `relay` use; the consent does not matter, as nothing is revealed to the peer.
pub(crate) fn relay_only_reveal(
    mode: P2pMode,
    relay: Result<(), RelayUnavailable>,
) -> Result<Reveal, DirectError> {
    match mode {
        P2pMode::Off => Err(DirectError::Off),
        P2pMode::DirectOnly => Err(DirectError::NotAllowed),
        P2pMode::DirectRelay | P2pMode::RelayFirst | P2pMode::RelayOnly => {
            relay.map_err(DirectError::Relay)?;
            Ok(Reveal {
                direct: false,
                relay: true,
            })
        }
    }
}

/// What follows when the direct attempt is skipped or finds no path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Then {
    Relay,
    /// "The other person can't use the relay (older Mumcord or relay turned off)."
    PeerCannotRelay,
    NoPath,
}

/// The way after offer and answer (FR-4.14, spec 04 section 7.3); both sides get the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Route {
    /// Try direct first.
    pub(crate) direct: bool,
    pub(crate) then: Then,
}

/// Decides the way from what this side revealed and sent and what the peer sent. Between two
/// relay-capable sides an empty address list means "hidden": direct only when both sent
/// addresses. Against a peer without `rl` (older Mumcord, no relay) direct runs as before,
/// even with an empty list.
pub(crate) fn route(own: Reveal, own_sent: bool, peer_sent: bool, peer_relay: bool) -> Route {
    let direct = own.direct && (!peer_relay || (own_sent && peer_sent));
    let then = match (own.relay, peer_relay) {
        (true, true) => Then::Relay,
        (true, false) => Then::PeerCannotRelay,
        (false, _) => Then::NoPath,
    };
    Route { direct, then }
}

/// The effective mode of `server_id` and the consent; "off" when they cannot be read, as
/// nothing may be revealed without knowing.
pub(crate) fn mode_and_consent(store: &Store, server_id: ServerId) -> (P2pMode, Consent) {
    let read = store.settings().and_then(|settings| {
        let mode = store
            .server(server_id)?
            .map_or(settings.p2p_mode, |s| s.effective_p2p_mode(&settings));
        Ok((mode, settings.allow_direct_connections))
    });
    read.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "reading the peer-to-peer settings failed");
        (P2pMode::Off, Consent::No)
    })
}

impl Engine {
    /// The effective P2P mode of `server_id` and whether direct connections are allowed there.
    /// A stored "no" forbids the direct path whatever the mode says (FR-4.3, FR-4.5).
    pub(crate) fn p2p_mode_and_consent_of(&self, server_id: ServerId) -> (P2pMode, Consent) {
        mode_and_consent(&lock(&self.store_handle()), server_id)
    }
}

/// The [`plan`] for `server_id` from the stored settings.
pub(crate) fn plan_for(
    store: &Store,
    server_id: ServerId,
    relay: Result<(), RelayUnavailable>,
) -> Result<Plan, DirectError> {
    let (mode, consent) = mode_and_consent(store, server_id);
    plan(mode, relay, consent)
}

/// Maps a failed relay connection to the reason the UI shows (FR-4.11).
fn relay_error(e: P2pError) -> DirectError {
    match e {
        P2pError::RelayUnreachable => DirectError::Relay(RelayUnavailable::Unreachable),
        P2pError::RelayRefused(refusal) => DirectError::Relay(RelayUnavailable::Refused(refusal)),
        // A relay that shows another certificate than the pinned one is not used (FR-4.9).
        P2pError::RelayCertMismatch => DirectError::Relay(RelayUnavailable::Untrusted),
        // The outer link or the pairing broke: from the user's view the relay is not usable.
        P2pError::RelayFailed => DirectError::Relay(RelayUnavailable::Unreachable),
        other => other.into(),
    }
}

fn sent_candidates(signal: &Signal) -> bool {
    matches!(signal, Signal::Offer { candidates, .. } | Signal::Answer { candidates, .. }
        if !candidates.is_empty())
}

/// What an offer gets back.
enum Reply {
    Signal(Signal),
    /// Both sides offered at once and this side answers the other offer instead.
    Superseded,
}

struct Offer {
    session: SessionId,
    own_hash: String,
    reply: oneshot::Sender<Reply>,
}

/// An open connection and whether this side sent its addresses for it.
struct Link {
    conn: Arc<PeerConnection>,
    sent_candidates: bool,
}

impl Link {
    fn info(&self) -> P2pLink {
        let path = self.conn.path();
        P2pLink {
            path,
            ip_hidden: ip_hidden(self.sent_candidates, path),
        }
    }
}

/// "IP hidden" (FR-4.19): no addresses sent and the connection goes through the relay.
fn ip_hidden(sent_candidates: bool, path: ConnectionPath) -> bool {
    !sent_candidates && path != ConnectionPath::Direct
}

#[derive(Default)]
struct State {
    open: HashMap<Key, Link>,
    /// Own offers waiting for a reply, by the person they went to.
    offers: HashMap<Key, Offer>,
    /// One attempt per person at a time; later callers wait and reuse its connection.
    attempts: HashMap<Key, Arc<tokio::sync::Mutex<()>>>,
}

/// Direct connection state of the engine.
#[derive(Default)]
pub(crate) struct Direct {
    engine: OnceLock<WeakEngine>,
    state: Mutex<State>,
    /// Woken when a connection opens (callers whose offer was superseded wait for it).
    opened: Notify,
    /// Woken when the consent setting changes.
    decided: Notify,
    /// Whether the consent question is showing.
    asking: AtomicBool,
    config: Mutex<P2pConfig>,
    /// Downloads waiting for their file stream.
    files: Arc<Incoming<RecvStream>>,
    /// Plugin data streams (spec 09).
    plugin_relay: crate::plugin_relay::PluginRelay,
}

impl Direct {
    pub(crate) fn bind(&self, engine: WeakEngine) {
        if self.engine.set(engine).is_err() {
            tracing::warn!("direct connections bound twice");
        }
    }

    pub(crate) fn files(&self) -> &Arc<Incoming<RecvStream>> {
        &self.files
    }

    pub(crate) fn plugin_relay(&self) -> &crate::plugin_relay::PluginRelay {
        &self.plugin_relay
    }

    fn engine(&self) -> Option<Engine> {
        self.engine.get().and_then(WeakEngine::upgrade)
    }

    fn open_link<T>(&self, key: Key, f: impl FnOnce(&Link) -> T) -> Option<T> {
        lock(&self.state)
            .open
            .get(&key)
            .filter(|l| l.conn.connection().close_reason().is_none())
            .map(f)
    }

    fn open(&self, key: Key) -> Option<Arc<PeerConnection>> {
        self.open_link(key, |l| l.conn.clone())
    }

    /// Asks the UI for consent unless the question is already showing.
    fn ask(&self, ctx: &SessionCtx) {
        if !self.asking.swap(true, Ordering::Relaxed) {
            ctx.events.emit(EngineEvent::DirectConsentRequired);
        }
    }

    /// Keeps a new connection and starts routing the streams the other side opens.
    fn register(
        &self,
        engine: &Engine,
        key: Key,
        conn: PeerConnection,
        sent_candidates: bool,
    ) -> Arc<PeerConnection> {
        let conn = Arc::new(conn);
        let link = Link {
            conn: conn.clone(),
            sent_candidates,
        };
        let info = link.info();
        let previous = lock(&self.state).open.insert(key, link);
        // A relay-only connection for a file replaces an open direct one (one connection per
        // person); features that ran on the old one continue on the new one.
        let replaced = previous.is_some_and(|previous| {
            let open = previous.conn.connection().close_reason().is_none();
            previous.conn.close();
            open
        });
        tracing::info!(path = ?info.path, "peer-to-peer connection open");
        emit_link(engine, key, Some(info));
        engine.runtime().spawn(accept_streams(
            engine.downgrade(),
            key,
            conn.connection().clone(),
        ));
        engine.runtime().spawn(accept_uni_streams(
            engine.downgrade(),
            key,
            conn.connection().clone(),
            info.path != ConnectionPath::Direct,
        ));
        self.opened.notify_waiters();
        if replaced {
            engine.screen_share_relink(key.0, key.1);
        }
        conn
    }

    /// The connection ended on its own: forget it unless a newer one replaced it. Returns
    /// whether it was forgotten.
    fn closed(&self, key: Key, stable_id: usize) -> bool {
        let mut state = lock(&self.state);
        let current = state
            .open
            .get(&key)
            .is_some_and(|l| l.conn.connection().stable_id() == stable_id);
        if current {
            state.open.remove(&key);
        }
        current
    }

    /// A person on `server_id` left.
    pub(crate) fn forget(&self, server_id: ServerId, session: u32) {
        let mut state = lock(&self.state);
        let key = (server_id, session);
        if let Some(link) = state.open.remove(&key) {
            link.conn.close();
        }
        state.offers.remove(&key);
        state.attempts.remove(&key);
        drop(state);
        if let Some(engine) = self.engine() {
            engine.plugin_relay_left(server_id, session);
            engine.plugin_relay_forget(server_id, session);
        }
    }

    /// The connection to `server_id` (re)synced or ended: sessions are no longer valid.
    pub(crate) fn reset(&self, server_id: ServerId) {
        self.close_where(|(id, _)| *id == server_id);
        if let Some(engine) = self.engine() {
            engine.plugin_relay_reset(server_id);
            engine.plugin_relay_pairs_reset(server_id);
        }
    }

    /// `session` moved to another channel (`own`: the user did): plugin-data broadcasts
    /// follow the user's channel (FR-9.58).
    pub(crate) fn moved(&self, ctx: &crate::session::SessionCtx, session: u32, own: bool) {
        let Some(engine) = self.engine() else {
            return;
        };
        if own {
            engine.plugin_relay_reset(ctx.server_id);
        } else {
            engine.plugin_relay_moved(ctx, session);
        }
    }

    fn close_where(&self, mut matches: impl FnMut(&Key) -> bool) {
        let mut state = lock(&self.state);
        state.open.retain(|key, link| {
            let keep = !matches(key);
            if !keep {
                link.conn.close();
            }
            keep
        });
        state.offers.retain(|key, _| !matches(key));
        state.attempts.retain(|key, _| !matches(key));
    }

    /// The consent setting changed (dialog or Settings → Privacy). Without consent the direct
    /// connections end; relayed ones reveal nothing to the peer and stay (FR-4.5).
    pub(crate) fn consent_changed(&self, consent: Consent) {
        self.asking.store(false, Ordering::Relaxed);
        if consent != Consent::Yes {
            lock(&self.state).open.retain(|_, link| {
                let keep = link.conn.path() != ConnectionPath::Direct;
                if !keep {
                    link.conn.close();
                }
                keep
            });
        }
        self.decided.notify_waiters();
    }

    /// Signalling from another client (session task).
    pub(crate) fn on_plugin_data(&self, ctx: &SessionCtx, data: &PluginData) {
        if data.data_id != DATA_ID {
            return;
        }
        let Some(sender) = data.sender else {
            return;
        };
        let (own, peer_hash) = ctx
            .handle
            .with_state(|s| (s.session, s.users.get(&sender).map(|u| u.cert_hash.clone())));
        let Some(peer_hash) = peer_hash else {
            return;
        };
        if own == Some(sender) {
            return;
        }
        let signal = match Signal::decode(&data.data) {
            Ok(signal) => signal,
            Err(e) => {
                tracing::debug!(error = %e, "ignoring a direct connection message");
                return;
            }
        };
        let key = (ctx.server_id, sender);
        let offer = match signal {
            Signal::Offer { .. } => signal,
            Signal::Answer { session, .. } | Signal::Decline { session, .. } => {
                let mut state = lock(&self.state);
                if state.offers.get(&key).is_some_and(|o| o.session == session)
                    && let Some(offer) = state.offers.remove(&key)
                {
                    // The offering task may have given up already.
                    let _ = offer.reply.send(Reply::Signal(signal));
                }
                return;
            }
        };
        {
            let mut state = lock(&self.state);
            if let Some(own_offer) = state.offers.get(&key) {
                // Both offered at once: the lower certificate hash keeps its offer, so exactly
                // one side answers.
                if peer_hash
                    .as_deref()
                    .is_some_and(|peer| own_offer.own_hash.as_str() < peer)
                {
                    return;
                }
                if let Some(own_offer) = state.offers.remove(&key) {
                    let _ = own_offer.reply.send(Reply::Superseded);
                }
            }
        }
        let Some(engine) = self.engine() else {
            return;
        };
        let ctx = ctx.clone();
        engine.runtime().clone().spawn(async move {
            answer(&engine, &ctx, sender, peer_hash, &offer).await;
        });
    }
}

/// Answers an offer from `from` as the mode, the relay and the consent allow (FR-4.14), or
/// declines it.
async fn answer(
    engine: &Engine,
    ctx: &SessionCtx,
    from: u32,
    peer_hash: Option<String>,
    offer: &Signal,
) {
    let decline = |reason| {
        send(
            ctx,
            from,
            &Signal::Decline {
                session: offer.session(),
                reason,
            },
        );
    };
    let Signal::Offer {
        candidates,
        relay: peer_relay,
        ..
    } = offer
    else {
        return;
    };
    let relay = engine.relays().availability(ctx.server_id);
    let plan = plan_for(&ctx.store(), ctx.server_id, relay);
    // A viewer that asked for this camera accepts the sender's direct stream even in
    // `relay_first`: the sender may have no broadcast to serve it (FR-8.94).
    let (mode, consent) = mode_and_consent(&ctx.store(), ctx.server_id);
    let camera = camera_direct_ok(
        mode,
        consent,
        engine.camera_wants_direct(ctx.server_id, from),
    );
    let plan = plan.map(|plan| {
        if camera {
            plan.with_direct(consent)
        } else {
            plan
        }
    });
    // An offer through the relay without addresses (relay first, or a file) never goes direct
    // (`route`): answering with addresses would only reveal them, so neither side does.
    let relay_only = *peer_relay && candidates.is_empty();
    let reveal = match plan {
        Ok(plan) if relay_only => plan.reveal(false).and_then(|reveal| {
            if reveal.relay {
                Ok(Reveal {
                    direct: false,
                    relay: true,
                })
            } else {
                Err(DirectError::NotAllowed)
            }
        }),
        Ok(plan) => {
            if plan.direct == DirectUse::Ask {
                // Not waiting for the user here: the offer would time out meanwhile.
                engine.direct().ask(ctx);
            }
            plan.reveal(false)
        }
        Err(e) => Err(e),
    };
    let reveal = match reveal {
        Ok(reveal) => reveal,
        Err(e) => {
            tracing::info!(error = %e, "peer-to-peer offer declined");
            let declined = matches!(e, DirectError::Off)
                || (matches!(e, DirectError::NotAllowed) && engine.direct_consent() == Consent::No);
            return decline(if declined {
                DeclineReason::Declined
            } else {
                DeclineReason::Unavailable
            });
        }
    };
    let (Some(peer_hash), Some((p2p, _))) = (peer_hash, engine.p2p().await) else {
        return decline(DeclineReason::Unavailable);
    };
    let pending = match p2p.answer_with(offer, &peer_hash, reveal).await {
        Ok(pending) => pending,
        Err(e) => {
            tracing::info!(error = %e, "peer-to-peer connection not offered back");
            return decline(DeclineReason::Unavailable);
        }
    };
    let own_sent = sent_candidates(pending.signal());
    let route = route(reveal, own_sent, !candidates.is_empty(), *peer_relay);
    send(ctx, from, pending.signal());
    let key = (ctx.server_id, from);
    if route.direct {
        match pending.connect().await {
            Ok(conn) => {
                engine.direct().register(engine, key, conn, own_sent);
                return;
            }
            Err(P2pError::NoDirectPath) => {}
            Err(e) => return tracing::info!(error = %e, "direct connection not established"),
        }
    } else {
        drop(pending);
    }
    if route.then != Then::Relay {
        return tracing::info!(then = ?route.then, "no peer-to-peer path");
    }
    let relayed = async {
        let (ann, token) = engine
            .relay_token_await(ctx.server_id, from, TOKEN_AWAIT)
            .await
            .map_err(DirectError::Relay)?;
        p2p.connect_via_relay(&ann, &token, &peer_hash, Side::Answering)
            .await
            .map_err(relay_error)
    };
    match relayed.await {
        Ok(conn) => {
            engine.direct().register(engine, key, conn, own_sent);
        }
        Err(e) => tracing::info!(error = %e, "relayed connection not established"),
    }
}

/// Tells the UI how the connection to a person travels now (FR-4.19).
fn emit_link(engine: &Engine, key: Key, link: Option<P2pLink>) {
    if let Ok(ctx) = engine.session_ctx_for(key.0) {
        ctx.events.emit(EngineEvent::P2pLinkChanged {
            session: key.1,
            link,
        });
    }
}

fn send(ctx: &SessionCtx, to: u32, signal: &Signal) {
    let bytes = match signal.encode() {
        Ok(bytes) => bytes,
        Err(e) => {
            tracing::warn!(error = %e, "direct connection message not encodable");
            return;
        }
    };
    if let Err(e) = ctx.handle.send_plugin_data(&[to], DATA_ID, bytes) {
        tracing::debug!(error = %e, "direct connection message not sent");
    }
}

/// Routes the streams the other side opens on `connection` until it closes.
async fn accept_streams(engine: WeakEngine, key: Key, connection: quinn::Connection) {
    while let Ok((send, mut recv)) = connection.accept_bi().await {
        let Some(engine) = engine.upgrade() else {
            return;
        };
        engine.runtime().clone().spawn(async move {
            let mut kind = [0u8; 1];
            if let Err(e) = recv.read_exact(&mut kind).await {
                tracing::debug!(error = %e, "direct stream ended before its kind");
                return;
            }
            if let Some(relay_use) = stream_use(kind[0])
                && !relayed_use_allowed(&engine, key, relay_use)
            {
                tracing::debug!(kind = kind[0], "refusing a stream the relay does not allow");
                return;
            }
            match kind[0] {
                STREAM_FULL_IMAGE => {
                    crate::full_image::serve_direct(&engine, key, send, recv).await;
                }
                STREAM_SCREEN => {
                    crate::screen_share::serve_direct(&engine, key.0, key.1, send, recv).await;
                }
                STREAM_CAMERA => {
                    crate::camera::recv::serve_direct(&engine, key.0, key.1, send, recv).await;
                }
                STREAM_HISTORY => {
                    crate::history_sync::serve_fast(&engine, key, send, recv).await;
                }
                other => tracing::debug!(kind = other, "ignoring an unknown direct stream"),
            }
        });
    }
    if let Some(engine) = engine.upgrade()
        && engine.direct().closed(key, connection.stable_id())
    {
        emit_link(&engine, key, None);
    }
    tracing::info!("peer-to-peer connection closed");
}

/// Routes the unidirectional streams the other side opens on `connection` until it closes.
/// Files use them on a relayed connection only (files never go direct, FR-7.9); plugin data
/// on any connection the relay allows it on (spec 09 FR-9.59).
async fn accept_uni_streams(
    engine: WeakEngine,
    key: Key,
    connection: quinn::Connection,
    relayed: bool,
) {
    while let Ok(mut recv) = connection.accept_uni().await {
        let Some(engine) = engine.upgrade() else {
            return;
        };
        engine.runtime().clone().spawn(async move {
            let mut kind = [0u8; 1];
            if let Err(e) = recv.read_exact(&mut kind).await {
                tracing::debug!(error = %e, "stream ended before its kind");
                return;
            }
            match kind[0] {
                STREAM_FILE if relayed && engine.relays().allows(key.0, RelayUse::Files) => {
                    crate::files::transfer::accept(engine.direct().files(), key, recv).await;
                }
                STREAM_PLUGIN_DATA if relayed_use_allowed(&engine, key, RelayUse::PluginData) => {
                    crate::plugin_relay::accept(engine.downgrade(), key, recv).await;
                }
                other => {
                    tracing::debug!(kind = other, relayed, "refusing a one-way stream");
                    let _ = recv.stop(0u32.into());
                }
            }
        });
    }
}

/// Whether the open link to `key` may carry `relay_use`: always when it is direct, else only
/// while the relay allows that use (FR-7.6; the relay may have been opened for another feature).
fn relayed_use_allowed(engine: &Engine, key: Key, relay_use: RelayUse) -> bool {
    let relayed = engine
        .direct()
        .open_link(key, |l| l.conn.path() != ConnectionPath::Direct)
        .unwrap_or(false);
    !relayed || engine.relays().allows(key.0, relay_use)
}

fn client_identity(identity: &mumcord_store::Identity) -> ClientIdentity {
    ClientIdentity {
        chain: vec![CertificateDer::from(identity.cert_der().to_vec())],
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key_pkcs8_der().to_vec())),
    }
}

impl Engine {
    /// The stored consent; "no" when the settings cannot be read, as nothing may be revealed
    /// without consent.
    fn direct_consent(&self) -> Consent {
        self.settings().map_or_else(
            |e| {
                tracing::warn!(error = %e, "reading the direct connection consent failed");
                Consent::No
            },
            |s| s.allow_direct_connections,
        )
    }

    /// Whether the user allows direct connections; asks once while unset (see module docs).
    async fn direct_allowed(&self, ctx: &SessionCtx) -> bool {
        let decided = self.direct().decided.notified();
        tokio::pin!(decided);
        decided.as_mut().enable();
        match self.direct_consent() {
            Consent::Yes => return true,
            Consent::No => return false,
            Consent::Unset => {}
        }
        self.direct().ask(ctx);
        if tokio::time::timeout(CONSENT_WAIT, decided).await.is_err() {
            tracing::info!("no answer to the direct connection question yet");
            // Ask again the next time; the UI shows one question however often it is asked.
            self.direct().asking.store(false, Ordering::Relaxed);
            return false;
        }
        self.direct_consent() == Consent::Yes
    }

    /// A direct connection helper with the user's identity; `None` before the wizard ran.
    async fn p2p(&self) -> Option<(P2p, String)> {
        let identity = match self.stored_identity().await {
            Ok(identity) => identity?,
            Err(e) => {
                tracing::warn!(error = %e, "identity for a direct connection not readable");
                return None;
            }
        };
        let config = lock(&self.direct().config).clone();
        Some((
            P2p::new(&client_identity(&identity), config),
            identity.cert_hash(),
        ))
    }

    /// What a screen-share broadcast through the relay needs from this side (spec 07,
    /// FR-7.40): a P2P mode of `server_id` that uses the relay (not "off" or "direct only").
    pub(crate) fn relay_mode_allows_broadcast(&self, server_id: ServerId) -> bool {
        let Ok(ctx) = self.session_ctx_for(server_id) else {
            return false;
        };
        let (mode, _) = mode_and_consent(&ctx.store(), server_id);
        relay_only_reveal(mode, Ok(())).is_ok()
    }

    /// A relay link helper and the user's identity (certificate and key, for the broadcast key
    /// exchange); `None` before the wizard ran.
    pub(crate) async fn p2p_with_identity(&self) -> Option<(P2p, mumcord_store::Identity)> {
        let identity = match self.stored_identity().await {
            Ok(identity) => identity?,
            Err(e) => {
                tracing::warn!(error = %e, "identity for a relay broadcast not readable");
                return None;
            }
        };
        let config = lock(&self.direct().config).clone();
        Some((P2p::new(&client_identity(&identity), config), identity))
    }

    /// Stores the answer to [`EngineEvent::DirectConsentRequired`] as the
    /// `allow_direct_connections` setting; waiting features continue or fall back.
    pub async fn p2p_consent_decide(&self, allow: bool) -> EngineResult<()> {
        let mut settings = self.settings()?;
        settings.allow_direct_connections = if allow { Consent::Yes } else { Consent::No };
        self.update_settings(settings).await?;
        Ok(())
    }

    /// Whether a P2P connection to `session` on `server_id` is open right now.
    pub fn p2p_connected(&self, server_id: ServerId, session: u32) -> bool {
        self.direct().open((server_id, session)).is_some()
    }

    /// How the open P2P connection to `session` on `server_id` travels (FR-4.19); `None`
    /// without one. Changes arrive as [`EngineEvent::P2pLinkChanged`].
    pub fn p2p_link(&self, server_id: ServerId, session: u32) -> Option<P2pLink> {
        self.direct().open_link((server_id, session), Link::info)
    }

    /// Why the feature with `relay_use` cannot use P2P on `server_id` at all right now (mode,
    /// relay and its allowed uses, consent; FR-4.3, FR-4.4, FR-7.7); `None` when an attempt may
    /// work.
    pub(crate) fn p2p_unavailable(
        &self,
        server_id: ServerId,
        relay_use: RelayUse,
    ) -> Option<DirectError> {
        let relay = self.relays().availability_for(server_id, relay_use);
        let store = self.store_handle();
        let store = lock(&store);
        plan_for(&store, server_id, relay).err()
    }

    /// The open connection to `key` if the feature with `relay_use` may use it: a relayed one
    /// only while the relay allows that use (FR-7.6). A refused one stays open for the features
    /// that may use it; there is one connection per person. With `relay_only` a direct one
    /// counts as none: the caller replaces it with a relayed one.
    fn p2p_open_for(
        &self,
        key: Key,
        relay_use: RelayUse,
        relay_only: bool,
    ) -> Option<Result<Arc<PeerConnection>, DirectError>> {
        let conn = self
            .direct()
            .open(key)
            .filter(|conn| !relay_only || conn.path() != ConnectionPath::Direct)?;
        if relayed_use_allowed(self, key, relay_use) {
            Some(Ok(conn))
        } else {
            Some(Err(DirectError::Relay(RelayUnavailable::UseNotAllowed(
                relay_use,
            ))))
        }
    }

    /// The P2P connection to `session` on `server_id` for a feature with `relay_use`: the open
    /// one, else a new one, direct or through the relay as the mode and the relay's allowed uses
    /// allow (FR-4.14, FR-7.6). Errors mean the feature has to use plugin data (or is
    /// unavailable).
    pub async fn p2p_connection(
        &self,
        server_id: ServerId,
        session: u32,
        relay_use: RelayUse,
    ) -> Result<Arc<PeerConnection>, DirectError> {
        self.p2p_connection_prompting(server_id, session, relay_use, ConsentPrompt::Allowed, false)
            .await
    }

    /// [`Engine::p2p_connection`], asking the consent question only when `prompt` allows it.
    async fn p2p_connection_prompting(
        &self,
        server_id: ServerId,
        session: u32,
        relay_use: RelayUse,
        prompt: ConsentPrompt,
        camera: bool,
    ) -> Result<Arc<PeerConnection>, DirectError> {
        let key = (server_id, session);
        if let Some(open) = self.p2p_open_for(key, relay_use, false) {
            return open;
        }
        let (ctx, peer_hash) = self.p2p_peer(server_id, session)?;
        let relay = self.relays().availability_for(server_id, relay_use);
        // A camera stream is opened because the viewer asked for it and no broadcast can serve
        // it, so `relay_first` gives way (spec 08, FR-8.94); the mode and the consent still hold.
        let (mode, consent) = mode_and_consent(&ctx.store(), server_id);
        let plan = plan_for(&ctx.store(), server_id, relay)?;
        let plan = match camera_direct_ok(mode, consent, camera) {
            true => plan.with_direct(consent),
            false => plan,
        };
        let asked = plan.direct == DirectUse::Ask
            && prompt == ConsentPrompt::Allowed
            && self.direct_allowed(&ctx).await;
        let reveal = plan.reveal(asked)?;
        self.p2p_offer(&ctx, key, &peer_hash, reveal, relay, relay_use, false)
            .await
    }

    /// The P2P connection to `session` on `server_id` through the relay only, for a feature
    /// with `relay_use` that never goes direct (files, FR-7.31): an open relayed one that may
    /// carry it, else a new one with no addresses sent. A new one replaces an open direct one.
    pub(crate) async fn p2p_relay_connection(
        &self,
        server_id: ServerId,
        session: u32,
        relay_use: RelayUse,
    ) -> Result<Arc<PeerConnection>, DirectError> {
        let key = (server_id, session);
        if let Some(open) = self.p2p_open_for(key, relay_use, true) {
            return open;
        }
        let (ctx, peer_hash) = self.p2p_peer(server_id, session)?;
        let relay = self.relays().availability_for(server_id, relay_use);
        let (mode, _) = mode_and_consent(&ctx.store(), server_id);
        let reveal = relay_only_reveal(mode, relay)?;
        self.p2p_offer(&ctx, key, &peer_hash, reveal, relay, relay_use, true)
            .await
    }

    /// The session context and certificate hash of `session`, a Mumcord user with P2P.
    fn p2p_peer(
        &self,
        server_id: ServerId,
        session: u32,
    ) -> Result<(SessionCtx, String), DirectError> {
        let ctx = self
            .session_ctx_for(server_id)
            .map_err(|_| DirectError::NotConnected)?;
        let peer_hash = ctx
            .handle
            .with_state(|s| s.users.get(&session).and_then(|u| u.cert_hash.clone()));
        let Some(peer_hash) = peer_hash else {
            return Err(DirectError::Unsupported);
        };
        if !self.mumcord_user_has_feature(server_id, session, FEATURE) {
            return Err(DirectError::Unsupported);
        }
        Ok((ctx, peer_hash))
    }

    /// Offers a connection to `key` revealing `reveal` and completes it, direct or through the
    /// relay as offer and answer decide (FR-4.14). One attempt per person at a time: a later
    /// caller takes the connection the earlier one opened.
    #[expect(clippy::too_many_arguments, reason = "one private step of two callers")]
    async fn p2p_offer(
        &self,
        ctx: &SessionCtx,
        key: Key,
        peer_hash: &str,
        reveal: Reveal,
        relay: Result<(), RelayUnavailable>,
        relay_use: RelayUse,
        relay_only: bool,
    ) -> Result<Arc<PeerConnection>, DirectError> {
        let (server_id, session) = key;
        let attempt = lock(&self.direct().state)
            .attempts
            .entry(key)
            .or_default()
            .clone();
        let _attempt = attempt.lock().await;
        if let Some(open) = self.p2p_open_for(key, relay_use, relay_only) {
            return open;
        }
        let Some((p2p, own_hash)) = self.p2p().await else {
            return Err(DirectError::Unsupported);
        };
        let offer = p2p.offer_with(peer_hash, reveal).await?;
        let own_sent = sent_candidates(offer.signal());
        let (reply_tx, reply_rx) = oneshot::channel();
        lock(&self.direct().state).offers.insert(
            key,
            Offer {
                session: offer.signal().session(),
                own_hash,
                reply: reply_tx,
            },
        );
        let opened = self.direct().opened.notified();
        tokio::pin!(opened);
        opened.as_mut().enable();
        send(ctx, session, offer.signal());
        let reply = tokio::time::timeout(ANSWER_WAIT, reply_rx).await;
        match reply {
            Ok(Ok(Reply::Signal(reply))) => {
                let Signal::Answer {
                    candidates,
                    relay: peer_relay,
                    ..
                } = &reply
                else {
                    // A decline: `complete` turns it into the error.
                    let conn = offer.complete(&reply).await?;
                    return Ok(self.direct().register(self, key, conn, own_sent));
                };
                let route = route(reveal, own_sent, !candidates.is_empty(), *peer_relay);
                if route.direct {
                    match offer.complete(&reply).await {
                        Ok(conn) => return Ok(self.direct().register(self, key, conn, own_sent)),
                        Err(P2pError::NoDirectPath) => {}
                        Err(e) => return Err(e.into()),
                    }
                } else {
                    drop(offer);
                }
                match route.then {
                    Then::Relay => {}
                    Then::PeerCannotRelay => {
                        return Err(DirectError::Relay(RelayUnavailable::PeerCannotRelay));
                    }
                    // Only the relay could have worked: say why it was not used (FR-7.7).
                    Then::NoPath => {
                        return Err(match relay {
                            Err(e @ RelayUnavailable::UseNotAllowed(_)) => DirectError::Relay(e),
                            _ => P2pError::NoDirectPath.into(),
                        });
                    }
                }
                let (ann, token) = self
                    .relay_token_request(server_id, session, relay_use)
                    .await
                    .map_err(DirectError::Relay)?;
                let conn = p2p
                    .connect_via_relay(&ann, &token, peer_hash, Side::Offering)
                    .await
                    .map_err(relay_error)?;
                Ok(self.direct().register(self, key, conn, own_sent))
            }
            Ok(Ok(Reply::Superseded)) => {
                // The other side's attempt may try direct, then wait for the token and set up
                // the relay.
                let wait =
                    2 * lock(&self.direct().config).connect_timeout + ANSWER_WAIT + TOKEN_AWAIT;
                let deadline = tokio::time::Instant::now() + wait;
                loop {
                    if let Some(open) = self.p2p_open_for(key, relay_use, relay_only) {
                        return open;
                    }
                    if tokio::time::timeout_at(deadline, opened.as_mut())
                        .await
                        .is_err()
                    {
                        return Err(P2pError::NoDirectPath.into());
                    }
                    opened.set(self.direct().opened.notified());
                    opened.as_mut().enable();
                }
            }
            Ok(Err(_)) => Err(DirectError::NotConnected),
            Err(_) => {
                lock(&self.direct().state).offers.remove(&key);
                Err(DirectError::NoAnswer)
            }
        }
    }

    /// Whether a peer-to-peer connection to `session` is open right now.
    pub(crate) fn p2p_link_open(&self, server_id: ServerId, session: u32) -> bool {
        self.direct()
            .open_link((server_id, session), |_| ())
            .is_some()
    }

    /// Opens a stream of `kind` (a `STREAM_*` constant) on the direct connection to `session`,
    /// connecting first when needed. The kind byte is already sent; the other side routes the
    /// stream to its handler for that kind. `prompt` says whether a new connection may ask the
    /// consent question.
    pub async fn p2p_open_stream(
        &self,
        server_id: ServerId,
        session: u32,
        kind: u8,
        prompt: ConsentPrompt,
    ) -> Result<(SendStream, RecvStream), DirectError> {
        let relay_use =
            stream_use(kind).ok_or_else(|| DirectError::Stream(format!("unknown kind {kind}")))?;
        let conn = self
            .p2p_connection_prompting(server_id, session, relay_use, prompt, kind == STREAM_CAMERA)
            .await?;
        let (mut send, recv) = conn
            .connection()
            .open_bi()
            .await
            .map_err(|e| DirectError::Stream(e.to_string()))?;
        send.write_all(&[kind])
            .await
            .map_err(|e| DirectError::Stream(e.to_string()))?;
        Ok((send, recv))
    }

    /// Replaces how direct connections are made (loopback, timeouts) for tests with several
    /// engines on one machine. Also in debug builds, so the integration tests against the fake
    /// server reach it without the `test-backend` feature.
    #[cfg(any(feature = "test-backend", debug_assertions))]
    pub fn p2p_set_config(&self, config: P2pConfig) {
        *lock(&self.direct().config) = config;
    }
}

#[cfg(test)]
mod engine_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_stream_may_go_direct_even_in_relay_first() {
        // `relay_first` gives way for a camera the viewer asked for (spec 08, FR-8.94)…
        assert!(camera_direct_ok(P2pMode::RelayFirst, Consent::Yes, true));
        // …but never for a mode or a consent that forbids direct connections, and only while the
        // viewer actually wants that camera.
        assert!(!camera_direct_ok(P2pMode::RelayOnly, Consent::Yes, true));
        assert!(!camera_direct_ok(P2pMode::Off, Consent::Yes, true));
        assert!(!camera_direct_ok(P2pMode::RelayFirst, Consent::No, true));
        assert!(!camera_direct_ok(P2pMode::RelayFirst, Consent::Yes, false));
    }

    const MODES: [P2pMode; 5] = [
        P2pMode::DirectRelay,
        P2pMode::RelayFirst,
        P2pMode::DirectOnly,
        P2pMode::RelayOnly,
        P2pMode::Off,
    ];
    const CONSENTS: [Consent; 3] = [Consent::Yes, Consent::Unset, Consent::No];

    fn relay(available: bool) -> Result<(), RelayUnavailable> {
        if available {
            Ok(())
        } else {
            Err(RelayUnavailable::NoRelay)
        }
    }

    /// The plan as a short string: direct use and `rl`, or the error.
    fn plan_of(mode: P2pMode, available: bool, consent: Consent) -> String {
        match plan(mode, relay(available), consent) {
            Ok(p) => format!("{:?}{}", p.direct, if p.relay { "+rl" } else { "" }),
            Err(DirectError::Relay(r)) => format!("relay:{r:?}"),
            Err(e) => format!("{e:?}"),
        }
    }

    #[test]
    fn relay_errors_map_to_relay_reasons() {
        let reason = |e| match relay_error(e) {
            DirectError::Relay(r) => Some(r),
            _ => None,
        };
        assert_eq!(
            reason(P2pError::RelayUnreachable),
            Some(RelayUnavailable::Unreachable)
        );
        assert_eq!(
            reason(P2pError::RelayCertMismatch),
            Some(RelayUnavailable::Untrusted)
        );
        assert_eq!(
            reason(P2pError::RelayFailed),
            Some(RelayUnavailable::Unreachable)
        );
        assert_eq!(reason(P2pError::BadPeerHash), None);
    }

    #[test]
    fn plan_follows_mode_relay_and_consent() {
        use Consent::{No, Unset, Yes};
        use P2pMode::*;
        let table = [
            (DirectRelay, true, ["Yes+rl", "Ask+rl", "No+rl"]),
            (DirectRelay, false, ["Yes", "Ask", "NotAllowed"]),
            (RelayFirst, true, ["No+rl", "No+rl", "No+rl"]),
            (RelayFirst, false, ["Yes", "Yes", "NotAllowed"]),
            (DirectOnly, true, ["Yes", "Ask", "NotAllowed"]),
            (DirectOnly, false, ["Yes", "Ask", "NotAllowed"]),
            (RelayOnly, true, ["No+rl", "No+rl", "No+rl"]),
            (
                RelayOnly,
                false,
                ["relay:NoRelay", "relay:NoRelay", "relay:NoRelay"],
            ),
            (Off, true, ["Off", "Off", "Off"]),
            (Off, false, ["Off", "Off", "Off"]),
        ];
        for (mode, available, expected) in table {
            for (consent, expected) in [Yes, Unset, No].into_iter().zip(expected) {
                assert_eq!(
                    plan_of(mode, available, consent),
                    expected,
                    "{mode:?} relay {available} consent {consent:?}"
                );
            }
        }
    }

    #[test]
    fn relay_only_reports_why_the_relay_is_unavailable() {
        let result = plan(
            P2pMode::RelayOnly,
            Err(RelayUnavailable::BotLeft),
            Consent::Yes,
        );
        assert!(matches!(
            result,
            Err(DirectError::Relay(RelayUnavailable::BotLeft))
        ));
    }

    /// The plan when the relay is there but does not allow the feature's use (FR-7.7).
    fn plan_without_use(mode: P2pMode, consent: Consent) -> Result<Plan, DirectError> {
        plan(
            mode,
            Err(RelayUnavailable::UseNotAllowed(RelayUse::ScreenShare)),
            consent,
        )
    }

    #[test]
    fn a_wanted_camera_takes_direct_as_the_consent_allows() {
        let plan = plan(P2pMode::RelayFirst, Ok(()), Consent::Yes).expect("plan");
        assert_eq!((plan.direct, plan.relay), (DirectUse::No, true));
        for (consent, direct) in [
            (Consent::Yes, DirectUse::Yes),
            (Consent::Unset, DirectUse::Ask),
            (Consent::No, DirectUse::No),
        ] {
            let camera = plan.with_direct(consent);
            assert_eq!((camera.direct, camera.relay), (direct, true));
        }
        assert!(matches!(
            relay_error(P2pError::NoDirectPath),
            DirectError::P2p(P2pError::NoDirectPath)
        ));
    }

    fn refused_for_use(result: &Result<Plan, DirectError>) -> bool {
        matches!(
            result,
            Err(DirectError::Relay(RelayUnavailable::UseNotAllowed(
                RelayUse::ScreenShare
            )))
        )
    }

    #[test]
    fn a_disabled_use_never_plans_the_relay() {
        for mode in MODES {
            for consent in CONSENTS {
                if let Ok(plan) = plan_without_use(mode, consent) {
                    assert!(!plan.relay, "{mode:?} {consent:?}");
                }
            }
        }
    }

    #[test]
    fn a_disabled_use_keeps_direct_where_the_mode_allows_it() {
        let plan = plan_without_use(P2pMode::DirectRelay, Consent::Yes).expect("direct");
        assert_eq!(plan.direct, DirectUse::Yes);
        let plan = plan_without_use(P2pMode::DirectOnly, Consent::No);
        assert!(matches!(plan, Err(DirectError::NotAllowed)), "own choice");
    }

    #[test]
    fn where_only_the_relay_would_work_the_disabled_use_is_the_reason() {
        for consent in CONSENTS {
            assert!(refused_for_use(&plan_without_use(
                P2pMode::RelayOnly,
                consent
            )));
            // A relay that exists is no "no relay": "always relay" does not go direct.
            assert!(refused_for_use(&plan_without_use(
                P2pMode::RelayFirst,
                consent
            )));
        }
        assert!(refused_for_use(&plan_without_use(
            P2pMode::DirectRelay,
            Consent::No
        )));
        assert!(matches!(
            plan_without_use(P2pMode::Off, Consent::Yes),
            Err(DirectError::Off)
        ));
    }

    /// The table of spec 16 FR-16.8. History has no rules of its own: a history stream asks
    /// for the relay use `hist` and gets the plan every feature gets. An error means "no fast
    /// link", which the history sync answers with the slow path.
    #[test]
    fn history_follows_the_connection_setting_like_every_other_use() {
        use Consent::{No, Unset, Yes};
        use P2pMode::*;
        let allowed = || Ok(());
        let none = || Err(RelayUnavailable::NoRelay);
        let not_for_history = || Err(RelayUnavailable::UseNotAllowed(RelayUse::History));
        let fast =
            |mode, relay: Result<(), RelayUnavailable>, consent| match plan(mode, relay, consent) {
                Ok(p) => match (p.direct, p.relay) {
                    (DirectUse::Yes, true) => "direct, relay",
                    (DirectUse::Yes, false) => "direct",
                    // Background sync never asks (FR-16.9): undecided counts as "no" there.
                    (DirectUse::Ask, true) => "ask, relay",
                    (DirectUse::Ask, false) => "ask",
                    (DirectUse::No, true) => "relay",
                    (DirectUse::No, false) => "slow",
                },
                Err(_) => "slow",
            };
        let table = [
            (
                DirectRelay,
                ["direct, relay", "ask, relay", "relay"],
                ["direct", "ask", "slow"],
            ),
            (
                RelayFirst,
                ["relay", "relay", "relay"],
                ["direct", "direct", "slow"],
            ),
            (
                DirectOnly,
                ["direct", "ask", "slow"],
                ["direct", "ask", "slow"],
            ),
            (
                RelayOnly,
                ["relay", "relay", "relay"],
                ["slow", "slow", "slow"],
            ),
            (Off, ["slow", "slow", "slow"], ["slow", "slow", "slow"]),
        ];
        for (mode, with_relay, without) in table {
            for (i, consent) in [Yes, Unset, No].into_iter().enumerate() {
                assert_eq!(
                    fast(mode, allowed(), consent),
                    with_relay[i],
                    "{mode:?} {consent:?}"
                );
                assert_eq!(
                    fast(mode, none(), consent),
                    without[i],
                    "{mode:?} {consent:?}"
                );
            }
        }
        // A relay that does not allow `hist` is never used for it; direct stays where the mode
        // allows it (FR-16.55, last row).
        for consent in [Yes, Unset, No] {
            assert_eq!(fast(RelayOnly, not_for_history(), consent), "slow");
            assert_eq!(fast(RelayFirst, not_for_history(), consent), "slow");
        }
        assert_eq!(fast(DirectRelay, not_for_history(), Yes), "direct");
        assert_eq!(fast(DirectOnly, not_for_history(), Yes), "direct");
        assert_eq!(fast(DirectRelay, not_for_history(), No), "slow");
        assert_eq!(stream_use(STREAM_HISTORY), Some(RelayUse::History));
    }

    #[test]
    fn streams_map_to_their_relay_use() {
        assert_eq!(stream_use(STREAM_FULL_IMAGE), Some(RelayUse::Images));
        assert_eq!(stream_use(STREAM_SCREEN), Some(RelayUse::ScreenShare));
        assert_eq!(stream_use(STREAM_FILE), Some(RelayUse::Files));
        assert_eq!(stream_use(STREAM_PLUGIN_DATA), Some(RelayUse::PluginData));
        assert_eq!(stream_use(STREAM_CAMERA), Some(RelayUse::Camera));
        assert_eq!(stream_use(STREAM_HISTORY), Some(RelayUse::History));
        assert_eq!(stream_use(0), None);
    }

    #[test]
    fn files_go_through_the_relay_only_and_reveal_no_addresses() {
        let relay_only = Reveal {
            direct: false,
            relay: true,
        };
        for mode in [
            P2pMode::DirectRelay,
            P2pMode::RelayFirst,
            P2pMode::RelayOnly,
        ] {
            assert_eq!(
                relay_only_reveal(mode, Ok(())).ok(),
                Some(relay_only),
                "{mode:?}"
            );
            assert!(matches!(
                relay_only_reveal(mode, Err(RelayUnavailable::NoRelay)),
                Err(DirectError::Relay(RelayUnavailable::NoRelay))
            ));
            assert!(matches!(
                relay_only_reveal(mode, Err(RelayUnavailable::UseNotAllowed(RelayUse::Files))),
                Err(DirectError::Relay(RelayUnavailable::UseNotAllowed(
                    RelayUse::Files
                )))
            ));
        }
        // The user's own setting forbids the relay (FR-7.9).
        assert!(matches!(
            relay_only_reveal(P2pMode::Off, Ok(())),
            Err(DirectError::Off)
        ));
        assert!(matches!(
            relay_only_reveal(P2pMode::DirectOnly, Ok(())),
            Err(DirectError::NotAllowed)
        ));
    }

    #[test]
    fn an_offer_without_addresses_never_goes_direct() {
        // Why the answer to a relay-only offer sends no addresses either: they would go unused.
        let own = Reveal {
            direct: true,
            relay: true,
        };
        assert_eq!(
            route(own, true, false, true),
            Route {
                direct: false,
                then: Then::Relay
            }
        );
    }

    #[test]
    fn a_settled_question_decides_direct() {
        let ask = Plan {
            direct: DirectUse::Ask,
            relay: true,
        };
        assert_eq!(
            ask.reveal(true).ok(),
            Some(Reveal {
                direct: true,
                relay: true
            })
        );
        assert_eq!(
            ask.reveal(false).ok(),
            Some(Reveal {
                direct: false,
                relay: true
            })
        );
        let ask_without_relay = Plan {
            direct: DirectUse::Ask,
            relay: false,
        };
        assert!(matches!(
            ask_without_relay.reveal(false),
            Err(DirectError::NotAllowed)
        ));
    }

    /// One side of a connection attempt.
    #[derive(Clone, Copy, Debug)]
    enum Client {
        New(P2pMode, Consent),
        /// A Mumcord release before the relay: always addresses, never `rl`.
        Old,
    }

    /// What the side reveals; the offering side's open question is answered with "no", like
    /// the answering side treats it. `None`: it sends nothing (offer not sent or declined).
    fn reveal_of(client: Client, available: bool) -> Option<Reveal> {
        match client {
            Client::Old => Some(Reveal::DIRECT),
            Client::New(mode, consent) => plan(mode, relay(available), consent)
                .and_then(|p| p.reveal(false))
                .ok(),
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Way {
        /// Not tried: one side's mode or consent forbids it.
        Blocked,
        /// Direct first, then this on `NoDirectPath`.
        Direct(Then),
        /// No direct attempt.
        Skip(Then),
    }

    /// The way the offering side `a` goes with the answering side `b`; checks that both
    /// sides decide alike.
    fn way(a: Client, b: Client, available: bool) -> Way {
        let (Some(ra), Some(rb)) = (reveal_of(a, available), reveal_of(b, available)) else {
            return Way::Blocked;
        };
        let a_route = route(ra, ra.direct, rb.direct, rb.relay);
        if let Client::New(..) = b {
            let b_route = route(rb, rb.direct, ra.direct, ra.relay);
            assert_eq!(a_route.direct, b_route.direct, "{a:?} {b:?} {available}");
            assert_eq!(
                a_route.then == Then::Relay,
                b_route.then == Then::Relay,
                "{a:?} {b:?} {available}"
            );
        }
        if a_route.direct {
            Way::Direct(a_route.then)
        } else {
            Way::Skip(a_route.then)
        }
    }

    #[test]
    fn both_sides_always_pick_the_same_way() {
        let mut clients = vec![Client::Old];
        for mode in MODES {
            for consent in CONSENTS {
                clients.push(Client::New(mode, consent));
            }
        }
        for a in clients
            .iter()
            .copied()
            .filter(|c| matches!(c, Client::New(..)))
        {
            for b in clients.iter().copied() {
                for available in [true, false] {
                    way(a, b, available);
                }
            }
        }
    }

    #[test]
    fn decision_follows_fr_4_14() {
        use Consent::{No, Unset, Yes};
        use P2pMode::*;
        let new = Client::New;
        let cases = [
            // AC-4.4 / AC-4.5: direct first, relay when no direct path.
            (
                new(DirectRelay, Yes),
                new(DirectRelay, Yes),
                true,
                Way::Direct(Then::Relay),
            ),
            // AC-4.7: "always relay" hides the address; the relay is used at once.
            (
                new(RelayFirst, Yes),
                new(DirectRelay, Yes),
                true,
                Way::Skip(Then::Relay),
            ),
            (
                new(DirectRelay, Yes),
                new(RelayOnly, Yes),
                true,
                Way::Skip(Then::Relay),
            ),
            // Consent "no" or still unset on one side: never direct, the relay still works.
            (
                new(DirectRelay, No),
                new(DirectRelay, Yes),
                true,
                Way::Skip(Then::Relay),
            ),
            (
                new(DirectRelay, Yes),
                new(DirectRelay, Unset),
                true,
                Way::Skip(Then::Relay),
            ),
            // AC-4.8, AC-4.9.
            (
                new(RelayOnly, Yes),
                new(DirectRelay, Yes),
                false,
                Way::Blocked,
            ),
            (new(Off, Yes), new(DirectRelay, Yes), true, Way::Blocked),
            (new(DirectRelay, Yes), new(Off, Yes), true, Way::Blocked),
            // "Direct only" never sends or uses the relay.
            (
                new(DirectOnly, Yes),
                new(DirectRelay, Yes),
                true,
                Way::Direct(Then::NoPath),
            ),
            (
                new(DirectRelay, Yes),
                new(DirectOnly, Yes),
                true,
                Way::Direct(Then::PeerCannotRelay),
            ),
            (
                new(DirectOnly, Yes),
                new(RelayFirst, Yes),
                true,
                Way::Skip(Then::NoPath),
            ),
            // Older peers: direct as before; the relay is impossible.
            (
                new(DirectRelay, Yes),
                Client::Old,
                true,
                Way::Direct(Then::PeerCannotRelay),
            ),
            (
                new(DirectRelay, Yes),
                Client::Old,
                false,
                Way::Direct(Then::NoPath),
            ),
            (
                new(RelayFirst, Yes),
                Client::Old,
                true,
                Way::Skip(Then::PeerCannotRelay),
            ),
            // No relay on the server: as before the relay existed (FR-4.4, FR-4.12).
            (
                new(DirectRelay, Yes),
                new(DirectRelay, Yes),
                false,
                Way::Direct(Then::NoPath),
            ),
            (
                new(RelayFirst, Yes),
                new(RelayFirst, Unset),
                false,
                Way::Direct(Then::NoPath),
            ),
        ];
        for (a, b, available, expected) in cases {
            assert_eq!(
                way(a, b, available),
                expected,
                "{a:?} {b:?} relay {available}"
            );
        }
    }

    #[test]
    fn ip_is_hidden_only_without_addresses_over_the_relay() {
        let relayed = ConnectionPath::Relay(RelayTransport::Tcp);
        assert!(ip_hidden(false, relayed));
        assert!(!ip_hidden(true, relayed));
        assert!(!ip_hidden(true, ConnectionPath::Direct));
    }
}
