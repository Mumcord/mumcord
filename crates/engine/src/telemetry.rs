//! "Help improve Mumcord" (issue #908): the install and update report and the usage
//! measurements of an ended connection. Both are opt-in; nothing is sent unless the matching
//! switch is on. The reports are built here as pure functions over plain inputs, the same code
//! for sending and for the preview, and sent fire and forget: one attempt with a short timeout,
//! no retries, no queue, the answer is not read.
//!
//! Reports carry no names, server addresses, certificate hashes, chat or anything about plugins;
//! hardware only as families and cleaned model names, memory rounded to common sizes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use mumcord_store::{ServerId, Settings, TelemetryInstallEvent, TelemetryInstallKind};
use serde::Serialize;
use specta::Type;

use crate::audio_rating::{AudioIssue, AudioRating};
use crate::session::{ConnectionStatsView, ErrorKind, VoiceTransportKind, lock};
use crate::sysinfo::Hardware;

/// Version of the report format.
const FORMAT: u32 = 1;
/// Most distinct error codes one connection report carries.
pub const MAX_ERROR_CODES: usize = 8;
/// Most screen share and camera entries one connection report carries.
pub const MAX_SHARES: usize = 8;
const SEND_TIMEOUT: Duration = Duration::from_secs(5);
/// Memory sizes the report rounds to, in GB.
const RAM_STEPS_GB: [u32; 12] = [2, 4, 8, 12, 16, 24, 32, 48, 64, 96, 128, 256];
const MODEL_MAX: usize = 64;
const DISTRO_MAX: usize = 48;
const OS_VERSION_MAX: usize = 32;
const CODE_MAX: usize = 40;
/// Characters the receiving API allows in model, family and distribution names besides letters
/// and digits.
const NAME_CHARS: &[char] = &[' ', '.', '_', '(', ')', '+', '/', '-'];
const OS_VERSION_CHARS: &[char] = &[' ', '.', '_', '(', ')', '-'];

/// `POST /install`: once per install or update.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct InstallReport {
    pub v: u32,
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub kind: InstallReportKind,
    /// Only for an update.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum InstallReportKind {
    Install,
    Update,
}

/// `POST /metrics`: one per ended connection. Values the app does not have are left out.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct MetricsReport {
    pub v: u32,
    pub system: SystemReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<VoiceReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection: Option<ConnectionReport>,
    /// The user's own screen shares and camera sends during the connection, at most
    /// [`MAX_SHARES`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shares: Vec<ShareReport>,
}

/// One own screen share or camera send that ended during the connection. Values the app does
/// not have are left out; nothing names a window, a screen or a peer.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct ShareReport {
    pub kind: ShareReportKind,
    /// Short codec name such as `av1`, `vp9` or `h264`.
    pub codec: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    pub encoder: ShareReportEncoder,
    /// Share of frames dropped before sending, one decimal place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dropped_frames_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ShareReportKind {
    Screen,
    Camera,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ShareReportEncoder {
    Hardware,
    Software,
}

#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct SystemReport {
    pub app_version: String,
    pub os: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    /// The Linux distribution or the Windows edition.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_distro: Option<String>,
    pub arch: String,
    /// Processor family, e.g. "AMD Ryzen 7".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<String>,
    /// Processor model, e.g. "AMD Ryzen 7 5800X3D".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ram_gb: Option<u32>,
    /// Graphics family, e.g. "NVIDIA GeForce RTX 40".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<String>,
    /// Graphics model, e.g. "NVIDIA GeForce RTX 4070 Ti".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_model: Option<String>,
}

/// The voice figures at the end of the connection. Network jitter is not measured by the app
/// and therefore never sent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Type)]
pub struct VoiceReport {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_latency_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packet_loss_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jitter_buffer_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_bitrate_kbps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_limit_kbps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_health: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_issue: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dropouts: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub late_frames: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub concealed_frames: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub processing_avg_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub processing_max_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub realtime_audio: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Type)]
pub struct ConnectionReport {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reconnects: Option<u32>,
    /// Short codes such as `connection_timeout`, never message text.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub error_codes: Vec<String>,
    /// Version of the server's Mumpeer relay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mumpeer_version: Option<String>,
    /// Version of the server's Mumbot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mumbot_version: Option<String>,
}

/// What "Show what is sent" shows: the reports as they would be sent now.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryPreview {
    /// `None` on a system the reports do not cover (only Windows, macOS and Linux on x86_64
    /// and aarch64 are).
    pub install: Option<InstallReport>,
    pub install_source: TelemetryPreviewSource,
    pub metrics: Option<MetricsReport>,
    pub metrics_source: TelemetryPreviewSource,
}

/// Where a previewed report comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TelemetryPreviewSource {
    /// The install or update that is sent next.
    Pending,
    /// No such report is due: an example with this machine's values.
    Example,
    /// The report of the last ended connection.
    Last,
    /// The values of the current connection so far.
    Current,
}

/// What one connection (a server, across its reconnects) gathers for its report.
#[derive(Debug, Clone, Default)]
pub(crate) struct ConnectionTrack {
    connected_at: Option<Instant>,
    reconnects: u32,
    error_codes: Vec<String>,
    stats: Option<ConnectionStatsView>,
    mumpeer_version: Option<String>,
    mumbot_version: Option<String>,
    /// Filled by the own screen shares and camera sends as they end; shared with them through
    /// [`TelemetryState::share_sink`].
    shares: ShareSink,
}

/// Where the own screen shares and camera sends of one connection leave their entry when they
/// end. A leaf lock: nothing else is locked while it is held.
pub(crate) type ShareSink = Arc<Mutex<Vec<ShareReport>>>;

/// What an own screen share or camera send knows about itself when it ends.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ShareFacts {
    pub kind: Option<ShareReportKind>,
    /// `None` when no encoder ever opened: nothing was sent and there is no entry.
    pub codec: Option<hwcodec::Codec>,
    pub hardware: bool,
    /// 0 when unknown, for all three.
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Frames sent and frames dropped before sending.
    pub frames: u64,
    pub dropped: u64,
    pub duration: Option<Duration>,
}

/// The report entry of an ended share or camera send; `None` when it never sent anything.
pub(crate) fn share_report(facts: &ShareFacts) -> Option<ShareReport> {
    let codec = match facts.codec? {
        hwcodec::Codec::Av1 => "av1",
        hwcodec::Codec::Vp9 => "vp9",
        _ => return None,
    };
    let known = |v: u32| (v > 0).then_some(v);
    let total = facts.frames.saturating_add(facts.dropped);
    #[allow(clippy::cast_precision_loss)]
    let dropped_frames_pct = (total > 0)
        .then(|| round1((facts.dropped as f64 * 100.0 / total as f64).clamp(0.0, 100.0)));
    Some(ShareReport {
        kind: facts.kind?,
        codec: codec.to_owned(),
        width: known(facts.width),
        height: known(facts.height),
        fps: known(facts.fps),
        encoder: if facts.hardware {
            ShareReportEncoder::Hardware
        } else {
            ShareReportEncoder::Software
        },
        dropped_frames_pct,
        duration_s: facts
            .duration
            .map(|d| u32::try_from(d.as_secs()).unwrap_or(u32::MAX)),
    })
}

/// Adds the entries of `facts` that sent anything, up to [`MAX_SHARES`] in all.
pub(crate) fn add_shares<'a>(
    shares: &mut Vec<ShareReport>,
    facts: impl IntoIterator<Item = &'a ShareFacts>,
) {
    for report in facts.into_iter().filter_map(share_report) {
        if shares.len() >= MAX_SHARES {
            return;
        }
        shares.push(report);
    }
}

/// Adds the entry of an ended share to its connection's report.
pub(crate) fn push_share(sink: &ShareSink, facts: &ShareFacts) {
    add_shares(&mut lock(sink), [facts]);
}

impl ConnectionTrack {
    /// A session logged in; every one after the first is a reconnect.
    pub(crate) fn connected(&mut self, now: Instant) {
        if self.connected_at.is_some() {
            self.reconnects = self.reconnects.saturating_add(1);
        } else {
            self.connected_at = Some(now);
        }
    }

    pub(crate) fn was_connected(&self) -> bool {
        self.connected_at.is_some()
    }

    /// Notes why the connection ended or was lost; at most [`MAX_ERROR_CODES`] distinct codes.
    pub(crate) fn error(&mut self, code: &str) {
        if valid_code(code)
            && self.error_codes.len() < MAX_ERROR_CODES
            && !self.error_codes.iter().any(|c| c == code)
        {
            self.error_codes.push(code.to_owned());
        }
    }

    /// Keeps the latest figures of the live connection; what is missing now keeps the earlier
    /// value (after a lost connection nothing is live any more).
    pub(crate) fn sample(
        &mut self,
        stats: Option<ConnectionStatsView>,
        mumpeer_version: Option<String>,
        mumbot_version: Option<String>,
    ) {
        if stats.is_some() {
            self.stats = stats;
        }
        if mumpeer_version.is_some() {
            self.mumpeer_version = mumpeer_version;
        }
        if mumbot_version.is_some() {
            self.mumbot_version = mumbot_version;
        }
    }
}

/// Engine state of the data donation.
#[derive(Default)]
pub(crate) struct TelemetryState {
    /// The numeric version of the app, set at start; nothing is sent before.
    pub app_version: OnceLock<String>,
    hardware: OnceLock<Hardware>,
    /// A local server for tests instead of [`crate::crash::telemetry_base_url`].
    #[cfg(test)]
    pub base_url: OnceLock<String>,
    /// The report of the last ended connection, for the preview.
    pub last_metrics: Mutex<Option<MetricsReport>>,
    /// The share sinks of the open connections, reachable from the screen share and camera
    /// code without the core lock. A leaf lock.
    share_sinks: Mutex<HashMap<ServerId, ShareSink>>,
}

impl TelemetryState {
    /// A connection slot opened with `track`: its shares can leave their entries from now on.
    pub(crate) fn connection_opened(&self, server_id: ServerId, track: &ConnectionTrack) {
        lock(&self.share_sinks).insert(server_id, track.shares.clone());
    }

    /// The connection slot is gone; shares that end later belong to no report.
    pub(crate) fn connection_closed(&self, server_id: ServerId) {
        lock(&self.share_sinks).remove(&server_id);
    }

    /// Where an own share or camera send on `server_id` leaves its entry when it ends.
    pub(crate) fn share_sink(&self, server_id: ServerId) -> Option<ShareSink> {
        lock(&self.share_sinks).get(&server_id).cloned()
    }

    /// Where the reports go.
    pub fn base_url(&self) -> String {
        #[cfg(test)]
        if let Some(url) = self.base_url.get() {
            return url.clone();
        }
        crate::crash::telemetry_base_url()
    }

    /// This machine's hardware, read once. Blocking: may run `lspci`.
    pub fn hardware_blocking(&self) -> &Hardware {
        self.hardware.get_or_init(crate::sysinfo::hardware)
    }

    /// This machine's hardware, read once on a blocking thread.
    pub async fn hardware(&self) -> Hardware {
        if let Some(hardware) = self.hardware.get() {
            return hardware.clone();
        }
        match tokio::task::spawn_blocking(crate::sysinfo::hardware).await {
            Ok(hardware) => self.hardware.get_or_init(|| hardware).clone(),
            Err(e) => {
                tracing::warn!(error = %e, "reading the hardware for the usage report failed");
                Hardware::default()
            }
        }
    }
}

/// The OS name as Rust spells it ("windows", "macos", "linux", "freebsd", …). Sent as is, also
/// when the API does not list it yet: it then answers 400, which a fire-and-forget post ignores.
pub fn os_name() -> &'static str {
    std::env::consts::OS
}

/// The architecture name the API knows, `None` for any other.
pub fn arch_name() -> Option<&'static str> {
    match std::env::consts::ARCH {
        arch @ ("x86_64" | "aarch64") => Some(arch),
        _ => None,
    }
}

/// `1.2.3` or `1.2.3-rc.1`, as the API accepts it; `dev~…` builds are not.
pub fn valid_version(version: &str) -> bool {
    let (core, suffix) = match version.split_once('-') {
        Some((core, suffix)) => (core, Some(suffix)),
        None => (version, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
        && suffix.is_none_or(|s| {
            (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
        })
}

fn valid_code(code: &str) -> bool {
    let mut bytes = code.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && code.len() <= CODE_MAX
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
}

/// The short code of an error kind, e.g. `server_unreachable`.
pub(crate) fn error_code(kind: ErrorKind) -> String {
    let mut code = String::new();
    for (i, c) in format!("{kind:?}").chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                code.push('_');
            }
            code.push(c.to_ascii_lowercase());
        } else {
            code.push(c);
        }
    }
    code
}

/// The audio rating and its likely cause as API codes. The one place that maps them: a rating
/// still being measured or unknown is left out.
pub fn audio_codes(
    rating: AudioRating,
    issue: Option<AudioIssue>,
) -> (Option<&'static str>, Option<&'static str>) {
    let health = match rating {
        AudioRating::Measuring => return (None, None),
        AudioRating::Good => "good",
        AudioRating::Fair => "medium",
        AudioRating::Poor => "poor",
    };
    // `Cpu` means the audio threads ran late, which is mostly scheduling rather than load.
    let issue = issue.map(|issue| match issue {
        AudioIssue::Network => "network",
        AudioIssue::Cpu => "audio_timing",
        AudioIssue::Device => "device",
    });
    (Some(health), issue)
}

/// Keeps letters, digits and `allowed`, turns everything else into spaces, collapses spaces
/// and cuts to `max` characters; `None` when nothing is left.
fn clean(text: &str, max: usize, allowed: &[char]) -> Option<String> {
    let mapped: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || allowed.contains(&c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let collapsed = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    let start = collapsed.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
    // Only ASCII is left, so byte positions are character positions.
    let cut = start.get(..max).unwrap_or(start).trim_end();
    (!cut.is_empty()).then(|| cut.to_owned())
}

/// A processor or graphics model without trademark signs, clock speed and filler words, e.g.
/// "AMD Ryzen 7 5800X3D 8-Core Processor" → "AMD Ryzen 7 5800X3D" and
/// "Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz" → "Intel Core i7-8700K".
pub fn clean_model(raw: &str) -> Option<String> {
    let mut text = raw.split('@').next().unwrap_or_default().to_owned();
    for noise in ["(R)", "(r)", "(TM)", "(tm)", "®", "™"] {
        text = text.replace(noise, " ");
    }
    let words: Vec<&str> = text
        .split_whitespace()
        .filter(|w| {
            let lower = w.to_ascii_lowercase();
            lower != "cpu"
                && lower != "processor"
                && !(lower.ends_with("-core")
                    && lower[..lower.len() - 5].bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    clean(&words.join(" "), MODEL_MAX, NAME_CHARS)
}

/// Lower-case words of a cleaned model name.
fn words(model: &str) -> Vec<String> {
    model
        .split(|c: char| c.is_whitespace() || c == '/')
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

fn digits(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit())
}

/// "Apple M3" from words such as `apple m3 pro`.
fn apple_chip(words: &[String]) -> Option<String> {
    let i = words.iter().position(|w| w == "apple")?;
    let chip = words.get(i + 1)?;
    let generation = chip.strip_prefix('m').filter(|n| digits(n))?;
    Some(format!("Apple M{generation}"))
}

/// The processor family of a model name, e.g. "Intel Core i7", "AMD Ryzen 7", "Apple M3".
pub fn cpu_family(model: &str) -> Option<String> {
    let words = words(&clean_model(model)?);
    let has = |name: &str| words.iter().any(|w| w == name);
    let after = |name: &str| {
        let i = words.iter().position(|w| w == name)?;
        words.get(i + 1).map(String::as_str)
    };
    if let Some(core) = after("core") {
        if core == "ultra" {
            return match after("ultra") {
                Some(n @ ("5" | "7" | "9")) => Some(format!("Intel Core Ultra {n}")),
                _ => Some("Intel Core Ultra".to_owned()),
            };
        }
        let tier = core.split('-').next().unwrap_or_default();
        if matches!(tier, "i3" | "i5" | "i7" | "i9" | "3" | "5" | "7" | "9") {
            return Some(format!("Intel Core {tier}"));
        }
    }
    for (word, family) in [
        ("xeon", "Intel Xeon"),
        ("pentium", "Intel Pentium"),
        ("celeron", "Intel Celeron"),
        ("threadripper", "AMD Ryzen Threadripper"),
        ("athlon", "AMD Athlon"),
        ("epyc", "AMD EPYC"),
    ] {
        if has(word) {
            return Some(family.to_owned());
        }
    }
    match after("ryzen") {
        Some("ai") => match after("ai") {
            Some(n @ ("5" | "7" | "9")) => return Some(format!("AMD Ryzen AI {n}")),
            _ => return Some("AMD Ryzen AI".to_owned()),
        },
        Some(n @ ("3" | "5" | "7" | "9")) => return Some(format!("AMD Ryzen {n}")),
        _ => {}
    }
    apple_chip(&words)
}

/// The graphics family of a model name, e.g. "NVIDIA GeForce RTX 40", "AMD Radeon RX 7000",
/// "AMD Radeon Graphics" (integrated), "Intel Arc".
pub fn gpu_family(model: &str) -> Option<String> {
    let words = words(&clean_model(model)?);
    let has = |name: &str| words.iter().any(|w| w == name);
    let after = |name: &str| {
        let i = words.iter().position(|w| w == name)?;
        words.get(i + 1).map(String::as_str)
    };
    if has("geforce") || has("nvidia") || has("quadro") {
        if has("quadro") {
            return Some("NVIDIA Quadro".to_owned());
        }
        if let Some(number) = after("rtx") {
            if number.len() == 4 && digits(number) && has("geforce") {
                return Some(format!("NVIDIA GeForce RTX {}", &number[..2]));
            }
            if number.starts_with('a') && digits(&number[1..]) {
                return Some("NVIDIA RTX A".to_owned());
            }
            if has("ada") {
                return Some("NVIDIA RTX Ada".to_owned());
            }
        }
        if let Some(number) = after("gtx").filter(|n| n.len() == 4 && digits(n)) {
            return Some(format!("NVIDIA GeForce GTX {}", &number[..2]));
        }
        return None;
    }
    if has("radeon") {
        return match after("rx") {
            Some(n) if digits(n) && (3..=4).contains(&n.len()) => Some(format!(
                "AMD Radeon RX {}{}",
                &n[..1],
                "0".repeat(n.len() - 1)
            )),
            Some("vega") => Some("AMD Radeon RX Vega".to_owned()),
            _ if after("radeon") == Some("pro") => Some("AMD Radeon Pro".to_owned()),
            _ => Some("AMD Radeon Graphics".to_owned()),
        };
    }
    if has("arc") {
        return Some("Intel Arc".to_owned());
    }
    if has("iris") {
        return Some(
            if has("xe") {
                "Intel Iris Xe Graphics"
            } else {
                "Intel Iris Graphics"
            }
            .to_owned(),
        );
    }
    if has("uhd") {
        return Some("Intel UHD Graphics".to_owned());
    }
    if has("intel") && has("hd") {
        return Some("Intel HD Graphics".to_owned());
    }
    apple_chip(&words)
}

/// A dedicated card says more about the machine than the integrated one next to it.
fn pick_gpu(models: &[String]) -> Option<&String> {
    let integrated = |model: &String| {
        gpu_family(model).is_none_or(|f| {
            f.starts_with("Intel") && f != "Intel Arc" || f == "AMD Radeon Graphics"
        })
    };
    models
        .iter()
        .find(|m| !integrated(m))
        .or_else(|| models.first())
}

/// Installed memory rounded to the nearest common size.
fn ram_gb(bytes: u64) -> Option<u32> {
    if bytes == 0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let gib = bytes as f64 / f64::from(1u32 << 30);
    RAM_STEPS_GB.iter().copied().min_by(|a, b| {
        (f64::from(*a) - gib)
            .abs()
            .total_cmp(&(f64::from(*b) - gib).abs())
    })
}

/// One decimal place.
fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn whole(value: f32) -> Option<u32> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (value.is_finite() && value >= 0.0).then(|| value.round().min(u32::MAX as f32) as u32)
}

fn count(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The system part, `None` on an architecture or with a version the API does not take.
pub fn system_report(
    app_version: &str,
    os: &str,
    arch: Option<&str>,
    hardware: &Hardware,
) -> Option<SystemReport> {
    if !valid_version(app_version) {
        return None;
    }
    let gpu_model = pick_gpu(&hardware.gpus).and_then(|m| clean_model(m));
    let cpu_model = hardware.cpu.as_deref().and_then(clean_model);
    Some(SystemReport {
        app_version: app_version.to_owned(),
        os: os.to_owned(),
        os_version: hardware
            .os_version
            .as_deref()
            .and_then(|v| clean(v, OS_VERSION_MAX, OS_VERSION_CHARS)),
        os_distro: hardware
            .os_distro
            .as_deref()
            .and_then(|d| clean(d, DISTRO_MAX, NAME_CHARS)),
        arch: arch?.to_owned(),
        cpu: cpu_model.as_deref().and_then(cpu_family),
        cpu_model,
        ram_gb: hardware.ram_bytes.and_then(ram_gb),
        gpu: gpu_model.as_deref().and_then(gpu_family),
        gpu_model,
    })
}

/// The install report of `event`, `None` when a version is not one the API takes.
pub fn install_report(
    app_version: &str,
    os: &str,
    arch: Option<&str>,
    event: &TelemetryInstallEvent,
) -> Option<InstallReport> {
    if !valid_version(app_version) {
        return None;
    }
    let (kind, from_version) = match event.kind {
        TelemetryInstallKind::Install => (InstallReportKind::Install, None),
        TelemetryInstallKind::Update => (
            InstallReportKind::Update,
            Some(event.from_version.clone().filter(|v| valid_version(v))?),
        ),
    };
    Some(InstallReport {
        v: FORMAT,
        app_version: app_version.to_owned(),
        os: os.to_owned(),
        arch: arch?.to_owned(),
        kind,
        from_version,
    })
}

/// The voice part from the connection figures; `None` when there is none.
pub fn voice_report(stats: &ConnectionStatsView) -> Option<VoiceReport> {
    let audio = stats.audio.as_ref();
    let (health, issue) = audio.map_or((None, None), |a| {
        audio_codes(a.rating.rating, a.rating.issue)
    });
    let totals = audio.map(crate::session::AudioHealthView::totals);
    let report = VoiceReport {
        transport: stats.transport.map(|t| {
            match t {
                VoiceTransportKind::Udp => "udp",
                VoiceTransportKind::Tcp => "tcp",
            }
            .to_owned()
        }),
        latency_ms: stats.rtt_ms.and_then(whole),
        total_latency_ms: stats.latency.and_then(|l| whole(l.total_ms)),
        packet_loss_pct: stats
            .transport
            .map(|_| round1(f64::from(stats.loss_percent).clamp(0.0, 100.0))),
        jitter_buffer_ms: audio.map(|a| count(a.jitter_delay_ms)),
        // The bitrate belongs to the voice pipeline; without it the figure is a placeholder 0.
        send_bitrate_kbps: audio.map(|_| stats.send_bitrate_bps / 1000),
        server_limit_kbps: stats.server_max_bandwidth_bps.map(|b| b / 1000),
        audio_health: health.map(str::to_owned),
        audio_issue: issue.map(str::to_owned),
        dropouts: totals.map(|t| count(t.dropouts)),
        late_frames: totals.map(|t| count(t.late_frames)),
        concealed_frames: totals.map(|t| count(t.concealed_frames)),
        #[allow(clippy::cast_precision_loss)]
        processing_avg_ms: audio
            .map(|a| round1((a.capture_time_avg_us + a.mix_time_avg_us) as f64 / 1000.0)),
        #[allow(clippy::cast_precision_loss)]
        processing_max_ms: audio
            .map(|a| round1(a.capture_time_max_us.max(a.mix_time_max_us) as f64 / 1000.0)),
        realtime_audio: audio.map(|a| a.realtime_threads > 0),
    };
    (report != VoiceReport::default()).then_some(report)
}

/// The connection part; `None` before the connection was ever up.
pub(crate) fn connection_report(track: &ConnectionTrack, now: Instant) -> Option<ConnectionReport> {
    let connected_at = track.connected_at?;
    Some(ConnectionReport {
        duration_s: Some(
            u32::try_from(now.saturating_duration_since(connected_at).as_secs())
                .unwrap_or(u32::MAX),
        ),
        reconnects: Some(track.reconnects),
        error_codes: track.error_codes.clone(),
        mumpeer_version: track.mumpeer_version.clone().filter(|v| valid_version(v)),
        mumbot_version: track.mumbot_version.clone().filter(|v| valid_version(v)),
    })
}

/// The usage report of a connection.
pub(crate) fn metrics_report(
    system: SystemReport,
    track: &ConnectionTrack,
    now: Instant,
) -> MetricsReport {
    MetricsReport {
        v: FORMAT,
        system,
        voice: track.stats.as_ref().and_then(voice_report),
        connection: connection_report(track, now),
        shares: lock(&track.shares).clone(),
    }
}

/// The report with only the system part (the preview without any connection).
pub fn system_only(system: SystemReport) -> MetricsReport {
    MetricsReport {
        v: FORMAT,
        system,
        voice: None,
        connection: None,
        shares: Vec::new(),
    }
}

/// What this start means for the install report: a fresh install, an update from the version
/// that ran last, or nothing. Profiles from before the last run was remembered (wizard done,
/// no `last_run`) count as an update from the "What's new" version they saw, when it is a
/// different release.
pub fn install_event(
    current: &str,
    last_run: Option<&str>,
    wizard_completed: bool,
    whats_new_seen: Option<&str>,
) -> Option<TelemetryInstallEvent> {
    let update = |from: &str| {
        (from != current && valid_version(from)).then(|| TelemetryInstallEvent {
            kind: TelemetryInstallKind::Update,
            from_version: Some(from.to_owned()),
        })
    };
    match last_run {
        Some(previous) => update(previous),
        None if !wizard_completed => Some(TelemetryInstallEvent {
            kind: TelemetryInstallKind::Install,
            from_version: None,
        }),
        None => whats_new_seen.and_then(update),
    }
}

/// Notes this start in the settings: a new install or update event replaces a pending one, and
/// the current version becomes the last run.
pub fn note_start(settings: &mut Settings, current: &str) {
    if let Some(event) = install_event(
        current,
        settings.last_run_version.as_deref(),
        settings.wizard_completed,
        settings.whats_new_seen.as_deref(),
    ) {
        settings.telemetry_install_pending = Some(event);
    }
    settings.last_run_version = Some(current.to_owned());
}

/// The pending event to send now, cleared from the settings so it is sent only once; nothing
/// while "Install and update reports" is off.
pub fn take_pending(settings: &mut Settings) -> Option<TelemetryInstallEvent> {
    if settings.telemetry_install {
        settings.telemetry_install_pending.take()
    } else {
        None
    }
}

/// Sends one report to `{base}/{path}`. Fire and forget: one attempt, short timeout, the
/// answer's body is not read, failures are only logged (without the address or the body).
pub(crate) async fn post(base: &str, path: &'static str, report: &impl Serialize) {
    let body = match serde_json::to_string(report) {
        Ok(body) => body,
        Err(e) => {
            tracing::warn!(path, error = %e, "data donation report could not be built");
            return;
        }
    };
    let url = format!("{base}/{path}");
    let sent = match crate::crash::report_client(&url, SEND_TIMEOUT) {
        Ok(client) => client
            .post(&url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| e.without_url().to_string()),
        Err(e) => Err(e),
    };
    match sent {
        Ok(response) if response.status().is_success() => {
            tracing::debug!(path, "data donation report sent");
        }
        Ok(response) => {
            tracing::info!(path, status = %response.status(), "data donation report refused");
        }
        Err(e) => tracing::info!(path, error = %e, "data donation report not sent"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::audio_rating::AudioRatingView;
    use crate::session::AudioHealthView;

    fn keys(value: &serde_json::Value) -> BTreeSet<String> {
        value.as_object().unwrap().keys().cloned().collect()
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    fn hardware() -> Hardware {
        Hardware {
            cpu: Some("AMD Ryzen 7 5800X3D 8-Core Processor".into()),
            gpus: vec![
                "AMD Radeon Graphics".into(),
                "NVIDIA GeForce RTX 4070 Ti".into(),
            ],
            ram_bytes: Some(33_554_432 * 1024 - 900_000_000),
            os_version: Some("6.17".into()),
            os_distro: Some("Ubuntu 24.04".into()),
        }
    }

    fn stats() -> ConnectionStatsView {
        ConnectionStatsView {
            transport: Some(VoiceTransportKind::Udp),
            rtt_ms: Some(23.6),
            loss_percent: 1.234,
            send_bitrate_bps: 40_000,
            server_max_bandwidth_bps: Some(72_000),
            packets_sent: 10,
            packets_received: 20,
            audio: Some(AudioHealthView {
                device_xruns: 2,
                capture_late_frames: 3,
                concealed_frames: 4,
                jitter_delay_ms: 30,
                capture_time_avg_us: 400,
                mix_time_avg_us: 260,
                capture_time_max_us: 1_234,
                mix_time_max_us: 2_345,
                realtime_threads: 2,
                rating: AudioRatingView {
                    rating: AudioRating::Fair,
                    issue: Some(AudioIssue::Cpu),
                    ..AudioRatingView::default()
                },
                ..AudioHealthView::default()
            }),
            latency: Some(crate::latency::LatencyEstimateView {
                total_ms: 81.4,
                ..Default::default()
            }),
        }
    }

    fn system() -> SystemReport {
        system_report("0.14.0", "linux", Some("x86_64"), &hardware()).unwrap()
    }

    #[test]
    fn versions_must_be_plain_releases() {
        for ok in ["0.14.0", "1.2.3-rc.1", "1234.0.1", "0.1.0-beta2"] {
            assert!(valid_version(ok), "{ok}");
        }
        for bad in [
            "dev~a1b2c3d",
            "0.14",
            "0.14.0.1",
            "12345.0.0",
            "0.1.0-",
            "0.1.0-rc_1",
            "0.1.0-abcdefghijklmnopq",
            "",
        ] {
            assert!(!valid_version(bad), "{bad}");
        }
    }

    #[test]
    fn processor_families_come_from_the_model_name() {
        for (model, family) in [
            ("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz", "Intel Core i7"),
            ("12th Gen Intel(R) Core(TM) i5-12400F", "Intel Core i5"),
            ("Intel(R) Core(TM) i9-14900K", "Intel Core i9"),
            ("Intel(R) Core(TM) i3-10100", "Intel Core i3"),
            ("Intel(R) Core(TM) Ultra 7 155H", "Intel Core Ultra 7"),
            ("Intel(R) Core(TM) Ultra 9 285K", "Intel Core Ultra 9"),
            ("Intel(R) Core(TM) 7 150U", "Intel Core 7"),
            ("Intel(R) Xeon(R) W-2245 CPU @ 3.90GHz", "Intel Xeon"),
            ("Intel(R) Pentium(R) Gold G6400", "Intel Pentium"),
            ("Intel(R) Celeron(R) N4020 CPU @ 1.10GHz", "Intel Celeron"),
            ("AMD Ryzen 7 5800X3D 8-Core Processor", "AMD Ryzen 7"),
            ("AMD Ryzen 5 7600 6-Core Processor", "AMD Ryzen 5"),
            ("AMD Ryzen 9 7950X 16-Core Processor", "AMD Ryzen 9"),
            ("AMD Ryzen 3 3200G with Radeon Vega Graphics", "AMD Ryzen 3"),
            ("AMD Ryzen AI 9 HX 370 w/ Radeon 890M", "AMD Ryzen AI 9"),
            (
                "AMD Ryzen Threadripper PRO 5995WX 64-Cores",
                "AMD Ryzen Threadripper",
            ),
            ("AMD Athlon Silver 3050U with Radeon Graphics", "AMD Athlon"),
            ("AMD EPYC 7763 64-Core Processor", "AMD EPYC"),
            ("Apple M1", "Apple M1"),
            ("Apple M3 Pro", "Apple M3"),
            ("Apple M4 Max", "Apple M4"),
            ("Apple M2 Ultra", "Apple M2"),
        ] {
            assert_eq!(cpu_family(model).as_deref(), Some(family), "{model}");
        }
        assert_eq!(cpu_family("ARMv8 Processor rev 1 (v8l)"), None);
        assert_eq!(cpu_family(""), None);
    }

    #[test]
    fn graphics_families_come_from_the_model_name() {
        for (model, family) in [
            ("NVIDIA GeForce RTX 4070 Ti", "NVIDIA GeForce RTX 40"),
            ("NVIDIA GeForce RTX 2060 SUPER", "NVIDIA GeForce RTX 20"),
            ("NVIDIA GeForce RTX 3080", "NVIDIA GeForce RTX 30"),
            ("NVIDIA GeForce RTX 5090", "NVIDIA GeForce RTX 50"),
            ("NVIDIA GeForce GTX 1660 Ti", "NVIDIA GeForce GTX 16"),
            ("NVIDIA GeForce GTX 1080", "NVIDIA GeForce GTX 10"),
            ("NVIDIA Quadro P2000", "NVIDIA Quadro"),
            ("NVIDIA RTX A4000", "NVIDIA RTX A"),
            ("AMD Radeon RX 7900 XT/7900 XTX/7900M", "AMD Radeon RX 7000"),
            ("AMD Radeon RX 6700 XT", "AMD Radeon RX 6000"),
            ("AMD Radeon RX 9070 XT", "AMD Radeon RX 9000"),
            ("AMD Radeon RX 580", "AMD Radeon RX 500"),
            ("AMD Radeon(TM) Graphics", "AMD Radeon Graphics"),
            ("AMD Radeon 780M", "AMD Radeon Graphics"),
            ("Intel Arc A770", "Intel Arc"),
            ("Intel(R) Arc(TM) Graphics", "Intel Arc"),
            ("Intel(R) UHD Graphics 770", "Intel UHD Graphics"),
            ("Intel Iris Xe Graphics", "Intel Iris Xe Graphics"),
            ("Intel(R) HD Graphics 620", "Intel HD Graphics"),
            ("Apple M2", "Apple M2"),
        ] {
            assert_eq!(gpu_family(model).as_deref(), Some(family), "{model}");
        }
        assert_eq!(gpu_family("Matrox G200eR2"), None);
        assert_eq!(gpu_family("VMware SVGA II Adapter"), None);
    }

    #[test]
    fn model_names_lose_trademarks_clock_speed_and_junk() {
        assert_eq!(
            clean_model("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz").as_deref(),
            Some("Intel Core i7-8700K")
        );
        assert_eq!(
            clean_model("AMD Ryzen 7 5800X3D 8-Core Processor").as_deref(),
            Some("AMD Ryzen 7 5800X3D")
        );
        assert_eq!(
            clean_model("  NVIDIA® GeForce™ RTX 4070, Ti!  ").as_deref(),
            Some("NVIDIA GeForce RTX 4070 Ti")
        );
        assert_eq!(clean_model("®™ @ 3GHz"), None);
        let long = "A".repeat(100);
        assert_eq!(clean_model(&long).unwrap().len(), MODEL_MAX);
        assert_eq!(
            clean_model("-.(Odd) name").as_deref(),
            Some("Odd) name"),
            "starts with a letter or digit"
        );
    }

    #[test]
    fn distributions_and_editions_are_cleaned() {
        let mut hw = hardware();
        hw.os_distro = Some("Windows 11 Pro\u{a0}N® «Test»".into());
        let system = system_report("0.14.0", "windows", Some("x86_64"), &hw).unwrap();
        assert_eq!(system.os_distro.as_deref(), Some("Windows 11 Pro N Test"));
        hw.os_distro = Some("x".repeat(60));
        let system = system_report("0.14.0", "linux", Some("x86_64"), &hw).unwrap();
        assert_eq!(system.os_distro.unwrap().len(), DISTRO_MAX);
        hw.os_distro = Some("***".into());
        let system = system_report("0.14.0", "linux", Some("x86_64"), &hw).unwrap();
        assert_eq!(system.os_distro, None);
    }

    #[test]
    fn memory_is_rounded_to_common_sizes() {
        let gib = 1u64 << 30;
        assert_eq!(ram_gb(gib * 31 + gib / 2), Some(32));
        assert_eq!(ram_gb(gib * 15), Some(16));
        assert_eq!(ram_gb(gib * 7 + gib / 2), Some(8));
        assert_eq!(ram_gb(gib * 11), Some(12));
        assert_eq!(ram_gb(gib), Some(2));
        assert_eq!(ram_gb(gib * 1000), Some(256));
        assert_eq!(ram_gb(0), None);
    }

    #[test]
    fn the_system_part_has_families_models_and_nothing_else() {
        let value = serde_json::to_value(system()).unwrap();
        assert_eq!(
            keys(&value),
            set(&[
                "app_version",
                "os",
                "os_version",
                "os_distro",
                "arch",
                "cpu",
                "cpu_model",
                "ram_gb",
                "gpu",
                "gpu_model",
            ])
        );
        assert_eq!(value["cpu"], "AMD Ryzen 7");
        assert_eq!(value["cpu_model"], "AMD Ryzen 7 5800X3D");
        // The dedicated card wins over the integrated one.
        assert_eq!(value["gpu"], "NVIDIA GeForce RTX 40");
        assert_eq!(value["gpu_model"], "NVIDIA GeForce RTX 4070 Ti");
        assert_eq!(value["ram_gb"], 32);
    }

    #[test]
    fn unknown_values_are_left_out() {
        let system =
            system_report("0.14.0", "macos", Some("aarch64"), &Hardware::default()).unwrap();
        assert_eq!(
            keys(&serde_json::to_value(&system).unwrap()),
            set(&["app_version", "os", "arch"])
        );
        let report = system_only(system);
        assert_eq!(
            keys(&serde_json::to_value(&report).unwrap()),
            set(&["v", "system"])
        );
        let unknown = Hardware {
            cpu: Some("Some Vendor 9000".into()),
            gpus: vec!["Matrox G200eR2".into()],
            ..Hardware::default()
        };
        let system = system_report("0.14.0", "linux", Some("x86_64"), &unknown).unwrap();
        assert_eq!(system.cpu, None);
        assert_eq!(system.gpu, None);
        assert_eq!(system.cpu_model.as_deref(), Some("Some Vendor 9000"));
    }

    #[test]
    fn unsupported_architectures_and_dev_builds_send_nothing() {
        assert_eq!(
            system_report("dev~abc", "linux", Some("x86_64"), &hardware()),
            None
        );
        let install = TelemetryInstallEvent {
            kind: TelemetryInstallKind::Install,
            from_version: None,
        };
        assert_eq!(install_report("0.14.0", "linux", None, &install), None);
    }

    #[test]
    fn systems_the_api_does_not_list_yet_are_sent_as_is() {
        let install = TelemetryInstallEvent {
            kind: TelemetryInstallKind::Install,
            from_version: None,
        };
        let report = install_report("0.14.0", "freebsd", Some("x86_64"), &install).unwrap();
        assert_eq!(report.os, "freebsd");
        let system = system_report("0.14.0", "freebsd", Some("x86_64"), &hardware()).unwrap();
        assert_eq!(system.os, "freebsd");
    }

    #[test]
    fn install_reports_have_exactly_the_api_fields() {
        let install = TelemetryInstallEvent {
            kind: TelemetryInstallKind::Install,
            from_version: None,
        };
        let report = install_report("0.14.0", "windows", Some("x86_64"), &install).unwrap();
        assert_eq!(
            serde_json::to_string(&report).unwrap(),
            r#"{"v":1,"app_version":"0.14.0","os":"windows","arch":"x86_64","kind":"install"}"#
        );
        let update = TelemetryInstallEvent {
            kind: TelemetryInstallKind::Update,
            from_version: Some("0.13.0".into()),
        };
        let report = install_report("0.14.0", "linux", Some("aarch64"), &update).unwrap();
        assert_eq!(
            serde_json::to_string(&report).unwrap(),
            r#"{"v":1,"app_version":"0.14.0","os":"linux","arch":"aarch64","kind":"update","from_version":"0.13.0"}"#
        );
        let bad = TelemetryInstallEvent {
            kind: TelemetryInstallKind::Update,
            from_version: Some("dev~abc".into()),
        };
        assert_eq!(
            install_report("0.14.0", "linux", Some("x86_64"), &bad),
            None
        );
    }

    #[test]
    fn the_voice_part_rounds_and_maps_the_rating() {
        let value = serde_json::to_value(voice_report(&stats()).unwrap()).unwrap();
        assert_eq!(
            keys(&value),
            set(&[
                "transport",
                "latency_ms",
                "total_latency_ms",
                "packet_loss_pct",
                "jitter_buffer_ms",
                "send_bitrate_kbps",
                "server_limit_kbps",
                "audio_health",
                "audio_issue",
                "dropouts",
                "late_frames",
                "concealed_frames",
                "processing_avg_ms",
                "processing_max_ms",
                "realtime_audio",
            ])
        );
        assert_eq!(value["transport"], "udp");
        assert_eq!(value["latency_ms"], 24);
        assert_eq!(value["total_latency_ms"], 81);
        assert_eq!(value["packet_loss_pct"], 1.2);
        assert_eq!(value["send_bitrate_kbps"], 40);
        assert_eq!(value["server_limit_kbps"], 72);
        assert_eq!(value["audio_health"], "medium");
        assert_eq!(value["audio_issue"], "audio_timing");
        assert_eq!(value["processing_avg_ms"], 0.7);
        assert_eq!(value["processing_max_ms"], 2.3);
        assert_eq!(value["realtime_audio"], true);
    }

    #[test]
    fn a_connection_without_voice_has_no_voice_part() {
        let stats = ConnectionStatsView {
            transport: None,
            rtt_ms: None,
            loss_percent: 0.0,
            send_bitrate_bps: 0,
            server_max_bandwidth_bps: None,
            packets_sent: 0,
            packets_received: 0,
            audio: None,
            latency: None,
        };
        assert_eq!(voice_report(&stats), None);
    }

    #[test]
    fn audio_codes_cover_every_rating() {
        assert_eq!(audio_codes(AudioRating::Good, None), (Some("good"), None));
        assert_eq!(
            audio_codes(AudioRating::Fair, Some(AudioIssue::Network)),
            (Some("medium"), Some("network"))
        );
        assert_eq!(
            audio_codes(AudioRating::Poor, Some(AudioIssue::Device)),
            (Some("poor"), Some("device"))
        );
        assert_eq!(
            audio_codes(AudioRating::Fair, Some(AudioIssue::Cpu)),
            (Some("medium"), Some("audio_timing"))
        );
        assert_eq!(
            audio_codes(AudioRating::Measuring, Some(AudioIssue::Network)),
            (None, None)
        );
    }

    #[test]
    fn error_codes_are_short_distinct_and_capped() {
        assert_eq!(
            error_code(ErrorKind::ServerUnreachable),
            "server_unreachable"
        );
        assert_eq!(error_code(ErrorKind::Io), "io");
        let mut track = ConnectionTrack::default();
        track.error("connection_timeout");
        track.error("connection_timeout");
        track.error("Not A Code");
        for i in 0..20 {
            track.error(&format!("code_{i}"));
        }
        assert_eq!(track.error_codes.len(), MAX_ERROR_CODES);
        assert_eq!(track.error_codes[0], "connection_timeout");
    }

    #[test]
    fn a_connection_report_counts_duration_and_reconnects() {
        let start = Instant::now();
        let mut track = ConnectionTrack::default();
        assert_eq!(connection_report(&track, start), None);
        track.connected(start);
        track.connected(start + Duration::from_secs(5));
        track.error("connection_closed");
        track.sample(
            Some(stats()),
            Some("0.3.1".into()),
            Some("dev-build".into()),
        );
        // A later sample without a live connection keeps what was seen.
        track.sample(None, None, None);
        let report = metrics_report(system(), &track, start + Duration::from_secs(125));
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(keys(&value), set(&["v", "system", "voice", "connection"]));
        assert_eq!(value["v"], 1);
        assert_eq!(
            keys(&value["connection"]),
            set(&["duration_s", "reconnects", "error_codes", "mumpeer_version"])
        );
        assert_eq!(value["connection"]["duration_s"], 125);
        assert_eq!(value["connection"]["reconnects"], 1);
        assert_eq!(
            value["connection"]["error_codes"],
            serde_json::json!(["connection_closed"])
        );
        assert!(serde_json::to_string(&report).unwrap().len() < 8 * 1024);
    }

    #[test]
    fn a_fresh_install_is_reported_once() {
        assert_eq!(
            install_event("0.14.0", None, false, None),
            Some(TelemetryInstallEvent {
                kind: TelemetryInstallKind::Install,
                from_version: None
            })
        );
        let mut settings = Settings::default();
        note_start(&mut settings, "0.14.0");
        assert_eq!(settings.last_run_version.as_deref(), Some("0.14.0"));
        assert!(settings.telemetry_install_pending.is_some());
        // The next start of the same version adds nothing.
        settings.telemetry_install_pending = None;
        note_start(&mut settings, "0.14.0");
        assert_eq!(settings.telemetry_install_pending, None);
    }

    #[test]
    fn an_update_is_reported_with_the_previous_version() {
        assert_eq!(
            install_event("0.15.0", Some("0.14.0"), true, Some("0.14.0")),
            Some(TelemetryInstallEvent {
                kind: TelemetryInstallKind::Update,
                from_version: Some("0.14.0".into())
            })
        );
        assert_eq!(install_event("0.14.0", Some("0.14.0"), true, None), None);
        // A newer update replaces the one not sent yet.
        let mut settings = Settings {
            wizard_completed: true,
            last_run_version: Some("0.14.0".into()),
            ..Settings::default()
        };
        note_start(&mut settings, "0.15.0");
        note_start(&mut settings, "0.16.0");
        assert_eq!(
            settings
                .telemetry_install_pending
                .as_ref()
                .and_then(|e| e.from_version.as_deref()),
            Some("0.15.0")
        );
    }

    #[test]
    fn a_profile_from_before_0_14_uses_the_whats_new_version() {
        assert_eq!(
            install_event("0.14.0", None, true, Some("0.13.0")),
            Some(TelemetryInstallEvent {
                kind: TelemetryInstallKind::Update,
                from_version: Some("0.13.0".into())
            })
        );
        assert_eq!(install_event("0.14.0", None, true, Some("0.14.0")), None);
        assert_eq!(install_event("0.14.0", None, true, Some("dev~abc")), None);
        assert_eq!(install_event("0.14.0", None, true, None), None);
    }

    #[test]
    fn the_pending_event_is_sent_once_and_only_while_switched_on() {
        let mut settings = Settings::default();
        note_start(&mut settings, "0.14.0");
        // Off: nothing to send, the event waits.
        assert_eq!(take_pending(&mut settings), None);
        assert!(settings.telemetry_install_pending.is_some());
        // Turned on later: sent once, never twice.
        settings.telemetry_install = true;
        assert!(take_pending(&mut settings).is_some());
        assert_eq!(take_pending(&mut settings), None);
        note_start(&mut settings, "0.14.0");
        assert_eq!(take_pending(&mut settings), None);
    }

    #[tokio::test]
    async fn a_report_is_posted_as_json_to_its_path() {
        let (url, server) = crate::crash::tests::one_shot_server();
        let base = url.trim_end_matches("/api/v1/reports").to_owned();
        let install = TelemetryInstallEvent {
            kind: TelemetryInstallKind::Install,
            from_version: None,
        };
        let report = install_report("0.14.0", "linux", Some("x86_64"), &install).unwrap();
        post(&base, "install", &report).await;
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /install "), "{request}");
        assert!(
            request
                .to_ascii_lowercase()
                .contains("content-type: application/json")
        );
        assert!(request.ends_with(
            r#"{"v":1,"app_version":"0.14.0","os":"linux","arch":"x86_64","kind":"install"}"#
        ));
    }

    fn screen_facts() -> ShareFacts {
        ShareFacts {
            kind: Some(ShareReportKind::Screen),
            codec: Some(hwcodec::Codec::Av1),
            hardware: true,
            width: 1920,
            height: 1080,
            fps: 30,
            frames: 2997,
            dropped: 3,
            duration: Some(Duration::from_millis(100_900)),
        }
    }

    #[test]
    fn a_share_entry_has_exactly_the_allowed_keys() {
        let entry = share_report(&screen_facts()).unwrap();
        let json = serde_json::to_value(&entry).unwrap();
        assert_eq!(
            keys(&json),
            set(&[
                "kind",
                "codec",
                "width",
                "height",
                "fps",
                "encoder",
                "dropped_frames_pct",
                "duration_s",
            ])
        );
        assert_eq!(
            json,
            serde_json::json!({
                "kind": "screen",
                "codec": "av1",
                "width": 1920,
                "height": 1080,
                "fps": 30,
                "encoder": "hardware",
                "dropped_frames_pct": 0.1,
                "duration_s": 100,
            })
        );
    }

    #[test]
    fn unknown_share_values_are_left_out() {
        let facts = ShareFacts {
            kind: Some(ShareReportKind::Camera),
            codec: Some(hwcodec::Codec::Vp9),
            ..ShareFacts::default()
        };
        let json = serde_json::to_value(share_report(&facts).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"kind": "camera", "codec": "vp9", "encoder": "software"})
        );
    }

    #[test]
    fn a_share_that_never_encoded_has_no_entry() {
        let facts = ShareFacts {
            codec: None,
            ..screen_facts()
        };
        assert_eq!(share_report(&facts), None);
    }

    #[test]
    fn dropped_frames_are_rounded_to_one_decimal() {
        let pct = |frames, dropped| {
            share_report(&ShareFacts {
                frames,
                dropped,
                ..screen_facts()
            })
            .unwrap()
            .dropped_frames_pct
        };
        assert_eq!(pct(2, 1), Some(33.3));
        assert_eq!(pct(0, 5), Some(100.0));
        assert_eq!(pct(10, 0), Some(0.0));
        assert_eq!(pct(0, 0), None);
    }

    #[test]
    fn shares_are_capped_and_reach_the_report() {
        let mut track = ConnectionTrack::default();
        let now = Instant::now();
        track.connected(now);
        let camera = ShareFacts {
            kind: Some(ShareReportKind::Camera),
            ..screen_facts()
        };
        for _ in 0..MAX_SHARES + 3 {
            push_share(&track.shares, &camera);
        }
        let system = system_report("0.14.0", "linux", Some("x86_64"), &hardware()).unwrap();
        let report = metrics_report(system.clone(), &track, now);
        assert_eq!(report.shares.len(), MAX_SHARES);
        assert_eq!(report.shares[0].kind, ShareReportKind::Camera);
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["shares"].as_array().unwrap().len(), MAX_SHARES);
        // Without shares the key is left out.
        let json = serde_json::to_value(system_only(system)).unwrap();
        assert!(!keys(&json).contains("shares"));
    }

    #[test]
    fn only_open_connections_have_a_share_sink() {
        let state = TelemetryState::default();
        let server: ServerId = 1;
        let track = ConnectionTrack::default();
        state.connection_opened(server, &track);
        push_share(&state.share_sink(server).unwrap(), &screen_facts());
        assert_eq!(lock(&track.shares).len(), 1);
        state.connection_closed(server);
        assert!(state.share_sink(server).is_none());
    }
}
