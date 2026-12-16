//! Companion update notice for admins (spec 18, issue #962).
//!
//! Mumbot and Mumpeer are optional services run by whoever runs the Mumble server. When the
//! user holds Write on the root channel of a connected server and a companion there is older
//! than its latest stable release, the UI is told so. Three inputs are combined per server:
//! the rights at the root channel, the versions the companions announce, and the latest
//! releases, which are asked from GitHub at most once a day and only while the user allows
//! update checks. Nothing is ever sent to the Mumble server, to Mumbot or to Mumpeer, and for
//! servers the user does not administer nothing reaches the UI (FR-18.4).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mumcord_engine::session::{ConnState, EngineEvent};
use mumcord_engine::store::{Companion, CompanionCache, CompanionRelease, Consent};
use mumcord_engine::web::fetch::{AddressPolicy, FetchError, Fetcher, Timeouts};
use mumcord_engine::{Engine, EngineResult, ServerId};
use tauri::{AppHandle, Manager, Runtime, Wry};
use tauri_specta::Event;

use crate::commands::companions::{
    CompanionKind, CompanionState, CompanionUpdate, CompanionUpdatesChanged,
};
use crate::commands::types::to_api_server_id;
use crate::listed::{Version, listed};

const GITHUB_API: &str = "https://api.github.com/repos/Mumcord";
const GITHUB: &str = "https://github.com/Mumcord";
/// Points the check at a local fake source for tests: the lists are read from
/// `<url>/mumbot/releases` and `<url>/mumpeer/releases`, and only this machine is contacted.
const URL_OVERRIDE_ENV: &str = "MUMCORD_COMPANION_UPDATE_URL";
const HOUR_MS: i64 = 60 * 60 * 1000;
/// A successful check is reused this long across all servers and restarts (FR-18.10).
const FRESH_MS: i64 = 24 * HOUR_MS;
/// After a failed request the next attempt waits this long (FR-18.10).
const RETRY_MS: i64 = HOUR_MS;
/// An older result is still shown this long while no fresh one arrives (FR-18.11).
const KEEP_MS: i64 = 7 * 24 * HOUR_MS;
/// How often connected servers are looked at again, so a result that turned a day old is
/// refreshed without a reconnect.
const LOOP_INTERVAL: Duration = Duration::from_secs(10 * 60);
const LIST_LIMIT: usize = 4 * 1024 * 1024;
const SECURITY_MARKER: &str = "[security]";
const MAX_TAG_LEN: usize = 40;
/// The root channel of every Mumble server.
const ROOT_CHANNEL: u32 = 0;
/// The product name a Mumbot announces (FR-18.1).
const MUMBOT_PRODUCT: &str = "Mumbot";

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn kind(companion: Companion) -> CompanionKind {
    match companion {
        Companion::Mumbot => CompanionKind::Mumbot,
        Companion::Mumpeer => CompanionKind::Mumpeer,
    }
}

fn companion_of(kind: CompanionKind) -> Companion {
    match kind {
        CompanionKind::Mumbot => Companion::Mumbot,
        CompanionKind::Mumpeer => Companion::Mumpeer,
    }
}

/// An admin is whoever holds Write on the root channel (spec 18, section 3). `channels` are
/// the channel ids with the Write right the server reported for each.
fn is_admin(channels: impl IntoIterator<Item = (u32, bool)>) -> bool {
    channels
        .into_iter()
        .any(|(id, write)| id == ROOT_CHANNEL && write)
}

/// Whether anything is evaluated for a server at all: only for its admins (FR-18.4) and only
/// while update checks are allowed; "no" and "not asked yet" both mean never (FR-18.24).
fn may_tell(admin: bool, consent: Consent) -> bool {
    admin && consent == Consent::Yes
}

/// The companions of one server and the versions they announce.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Seen {
    /// One entry per connected Mumbot: its version when it parses as one (FR-18.3).
    mumbots: Vec<Option<Version>>,
    /// `Some` when a relay is announced: its version when it parses as one.
    relay: Option<Option<Version>>,
}

impl Seen {
    /// `bots` are product name and version of every connected bot; other products are ignored
    /// (FR-18.1). `relay` is the announced relay's version field when a relay is announced.
    fn of<'a>(
        bots: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
        relay: Option<Option<&'a str>>,
    ) -> Self {
        Self {
            mumbots: bots
                .into_iter()
                .filter(|(product, _)| product.eq_ignore_ascii_case(MUMBOT_PRODUCT))
                .map(|(_, version)| version.and_then(Version::parse))
                .collect(),
            relay: relay.map(|version| version.and_then(Version::parse)),
        }
    }

    /// Whether the latest release of `companion` is needed (FR-18.6): for Mumbot whenever one
    /// is connected, because one without a version is certainly old; for the relay only when
    /// its version is known, since the hint for an unknown one compares nothing.
    fn needs_latest(&self, companion: Companion) -> bool {
        match companion {
            Companion::Mumbot => !self.mumbots.is_empty(),
            Companion::Mumpeer => matches!(self.relay, Some(Some(_))),
        }
    }
}

/// The highest stable release of a GitHub "list releases" document and the stable versions
/// marked as security updates (FR-18.8, FR-18.19). Drafts, pre-releases and versions with a
/// pre-release suffix are skipped. Only the marker is looked for; no release text is kept.
fn pick_latest(body: &[u8], now: i64) -> Option<CompanionRelease> {
    let releases: Vec<serde_json::Value> = serde_json::from_slice(body).ok()?;
    let mut stable: Vec<(Version, &str, bool)> = releases
        .iter()
        .filter_map(|release| {
            let entry = listed(release)?;
            if entry.prerelease {
                return None;
            }
            let marked = ["name", "body"].iter().any(|key| {
                release
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|text| text.to_ascii_lowercase().contains(SECURITY_MARKER))
            });
            Some((entry.version, entry.tag, marked))
        })
        .collect();
    stable.sort_by(|(a, ..), (b, ..)| b.cmp(a));
    let (latest, tag, _) = stable.first()?;
    Some(CompanionRelease {
        latest_version: latest.to_string(),
        // A tag that could not go into a link is not kept; the link then goes to the list.
        tag: if valid_tag(tag) {
            (*tag).to_string()
        } else {
            String::new()
        },
        security_versions: stable
            .iter()
            .filter(|(.., marked)| *marked)
            .map(|(version, ..)| version.to_string())
            .collect(),
        checked_at: now,
    })
}

fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_TAG_LEN
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

/// The release page of `tag`, built from the fixed repository address (FR-18.22); the general
/// releases page when the tag is not plain. No address from outside is ever used.
fn release_url(companion: Companion, tag: &str) -> String {
    let releases = format!("{GITHUB}/{}/releases", companion.as_str());
    if valid_tag(tag) {
        format!("{releases}/tag/{tag}")
    } else {
        releases
    }
}

/// Whether `then` lies less than `span` before `now`. A clock that went back does not count.
fn within(then: i64, now: i64, span: i64) -> bool {
    now >= then && now - then < span
}

/// Whether GitHub may be asked now (FR-18.10): not within 24 hours of a successful check and
/// not within 1 hour of any attempt.
fn fetch_due(cache: Option<&CompanionCache>, now: i64) -> bool {
    let Some(cache) = cache else {
        return true;
    };
    let fresh = cache
        .release
        .as_ref()
        .is_some_and(|release| within(release.checked_at, now, FRESH_MS));
    let just_tried = cache
        .last_attempt_at
        .is_some_and(|at| within(at, now, RETRY_MS));
    !fresh && !just_tried
}

/// The cached release while it may be shown: up to 7 days after its check (FR-18.11).
fn usable(cache: Option<CompanionCache>, now: i64) -> Option<CompanionRelease> {
    cache?
        .release
        .filter(|release| now < release.checked_at || now - release.checked_at < KEEP_MS)
}

/// The cache entry after an attempt at `now`: a found release replaces the old one, a failure
/// keeps it while it may still be shown.
fn after_attempt(
    cache: Option<CompanionCache>,
    found: Option<CompanionRelease>,
    now: i64,
) -> CompanionCache {
    CompanionCache {
        release: found.or_else(|| usable(cache, now)),
        last_attempt_at: Some(now),
    }
}

/// Where the release lists are asked, and which addresses may be contacted.
struct Source {
    base: String,
    /// Appended to `<base>/<companion>/releases`.
    query: &'static str,
    policy: AddressPolicy,
}

impl Source {
    fn get() -> Self {
        Self::for_override(std::env::var(URL_OVERRIDE_ENV).ok())
    }

    /// A non-empty override (E2E) names a local source; else the public GitHub API.
    fn for_override(overridden: Option<String>) -> Self {
        match overridden.filter(|url| !url.is_empty()) {
            Some(base) => Self::local(base.trim_end_matches('/')),
            None => Self {
                base: GITHUB_API.to_string(),
                query: "?per_page=30",
                policy: AddressPolicy::PublicOnly,
            },
        }
    }

    /// A fake source on this machine; nothing else is ever contacted through it.
    fn local(base: &str) -> Self {
        Self {
            base: base.to_string(),
            query: "",
            policy: AddressPolicy::Only(Arc::new(vec![
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V6(Ipv6Addr::LOCALHOST),
            ])),
        }
    }

    fn url(&self, companion: Companion) -> String {
        format!(
            "{}/{}/releases{}",
            self.base,
            companion.as_str(),
            self.query
        )
    }

    /// One request. Like the app's own check it carries the `User-Agent` and nothing else: no
    /// server, no user, no running version (FR-18.7).
    async fn fetch(&self, companion: Companion) -> Result<Vec<u8>, FetchError> {
        let fetcher = Fetcher::new(self.policy.clone(), Timeouts::default())?;
        let user_agent = format!("Mumcord/{}", crate::version::DISPLAY);
        Ok(fetcher
            .get_as(
                &self.url(companion),
                &user_agent,
                "application/vnd.github+json",
                LIST_LIMIT,
                false,
            )
            .await?
            .body)
    }
}

/// Where the cache is kept; the profile database in the app.
trait CacheStore {
    fn load(&self, companion: Companion) -> Option<CompanionCache>;
    fn save(&self, companion: Companion, cache: &CompanionCache);
}

impl CacheStore for Engine {
    fn load(&self, companion: Companion) -> Option<CompanionCache> {
        self.companion_cache(companion).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "reading the companion release cache failed");
            None
        })
    }

    fn save(&self, companion: Companion, cache: &CompanionCache) {
        if let Err(e) = self.set_companion_cache(companion, cache) {
            tracing::warn!(error = %e, "storing the companion release cache failed");
        }
    }
}

/// The latest release of `companion`: from the cache, asking the source first when that is
/// due. Every failure ends in "nothing known" or the older result; none is reported
/// (FR-18.11).
async fn latest(
    store: &impl CacheStore,
    source: &Source,
    companion: Companion,
    now: i64,
) -> Option<CompanionRelease> {
    let cache = store.load(companion);
    if !fetch_due(cache.as_ref(), now) {
        return usable(cache, now);
    }
    let found = match source.fetch(companion).await {
        Ok(body) => {
            let found = pick_latest(&body, now);
            if found.is_none() {
                tracing::warn!(
                    companion = companion.as_str(),
                    "no stable release in the companion release list"
                );
            }
            found
        }
        Err(e) => {
            tracing::warn!(companion = companion.as_str(), error = %e, "companion update check failed");
            None
        }
    };
    let cache = after_attempt(cache, found, now);
    store.save(companion, &cache);
    usable(Some(cache), now)
}

/// What an admin is told about the companions of one server. `mumbot` and `mumpeer` are the
/// latest releases as far as they are known, `dismissed` the versions dismissed on this server.
fn evaluate(
    seen: &Seen,
    mumbot: Option<&CompanionRelease>,
    mumpeer: Option<&CompanionRelease>,
    dismissed: &HashMap<Companion, String>,
) -> Vec<CompanionUpdate> {
    let mut updates = Vec::new();
    if let Some(release) = mumbot
        && !seen.mumbots.is_empty()
    {
        // The oldest running version needs attention (FR-18.1); a Mumbot without a version
        // only matters when none of the others is already shown as outdated.
        let oldest = seen.mumbots.iter().flatten().min();
        let all_known = seen.mumbots.iter().all(Option::is_some);
        let update = match oldest {
            Some(running) if is_outdated(running, release) || all_known => {
                compared(Companion::Mumbot, running, release, dismissed)
            }
            _ => CompanionUpdate {
                companion: CompanionKind::Mumbot,
                state: CompanionState::Unknown,
                running: None,
                latest: Some(release.latest_version.clone()),
                security: false,
                release_url: Some(release_url(Companion::Mumbot, &release.tag)),
                hint: true,
                notice: false,
            },
        };
        updates.push(update);
    }
    match (&seen.relay, mumpeer) {
        (Some(Some(running)), Some(release)) => {
            updates.push(compared(Companion::Mumpeer, running, release, dismissed));
        }
        (Some(None), _) => {
            let mumbot_outdated = updates
                .iter()
                .any(|update| update.state == CompanionState::Outdated);
            updates.push(CompanionUpdate {
                companion: CompanionKind::Mumpeer,
                state: CompanionState::Unknown,
                running: None,
                latest: None,
                security: false,
                release_url: None,
                // An outdated Mumbot already explains the missing relay version (FR-18.12).
                hint: !mumbot_outdated,
                notice: false,
            });
        }
        _ => {}
    }
    updates
}

fn is_outdated(running: &Version, release: &CompanionRelease) -> bool {
    Version::parse(&release.latest_version).is_some_and(|latest| *running < latest)
}

/// A companion with a known version against its latest release (FR-18.9, FR-18.20).
fn compared(
    companion: Companion,
    running: &Version,
    release: &CompanionRelease,
    dismissed: &HashMap<Companion, String>,
) -> CompanionUpdate {
    let outdated = is_outdated(running, release);
    let security = outdated
        && release
            .security_versions
            .iter()
            .filter_map(|version| Version::parse(version))
            .any(|version| version > *running);
    let was_dismissed = dismissed
        .get(&companion)
        .is_some_and(|version| *version == release.latest_version);
    CompanionUpdate {
        companion: kind(companion),
        state: if outdated {
            CompanionState::Outdated
        } else {
            CompanionState::UpToDate
        },
        running: Some(running.to_string()),
        latest: Some(release.latest_version.clone()),
        security,
        release_url: outdated.then(|| release_url(companion, &release.tag)),
        hint: false,
        notice: outdated && !was_dismissed,
    }
}

struct Inner<R: Runtime> {
    app: AppHandle<R>,
    engine: Engine,
    /// One evaluation at a time, so a request is never made twice and results arrive in order.
    gate: tokio::sync::Mutex<()>,
    /// What the UI was last told per server; servers with nothing to tell are absent.
    shown: Mutex<HashMap<ServerId, Vec<CompanionUpdate>>>,
}

/// The companion update notice, managed as Tauri state.
pub struct CompanionUpdates<R: Runtime = Wry>(Arc<Inner<R>>);

impl<R: Runtime> Clone for CompanionUpdates<R> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<R: Runtime> CompanionUpdates<R> {
    pub fn new(app: AppHandle<R>, engine: Engine) -> Self {
        Self(Arc::new(Inner {
            app,
            engine,
            gate: tokio::sync::Mutex::new(()),
            shown: Mutex::new(HashMap::new()),
        }))
    }

    fn shown(&self) -> MutexGuard<'_, HashMap<ServerId, Vec<CompanionUpdate>>> {
        // The map holds no invariant a panic could break halfway; keep going.
        self.0
            .shown
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What the UI was last told about `server_id`; empty when there is nothing to tell.
    pub fn current(&self, server_id: ServerId) -> Vec<CompanionUpdate> {
        self.shown().get(&server_id).cloned().unwrap_or_default()
    }

    /// Looks at every connected server again from time to time.
    pub fn start(&self) {
        let this = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(LOOP_INTERVAL).await;
                this.refresh_all().await;
            }
        });
    }

    async fn refresh_all(&self) {
        let servers: Vec<ServerId> = self
            .0
            .engine
            .connections()
            .iter()
            .filter_map(ConnState::server_id)
            .collect();
        for server_id in servers {
            self.refresh(server_id).await;
        }
    }

    /// The update-check consent changed (FR-18.25): without it the cache is deleted and
    /// everything shown disappears; with it the connected servers are evaluated afresh.
    pub async fn consent_changed(&self, consent: Consent) {
        if consent != Consent::Yes {
            let _gate = self.0.gate.lock().await;
            if let Err(e) = self.0.engine.clear_companion_cache() {
                tracing::warn!(error = %e, "deleting the companion release cache failed");
            }
        }
        self.refresh_all().await;
    }

    /// "Dismiss": remembers the latest version of every outdated companion of this server.
    pub async fn dismiss(&self, server_id: ServerId) -> EngineResult<()> {
        for update in self.current(server_id) {
            if let (CompanionState::Outdated, Some(latest)) = (update.state, &update.latest) {
                self.0.engine.dismiss_companion(
                    server_id,
                    companion_of(update.companion),
                    latest,
                )?;
            }
        }
        self.refresh(server_id).await;
        Ok(())
    }

    /// Evaluates `server_id` again and tells the UI when the result changed.
    async fn refresh(&self, server_id: ServerId) {
        let _gate = self.0.gate.lock().await;
        let companions = self.evaluate(server_id).await;
        self.show(server_id, companions);
    }

    fn show(&self, server_id: ServerId, companions: Vec<CompanionUpdate>) {
        {
            let mut shown = self.shown();
            let before = shown.get(&server_id).map_or(&[][..], Vec::as_slice);
            if before == companions.as_slice() {
                return;
            }
            if companions.is_empty() {
                shown.remove(&server_id);
            } else {
                shown.insert(server_id, companions.clone());
            }
        }
        let event = CompanionUpdatesChanged {
            server_id: to_api_server_id(server_id),
            companions,
        };
        if let Err(e) = event.emit(&self.0.app) {
            tracing::warn!(error = %e, "telling the UI about companion updates failed");
        }
    }

    async fn evaluate(&self, server_id: ServerId) -> Vec<CompanionUpdate> {
        let engine = &self.0.engine;
        let Some(snapshot) = engine.snapshot_of(server_id) else {
            return Vec::new();
        };
        let admin = is_admin(
            snapshot
                .channels
                .iter()
                .map(|channel| (channel.id, channel.permissions.write)),
        );
        let consent = engine.settings().map_or_else(
            |e| {
                tracing::warn!(error = %e, "reading the update-check consent failed");
                Consent::Unset
            },
            |settings| settings.update_check,
        );
        if !may_tell(admin, consent) {
            return Vec::new();
        }
        let relay = engine.relay_info(server_id);
        let seen = Seen::of(
            snapshot
                .users
                .iter()
                .filter_map(|user| user.mumcord_bot.as_ref())
                .map(|bot| (bot.product.as_str(), bot.version.as_deref())),
            relay.host.is_some().then_some(relay.version.as_deref()),
        );
        if seen.mumbots.is_empty() && seen.relay.is_none() {
            return Vec::new();
        }
        let source = Source::get();
        let now = now_ms();
        let mut releases = HashMap::new();
        for companion in Companion::ALL {
            if seen.needs_latest(companion)
                && let Some(release) = latest(engine, &source, companion, now).await
            {
                releases.insert(companion, release);
            }
        }
        let dismissed = engine.companion_dismissals(server_id).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "reading the dismissed companion notices failed");
            HashMap::new()
        });
        evaluate(
            &seen,
            releases.get(&Companion::Mumbot),
            releases.get(&Companion::Mumpeer),
            &dismissed,
        )
    }
}

/// Re-evaluates a server when something the notice depends on changed: the rights at the root
/// channel (FR-18.5), a bot or the relay announcement (FR-18.17), or the connection.
pub fn on_engine_event<R: Runtime>(app: &AppHandle<R>, server_id: ServerId, event: &EngineEvent) {
    let Some(companions) = app.try_state::<CompanionUpdates<R>>() else {
        return;
    };
    if let EngineEvent::StateChanged(state) = event
        && !matches!(state, ConnState::Connected { .. })
    {
        // The notice stays until the server is disconnected (FR-18.15).
        companions.show(server_id, Vec::new());
    }
    if needs_refresh(event, || companions.shown().contains_key(&server_id)) {
        let companions = companions.inner().clone();
        tauri::async_runtime::spawn(async move {
            companions.refresh(server_id).await;
        });
    }
}

/// Whether `event` changes what the notice of its server depends on; `shown` tells whether the
/// server has a notice, asked only when someone left.
fn needs_refresh(event: &EngineEvent, shown: impl FnOnce() -> bool) -> bool {
    match event {
        EngineEvent::ServerSynced(_) | EngineEvent::RelayChanged(_) => true,
        EngineEvent::ChannelUpserted(channel) => channel.id == ROOT_CHANNEL,
        EngineEvent::ChannelsUpserted(channels) => {
            channels.iter().any(|channel| channel.id == ROOT_CHANNEL)
        }
        EngineEvent::UserUpserted(user) => user.mumcord_bot.is_some(),
        // Only a server with something shown can lose it when someone leaves.
        EngineEvent::UserRemoved { .. } => shown(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn release(tag: &str, name: &str, body: &str) -> serde_json::Value {
        serde_json::json!({
            "tag_name": tag, "name": name, "body": body, "draft": false, "prerelease": false,
            // Addresses in the answer are never used.
            "html_url": "https://evil.example/release",
        })
    }

    fn list(releases: &[serde_json::Value]) -> Vec<u8> {
        serde_json::to_vec(releases).expect("json")
    }

    fn cached(version: &str, security: &[&str]) -> CompanionRelease {
        CompanionRelease {
            latest_version: version.to_string(),
            tag: format!("v{version}"),
            security_versions: security.iter().map(ToString::to_string).collect(),
            checked_at: 0,
        }
    }

    fn mumbot(version: Option<&str>) -> Seen {
        Seen::of([("Mumbot", version)], None)
    }

    fn none_dismissed() -> HashMap<Companion, String> {
        HashMap::new()
    }

    #[test]
    fn only_write_on_the_root_channel_makes_an_admin() {
        assert!(is_admin([(0, true), (5, false)]));
        assert!(!is_admin([(0, false), (5, true)]), "Write elsewhere");
        assert!(!is_admin([(5, true)]), "root channel not known yet");
        assert!(!is_admin([]));
    }

    #[test]
    fn nothing_is_evaluated_without_admin_rights_or_without_consent() {
        assert!(may_tell(true, Consent::Yes));
        assert!(!may_tell(false, Consent::Yes));
        assert!(!may_tell(true, Consent::No));
        assert!(!may_tell(true, Consent::Unset), "not asked yet");
    }

    #[test]
    fn only_bots_named_mumbot_count_and_versions_must_be_version_numbers() {
        let seen = Seen::of(
            [
                ("mumBOT", Some("v0.4.1")),
                ("Jukebox", Some("9.9.9")),
                ("Mumbot", Some("0.6.1<b>x")),
                ("Mumbot", Some("0.6")),
                ("Mumbot", None),
                ("Mumbot", Some("0.7.0-rc.1")),
            ],
            Some(Some("not a version")),
        );
        let parsed: Vec<Option<String>> = seen
            .mumbots
            .iter()
            .map(|v| v.as_ref().map(ToString::to_string))
            .collect();
        assert_eq!(
            parsed,
            [
                Some("0.4.1".to_string()),
                None,
                None,
                None,
                Some("0.7.0-rc.1".to_string())
            ]
        );
        assert_eq!(seen.relay, Some(None));
        assert_eq!(
            Seen::of([("Jukebox", Some("1.0.0"))], None),
            Seen::default()
        );
    }

    #[test]
    fn the_latest_release_is_asked_for_mumbot_always_and_for_a_relay_with_a_version() {
        assert!(mumbot(None).needs_latest(Companion::Mumbot));
        assert!(!mumbot(None).needs_latest(Companion::Mumpeer));
        let relay = |version| Seen::of([], Some(version));
        assert!(relay(Some("0.3.1")).needs_latest(Companion::Mumpeer));
        assert!(!relay(None).needs_latest(Companion::Mumpeer));
        assert!(!relay(Some("0.3.1")).needs_latest(Companion::Mumbot));
        assert!(!Seen::default().needs_latest(Companion::Mumbot));
    }

    #[test]
    fn highest_stable_release_wins_and_drafts_and_prereleases_are_skipped() {
        let mut flagged = release("v0.8.0", "", "");
        flagged["prerelease"] = true.into();
        let mut draft = release("v0.9.0", "", "");
        draft["draft"] = true.into();
        let body = list(&[
            release("v0.4.1", "", ""),
            release("v0.7.0-rc.1", "", ""),
            flagged,
            draft,
            release("v0.6.1", "", ""),
            release("nightly", "", ""),
            release("v0.6.0", "", ""),
        ]);
        let latest = pick_latest(&body, 7).expect("latest");
        assert_eq!(latest.latest_version, "0.6.1");
        assert_eq!(latest.tag, "v0.6.1");
        assert_eq!(latest.checked_at, 7);
        assert!(latest.security_versions.is_empty());

        assert_eq!(pick_latest(b"[]", 0), None);
        assert_eq!(pick_latest(b"not json", 0), None);
        assert_eq!(
            pick_latest(&list(&[release("v0.7.0-rc.1", "", "")]), 0),
            None
        );
    }

    #[test]
    fn security_marker_in_title_or_notes_is_found_on_stable_releases_only() {
        let body = list(&[
            release("v0.6.2", "Mumbot 0.6.2", "Fixes"),
            release("v0.6.1", "0.6.1 [SECURITY]", ""),
            release("v0.6.0", "", "notes\n[Security] fix"),
            release("v0.5.0", "security", "about security"),
            release("v0.7.0-rc.1", "[security]", ""),
        ]);
        let latest = pick_latest(&body, 0).expect("latest");
        assert_eq!(latest.latest_version, "0.6.2");
        assert_eq!(latest.security_versions, ["0.6.1", "0.6.0"]);
    }

    #[test]
    fn link_is_built_from_the_fixed_repository_and_a_plain_tag() {
        assert_eq!(
            release_url(Companion::Mumbot, "v0.6.1"),
            "https://github.com/Mumcord/mumbot/releases/tag/v0.6.1"
        );
        assert_eq!(
            release_url(Companion::Mumpeer, "v0.3.2"),
            "https://github.com/Mumcord/mumpeer/releases/tag/v0.3.2"
        );
        let general = "https://github.com/Mumcord/mumbot/releases";
        assert_eq!(release_url(Companion::Mumbot, ""), general);
        assert_eq!(release_url(Companion::Mumbot, "v1.0.0/../x"), general);
        assert_eq!(release_url(Companion::Mumbot, "v1.0.0?x=1"), general);
        assert_eq!(release_url(Companion::Mumbot, &"1".repeat(41)), general);
        // A tag that parses as a version but is not plain is not kept for the link.
        let odd = pick_latest(&list(&[release("v1.0.0+build.5", "", "")]), 0).expect("latest");
        assert_eq!(odd.latest_version, "1.0.0");
        assert_eq!(odd.tag, "");
    }

    #[test]
    fn outdated_when_lower_than_the_latest_stable_else_up_to_date() {
        let latest = cached("0.6.1", &[]);
        let state = |running| {
            evaluate(
                &mumbot(Some(running)),
                Some(&latest),
                None,
                &none_dismissed(),
            )
            .remove(0)
        };
        let old = state("0.4.1");
        assert_eq!(old.state, CompanionState::Outdated);
        assert_eq!(old.running.as_deref(), Some("0.4.1"));
        assert_eq!(old.latest.as_deref(), Some("0.6.1"));
        assert_eq!(
            old.release_url.as_deref(),
            Some("https://github.com/Mumcord/mumbot/releases/tag/v0.6.1")
        );
        assert!(old.notice && !old.security);

        for running in ["0.6.1", "v0.6.1", "0.6.2", "0.7.0-rc.1", "1.0.0"] {
            let same = state(running);
            assert_eq!(same.state, CompanionState::UpToDate, "{running}");
            assert!(!same.notice && same.release_url.is_none(), "{running}");
        }
        // A pre-release of the latest version is older than it.
        assert_eq!(state("0.6.1-rc.1").state, CompanionState::Outdated);
    }

    #[test]
    fn nothing_is_told_without_a_known_latest_version() {
        let seen = Seen::of([("Mumbot", Some("0.4.1"))], Some(Some("0.3.0")));
        assert!(evaluate(&seen, None, None, &none_dismissed()).is_empty());
        assert!(evaluate(&mumbot(None), None, None, &none_dismissed()).is_empty());
        assert!(
            evaluate(
                &Seen::default(),
                Some(&cached("0.6.1", &[])),
                None,
                &none_dismissed()
            )
            .is_empty(),
            "no companion on the server"
        );
    }

    #[test]
    fn several_mumbots_use_the_oldest_version() {
        let latest = cached("0.6.1", &[]);
        let seen = Seen::of([("Mumbot", Some("0.6.1")), ("Mumbot", Some("0.4.1"))], None);
        let update = evaluate(&seen, Some(&latest), None, &none_dismissed()).remove(0);
        assert_eq!(update.state, CompanionState::Outdated);
        assert_eq!(update.running.as_deref(), Some("0.4.1"));

        // One without a version next to a current one: unknown, since it is certainly old.
        let seen = Seen::of([("Mumbot", Some("0.6.1")), ("Mumbot", None)], None);
        let update = evaluate(&seen, Some(&latest), None, &none_dismissed()).remove(0);
        assert_eq!(update.state, CompanionState::Unknown);
    }

    #[test]
    fn unknown_mumbot_gets_a_hint_with_the_link_but_no_notice() {
        let latest = cached("0.6.1", &["0.6.1"]);
        let update = evaluate(&mumbot(None), Some(&latest), None, &none_dismissed()).remove(0);
        assert_eq!(update.state, CompanionState::Unknown);
        assert_eq!(update.running, None);
        assert!(update.hint && !update.notice && !update.security);
        assert_eq!(
            update.release_url.as_deref(),
            Some("https://github.com/Mumcord/mumbot/releases/tag/v0.6.1")
        );
    }

    #[test]
    fn relay_without_a_version_is_explained_unless_mumbot_is_already_outdated() {
        let relay_only = Seen::of([], Some(None));
        let update = evaluate(&relay_only, None, None, &none_dismissed()).remove(0);
        assert_eq!(update.companion, CompanionKind::Mumpeer);
        assert_eq!(update.state, CompanionState::Unknown);
        assert!(update.hint && !update.notice);
        assert_eq!((update.latest, update.release_url), (None, None));

        let latest = cached("0.6.1", &[]);
        let with_old_bot = Seen::of([("Mumbot", Some("0.4.1"))], Some(None));
        let updates = evaluate(&with_old_bot, Some(&latest), None, &none_dismissed());
        assert_eq!(updates[0].state, CompanionState::Outdated);
        assert_eq!(updates[1].state, CompanionState::Unknown);
        assert!(!updates[1].hint);

        let with_current_bot = Seen::of([("Mumbot", Some("0.6.1"))], Some(None));
        let updates = evaluate(&with_current_bot, Some(&latest), None, &none_dismissed());
        assert!(updates[1].hint);
    }

    #[test]
    fn relay_with_a_version_is_compared_like_mumbot() {
        let seen = Seen::of([], Some(Some("0.3.1")));
        let latest = cached("0.3.2", &[]);
        let update = evaluate(&seen, None, Some(&latest), &none_dismissed()).remove(0);
        assert_eq!(update.companion, CompanionKind::Mumpeer);
        assert_eq!(update.state, CompanionState::Outdated);
        assert!(update.notice);
        assert_eq!(
            update.release_url.as_deref(),
            Some("https://github.com/Mumcord/mumpeer/releases/tag/v0.3.2")
        );
    }

    #[test]
    fn dismissal_counts_per_companion_and_only_for_the_dismissed_version() {
        let seen = Seen::of([("Mumbot", Some("0.4.1"))], Some(Some("0.3.0")));
        let dismissed = HashMap::from([(Companion::Mumbot, "0.6.1".to_string())]);
        let (bot, peer) = (cached("0.6.1", &[]), cached("0.3.2", &[]));
        let updates = evaluate(&seen, Some(&bot), Some(&peer), &dismissed);
        assert_eq!(updates[0].state, CompanionState::Outdated, "hint stays");
        assert!(!updates[0].notice);
        assert!(updates[1].notice, "the other companion was not dismissed");

        let newer = cached("0.6.2", &[]);
        let updates = evaluate(&seen, Some(&newer), Some(&peer), &dismissed);
        assert!(updates[0].notice, "a newer release is announced again");
    }

    #[test]
    fn security_wording_when_any_newer_stable_release_is_marked() {
        let state = |running, latest: &CompanionRelease, dismissed: &HashMap<_, _>| {
            evaluate(&mumbot(Some(running)), Some(latest), None, dismissed).remove(0)
        };
        // The marked release lies between the running and the latest version.
        let latest = cached("0.6.2", &["0.6.1", "0.4.0"]);
        assert!(state("0.4.1", &latest, &none_dismissed()).security);
        // Only a marked release that is not newer than the running one: plain wording.
        assert!(!state("0.6.1", &latest, &none_dismissed()).security);
        assert!(!state("0.6.2", &latest, &none_dismissed()).security);

        // Shown although an earlier, other version was dismissed; gone when this one was.
        let earlier = HashMap::from([(Companion::Mumbot, "0.6.0".to_string())]);
        assert!(state("0.4.1", &latest, &earlier).notice);
        let this = HashMap::from([(Companion::Mumbot, "0.6.2".to_string())]);
        let dismissed = state("0.4.1", &latest, &this);
        assert!(!dismissed.notice && dismissed.security);
    }

    #[test]
    fn cache_is_fresh_for_a_day_retried_after_an_hour_and_shown_for_a_week() {
        assert!(fetch_due(None, 0));
        let ok = after_attempt(None, Some(cached("0.6.1", &[])), 0);
        assert!(!fetch_due(Some(&ok), FRESH_MS - 1));
        assert!(fetch_due(Some(&ok), FRESH_MS));

        // A failure a day later keeps the old result and waits an hour.
        let failed = after_attempt(Some(ok.clone()), None, FRESH_MS);
        assert_eq!(failed.release, ok.release);
        assert!(!fetch_due(Some(&failed), FRESH_MS + RETRY_MS - 1));
        assert!(fetch_due(Some(&failed), FRESH_MS + RETRY_MS));
        assert!(usable(Some(failed.clone()), KEEP_MS - 1).is_some());
        assert!(usable(Some(failed.clone()), KEEP_MS).is_none());
        // A failure after a week discards it.
        assert_eq!(after_attempt(Some(failed), None, KEEP_MS).release, None);

        // A first attempt that fails is remembered too.
        let never = after_attempt(None, None, 10);
        assert_eq!(never.release, None);
        assert!(!fetch_due(Some(&never), 10 + RETRY_MS - 1));
        assert!(fetch_due(Some(&never), 10 + RETRY_MS));
        // A clock that went back asks again.
        assert!(fetch_due(Some(&never), 5));
    }

    /// An in-memory cache instead of the profile database.
    #[derive(Default)]
    struct Memory(Mutex<HashMap<Companion, CompanionCache>>);

    impl CacheStore for Memory {
        fn load(&self, companion: Companion) -> Option<CompanionCache> {
            self.0.lock().expect("lock").get(&companion).cloned()
        }

        fn save(&self, companion: Companion, cache: &CompanionCache) {
            self.0
                .lock()
                .expect("lock")
                .insert(companion, cache.clone());
        }
    }

    /// A fake release source on this machine. `answer` gets the request path and returns the
    /// body, or `None` for an error status. Returns the base URL, the request counter and the
    /// request texts seen.
    async fn fake_source(
        answer: impl Fn(&str) -> Option<Vec<u8>> + Send + 'static,
    ) -> (Source, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let count = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (counter, requests) = (count.clone(), seen.clone());
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.expect("accept");
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.expect("read");
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default().to_string();
                counter.fetch_add(1, Ordering::SeqCst);
                requests.lock().expect("lock").push(request);
                let response = match answer(&path) {
                    Some(body) => {
                        let mut head = format!(
                            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        head.extend(body);
                        head
                    }
                    None => b"HTTP/1.1 503 Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                        .to_vec(),
                };
                socket.write_all(&response).await.expect("write");
            }
        });
        (Source::local(&base), count, seen)
    }

    #[tokio::test]
    async fn one_request_per_companion_a_day_however_often_it_is_needed() {
        let (source, count, seen) = fake_source(|path| {
            let version = if path == "/mumbot/releases" {
                "v0.6.1"
            } else {
                "v0.3.2"
            };
            Some(list(&[release(version, "", "")]))
        })
        .await;
        let store = Memory::default();
        for minute in 0..6 {
            let now = minute * 60_000;
            let bot = latest(&store, &source, Companion::Mumbot, now).await;
            assert_eq!(bot.expect("mumbot").latest_version, "0.6.1");
            let peer = latest(&store, &source, Companion::Mumpeer, now).await;
            assert_eq!(peer.expect("mumpeer").latest_version, "0.3.2");
        }
        assert_eq!(count.load(Ordering::SeqCst), 2);
        latest(&store, &source, Companion::Mumbot, FRESH_MS).await;
        assert_eq!(count.load(Ordering::SeqCst), 3, "asked again a day later");

        let requests = seen.lock().expect("lock").join("\n").to_ascii_lowercase();
        assert!(requests.contains("get /mumbot/releases "));
        assert!(requests.contains("get /mumpeer/releases "));
        assert!(requests.contains("user-agent: mumcord/"));
        assert!(!requests.contains("cookie") && !requests.contains("authorization"));
    }

    #[tokio::test]
    async fn a_failed_request_is_silent_and_retried_after_an_hour() {
        let up = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reachable = up.clone();
        let (source, count, _) = fake_source(move |_| {
            reachable
                .load(Ordering::SeqCst)
                .then(|| list(&[release("v0.6.1", "", "")]))
        })
        .await;
        let store = Memory::default();
        assert_eq!(latest(&store, &source, Companion::Mumbot, 0).await, None);
        assert_eq!(
            latest(&store, &source, Companion::Mumbot, RETRY_MS - 1).await,
            None
        );
        assert_eq!(count.load(Ordering::SeqCst), 1, "no retry within the hour");

        up.store(true, Ordering::SeqCst);
        let found = latest(&store, &source, Companion::Mumbot, RETRY_MS).await;
        assert_eq!(found.expect("found").latest_version, "0.6.1");
        assert_eq!(count.load(Ordering::SeqCst), 2);

        // A day later the source is down again: the old result is still shown.
        up.store(false, Ordering::SeqCst);
        let stale = latest(&store, &source, Companion::Mumbot, RETRY_MS + FRESH_MS).await;
        assert_eq!(stale.expect("stale").latest_version, "0.6.1");
        assert_eq!(count.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn an_unreachable_source_is_no_error() {
        let source = Source::local("http://127.0.0.1:9");
        let store = Memory::default();
        assert_eq!(latest(&store, &source, Companion::Mumpeer, 0).await, None);
        assert!(
            store.load(Companion::Mumpeer).is_some(),
            "attempt remembered"
        );
    }

    #[tokio::test]
    async fn the_real_source_never_reaches_this_machine() {
        let (local, count, _) = fake_source(|_| Some(b"[]".to_vec())).await;
        let public = Source {
            policy: AddressPolicy::PublicOnly,
            ..local
        };
        assert!(matches!(
            public.fetch(Companion::Mumbot).await,
            Err(FetchError::Blocked)
        ));
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn only_a_non_empty_override_names_a_local_source() {
        let public = Source::for_override(None);
        assert_eq!(public.base, GITHUB_API);
        assert_eq!(public.query, "?per_page=30");
        assert!(matches!(public.policy, AddressPolicy::PublicOnly));
        assert!(matches!(
            Source::for_override(Some(String::new())).policy,
            AddressPolicy::PublicOnly
        ));
        let local = Source::for_override(Some("http://127.0.0.1:9/".into()));
        assert_eq!(local.base, "http://127.0.0.1:9");
        assert_eq!(local.query, "");
        assert!(matches!(local.policy, AddressPolicy::Only(_)));
    }

    #[test]
    fn relay_root_channel_and_leaving_users_ask_for_a_new_evaluation() {
        let never = || panic!("asked about the notice without someone leaving");
        assert!(needs_refresh(
            &EngineEvent::RelayChanged(mumcord_engine::peer::RelayInfo::default()),
            never
        ));
        assert!(!needs_refresh(
            &EngineEvent::ChannelsUpserted(Vec::new()),
            never
        ));
        assert!(!needs_refresh(
            &EngineEvent::VoiceServerChanged(None),
            never
        ));
        let removed = EngineEvent::UserRemoved {
            session: 3,
            actor: None,
            reason: None,
            ban: false,
        };
        assert!(needs_refresh(&removed, || true));
        assert!(!needs_refresh(&removed, || false));
    }

    #[test]
    fn requests_go_to_the_two_release_lists() {
        let github = Source {
            base: GITHUB_API.to_string(),
            query: "?per_page=30",
            policy: AddressPolicy::PublicOnly,
        };
        assert_eq!(
            github.url(Companion::Mumbot),
            "https://api.github.com/repos/Mumcord/mumbot/releases?per_page=30"
        );
        assert_eq!(
            github.url(Companion::Mumpeer),
            "https://api.github.com/repos/Mumcord/mumpeer/releases?per_page=30"
        );
        let fake = Source::local("http://127.0.0.1:1234");
        assert_eq!(
            fake.url(Companion::Mumbot),
            "http://127.0.0.1:1234/mumbot/releases"
        );
    }

    struct Fixture {
        companions: CompanionUpdates<tauri::test::MockRuntime>,
        shown: std::sync::mpsc::Receiver<CompanionUpdatesChanged>,
        t: crate::test_support::TestApp,
    }

    impl Fixture {
        fn new() -> Self {
            let t = crate::test_support::TestApp::new();
            let handle = t.app.handle().clone();
            tauri_specta::Builder::<tauri::test::MockRuntime>::new()
                .events(tauri_specta::collect_events![CompanionUpdatesChanged])
                .mount_events(&handle)
                .expect("mount events");
            let (tx, shown) = std::sync::mpsc::channel();
            // The listener lives as long as the app; its id is not needed.
            let _ = CompanionUpdatesChanged::listen_any(&handle, move |event| {
                let _ = tx.send(event.payload);
            });
            let companions = CompanionUpdates::new(handle, t.engine().inner().clone());
            Self {
                companions,
                shown,
                t,
            }
        }

        /// A saved server, so its dismissals can be stored.
        fn server(&self) -> ServerId {
            let saved = self
                .t
                .block_on(crate::commands::servers::server_add(
                    self.t.engine(),
                    crate::commands::servers::ServerInput {
                        label: "Club".into(),
                        address: "voice.example.org".into(),
                        port: 64738,
                        username: "Anna".into(),
                        password: crate::commands::servers::PasswordUpdate::Keep,
                    },
                ))
                .expect("add server");
            crate::commands::types::to_engine_server_id(saved.id)
        }
    }

    fn outdated_mumbot() -> CompanionUpdate {
        CompanionUpdate {
            companion: CompanionKind::Mumbot,
            state: CompanionState::Outdated,
            running: Some("1.0.0".into()),
            latest: Some("1.2.0".into()),
            security: true,
            release_url: None,
            hint: false,
            notice: true,
        }
    }

    #[test]
    fn the_ui_hears_only_about_changes() {
        let f = Fixture::new();
        f.companions.show(7, vec![outdated_mumbot()]);
        f.companions.show(7, vec![outdated_mumbot()]);
        assert_eq!(f.companions.current(7), vec![outdated_mumbot()]);
        assert_eq!(f.companions.current(8), Vec::new());
        f.companions.show(7, Vec::new());
        f.companions.show(7, Vec::new());
        let events: Vec<_> = f.shown.try_iter().collect();
        assert_eq!(
            events,
            vec![
                CompanionUpdatesChanged {
                    server_id: 7,
                    companions: vec![outdated_mumbot()],
                },
                CompanionUpdatesChanged {
                    server_id: 7,
                    companions: Vec::new(),
                },
            ]
        );
        assert_eq!(f.companions.current(7), Vec::new());
    }

    #[test]
    fn dismiss_remembers_the_latest_version_of_outdated_companions() {
        let f = Fixture::new();
        let server = f.server();
        let unknown_relay = CompanionUpdate {
            companion: CompanionKind::Mumpeer,
            state: CompanionState::Unknown,
            latest: None,
            ..outdated_mumbot()
        };
        f.companions
            .show(server, vec![outdated_mumbot(), unknown_relay]);
        f.t.block_on(f.companions.dismiss(server)).expect("dismiss");
        let dismissed =
            f.t.engine()
                .companion_dismissals(server)
                .expect("dismissals");
        assert_eq!(
            dismissed,
            HashMap::from([(Companion::Mumbot, "1.2.0".to_string())])
        );
        // The server is not connected, so evaluating it again leaves nothing to show.
        assert_eq!(f.companions.current(server), Vec::new());
    }

    #[test]
    fn withdrawn_consent_deletes_the_release_cache() {
        let f = Fixture::new();
        let engine = f.t.engine();
        let cache = CompanionCache {
            release: None,
            last_attempt_at: Some(1),
        };
        engine
            .set_companion_cache(Companion::Mumbot, &cache)
            .expect("cache");
        f.t.block_on(f.companions.consent_changed(Consent::Yes));
        assert!(
            engine
                .companion_cache(Companion::Mumbot)
                .expect("read")
                .is_some()
        );
        f.t.block_on(f.companions.consent_changed(Consent::No));
        assert_eq!(
            engine.companion_cache(Companion::Mumbot).expect("read"),
            None
        );
    }

    #[test]
    fn engine_events_hide_the_notice_of_a_server_that_went_away() {
        let f = Fixture::new();
        let handle = f.t.app.handle().clone();
        let removed = EngineEvent::UserRemoved {
            session: 3,
            actor: None,
            reason: None,
            ban: false,
        };
        // Without the notice managed (start-up, FreeBSD) events are ignored.
        on_engine_event(&handle, 7, &removed);
        f.t.app.manage(f.companions.clone());

        f.companions.show(7, vec![outdated_mumbot()]);
        f.companions.show(8, vec![outdated_mumbot()]);
        on_engine_event(
            &handle,
            7,
            &EngineEvent::StateChanged(ConnState::Disconnected { error: None }),
        );
        assert_eq!(f.companions.current(7), Vec::new());

        // Someone left server 8: it is evaluated again in the background, and as it is not
        // connected, its notice disappears.
        f.shown.try_iter().for_each(drop);
        on_engine_event(&handle, 8, &removed);
        let cleared = loop {
            let event = f
                .shown
                .recv_timeout(Duration::from_secs(30))
                .expect("re-evaluated");
            if event.server_id == 8 {
                break event;
            }
        };
        assert_eq!(cleared.companions, Vec::new());
        assert_eq!(f.companions.current(8), Vec::new());
    }
}
