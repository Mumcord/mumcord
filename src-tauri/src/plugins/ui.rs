//! Plugin UI trees for the UI (`plugin://ui`, the contract of the tree renderer) and the way
//! back: which component a `ui-action` belongs to.
//!
//! The types mirror the WIT `ui` interface one to one. Everything in a tree is untrusted text
//! from the plugin; the renderer validates and sanitises it.

use std::collections::HashMap;

use mumcord_plugins::api::app_menu::AppMenuEntry;
use mumcord_plugins::api::webview::WebviewPlace;
use mumcord_plugins::service::StageActivity;
use mumcord_plugins::service::UiUpdate;
use mumcord_plugins::stage::{ActivityKind, JoinError, Refusal};
use mumcord_plugins::wit::events::PanelVisibility as WitPanelVisibility;
use mumcord_plugins::wit::ui as wit;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;

use crate::commands::types::{ServerId, to_api_server_id};

/// Where a plugin tree is shown.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PluginSlot {
    /// 260×160 in the Plugins strip, 420×560 expanded.
    Panel,
    /// Next to a user's name.
    MemberBadge { session: u32 },
    /// A section on a user's profile card.
    ProfileCard { session: u32 },
    /// A local card in the chat of the current channel.
    ChatCard { id: String },
    /// A decoration next to a user's name in chat.
    ChatDecoration { session: u32 },
    /// The plugin's form in Settings → Plugins.
    Settings,
    /// The plugin's own dialog while it is open.
    Dialog,
    /// The plugin's activity in the media area (FR-9.46). Only the source of `ui-action`s: the
    /// tree arrives as [`PluginUiChange::StageTree`].
    Stage,
}

impl From<wit::Slot> for PluginSlot {
    fn from(slot: wit::Slot) -> Self {
        match slot {
            wit::Slot::Panel => Self::Panel,
            wit::Slot::MemberBadge(session) => Self::MemberBadge { session },
            wit::Slot::ProfileCard(session) => Self::ProfileCard { session },
            wit::Slot::ChatCard(id) => Self::ChatCard { id },
            wit::Slot::ChatDecoration(session) => Self::ChatDecoration { session },
            wit::Slot::Settings => Self::Settings,
            wit::Slot::Dialog => Self::Dialog,
        }
    }
}

impl PluginSlot {
    /// The slot as plugins built for API 1.0 know it; `None` for the stage, whose actions go
    /// out as 1.1 events (see `PluginService::stage_action`).
    pub fn into_wit(self) -> Option<wit::Slot> {
        Some(match self {
            Self::Panel => wit::Slot::Panel,
            Self::MemberBadge { session } => wit::Slot::MemberBadge(session),
            Self::ProfileCard { session } => wit::Slot::ProfileCard(session),
            Self::ChatCard { id } => wit::Slot::ChatCard(id),
            Self::ChatDecoration { session } => wit::Slot::ChatDecoration(session),
            Self::Settings => wit::Slot::Settings,
            Self::Dialog => wit::Slot::Dialog,
            Self::Stage => return None,
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginAnimation {
    Bob,
    Hop,
    Wave,
    Nap,
    Sparkle,
    Shake,
    Fade,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginDirection {
    Row,
    Column,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginAlign {
    Start,
    Center,
    End,
    Stretch,
}

/// Main-axis spread of a stack.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginJustify {
    Start,
    End,
    SpaceBetween,
    /// Rows: the first child takes the free width, the others keep their natural width.
    FillFirst,
}

/// Colour role of a chip or a field note.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginTone {
    Neutral,
    Success,
    Warning,
    Danger,
    Accent,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginTextStyle {
    Body,
    Caption,
    Heading,
    Monospace,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginButtonKind {
    Primary,
    Secondary,
    Danger,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginInputPurpose {
    Plain,
    /// Hosts typed here become the only ones the plugin may reach with `net.http`.
    ServerAddress,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginSelectOption {
    pub value: String,
    pub label: String,
}

/// One UI component. `color` values are theme token names (unknown ones make a tree invalid).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PluginComponent {
    Stack {
        direction: PluginDirection,
        gap: u8,
        align: PluginAlign,
        /// `None`: start.
        justify: Option<PluginJustify>,
    },
    Text {
        text: String,
        style: PluginTextStyle,
        color: Option<String>,
    },
    /// `asset` is a path inside the package's `assets/`.
    Image {
        asset: String,
        alt: String,
        width: u16,
        height: u16,
    },
    Sprite {
        asset: String,
        alt: String,
        frame_width: u16,
        frame_height: u16,
        frames: u8,
        fps: u8,
        still_frame: u8,
    },
    Meter {
        label: String,
        value: f32,
        color: Option<String>,
    },
    Button {
        label: String,
        action: String,
        kind: PluginButtonKind,
        disabled: bool,
        expanded: Option<bool>,
        /// Muted second line under the label; announced as the button's description.
        detail: Option<String>,
    },
    IconButton {
        icon: String,
        label: String,
        action: String,
        disabled: bool,
    },
    Chip {
        text: String,
        color: Option<String>,
        /// Wins over `color`.
        tone: Option<PluginTone>,
    },
    Divider,
    /// `value` none: indeterminate.
    Progress {
        label: String,
        value: Option<f32>,
    },
    List {
        label: String,
        reorder_action: Option<String>,
    },
    Toggle {
        label: String,
        value: bool,
        action: String,
        disabled: bool,
    },
    Select {
        label: String,
        options: Vec<PluginSelectOption>,
        selected: Option<String>,
        action: String,
        refresh_action: Option<String>,
        disabled: bool,
    },
    Slider {
        label: String,
        min: f32,
        max: f32,
        step: f32,
        value: f32,
        action: String,
        disabled: bool,
    },
    TextInput {
        label: String,
        value: String,
        placeholder: String,
        max_bytes: u8,
        purpose: PluginInputPurpose,
        action: String,
        disabled: bool,
        help: Option<String>,
        help_tone: Option<PluginTone>,
        /// Set: the field is in its error state and this replaces `help`.
        error: Option<String>,
    },
    /// What the user types goes into the named secret; the plugin never sees it.
    Password {
        label: String,
        secret: String,
        action: String,
        disabled: bool,
        help: Option<String>,
        help_tone: Option<PluginTone>,
        error: Option<String>,
    },
    FilePicker {
        label: String,
        accept: Vec<String>,
        action: String,
        disabled: bool,
    },
    /// `until` in Unix seconds.
    Countdown {
        label: String,
        until: f64,
    },
    /// The renderer copies `text` itself on a click; there is no action back to the plugin.
    CopyButton {
        label: String,
        text: String,
        kind: PluginButtonKind,
    },
}

/// One node of a flat tree: node 0 is the root, `children` are indices into the same list.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginNode {
    pub component: PluginComponent,
    pub animation: Option<PluginAnimation>,
    pub children: Vec<u32>,
}

/// What changed in a plugin's UI.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PluginUiChange {
    /// Replaces the slot's tree (a new chat card id appends the card).
    SetTree {
        slot: PluginSlot,
        nodes: Vec<PluginNode>,
        /// For a chat card: the server whose chat a new card goes into (`None`: the voice
        /// server, and for every other slot).
        server_id: Option<ServerId>,
    },
    /// Removes the slot's tree.
    Clear { slot: PluginSlot },
    /// Opens the plugin's dialog, or only changes its title and subtitle when it is open.
    OpenDialog {
        title: String,
        subtitle: Option<String>,
    },
    /// Closes the dialog without telling the plugin.
    CloseDialog,
    /// The plugin's panel opens in (`open`) or closes from the strip's large popover.
    PanelPopover { open: bool },
    /// Settings → Plugins → Installed opens on the plugin's details, where its permissions are
    /// (the plugin called `ui.open-permissions` after a user gesture).
    OpenPermissions,
    /// The plugin's entry in the user context menu; `None` removes it. `sessions` lists the
    /// users it shows on (`None`: every other user in the user's channel).
    UserMenuEntry {
        label: Option<String>,
        sessions: Option<Vec<u32>>,
    },
    /// The plugin's sealed web view opens (or switches page) at `url`, a `mumcord-web` URL the
    /// app serves from the plugin's `web/` folder (FR-6.46).
    WebviewShow {
        place: PluginWebviewPlace,
        url: String,
    },
    /// The web view in `place` closes; the place shows the plugin's tree again (or closes, for
    /// the side panel and the stage).
    WebviewHide { place: PluginWebviewPlace },
    /// A bridge message for the pages in `places` (untrusted text). Not part of the snapshot.
    WebviewPost {
        message: String,
        places: Vec<PluginWebviewPlace>,
    },
    /// The smallest size the plugin asks for its side panel, in CSS pixels; the UI clamps it to
    /// the panel's limits and the user may still resize (FR-9.39).
    #[serde(rename_all = "camelCase")]
    WebviewSizeHint { min_width: u32, min_height: u32 },
    /// The plain-text status line under the plugin's side panel (untrusted text, at most 80
    /// characters, no markup); empty clears it. Gone once the side panel closes.
    SidePanelStatus { text: String },
    /// The tree of the plugin's stage activity (FR-9.46); empty once the user left it.
    StageTree { nodes: Vec<PluginNode> },
}

/// Where a plugin's web view is shown.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginWebviewPlace {
    PanelPopover,
    Dialog,
    SidePanel,
    Stage,
}

impl From<PluginWebviewPlace> for WebviewPlace {
    fn from(place: PluginWebviewPlace) -> Self {
        match place {
            PluginWebviewPlace::PanelPopover => Self::PanelPopover,
            PluginWebviewPlace::Dialog => Self::Dialog,
            PluginWebviewPlace::SidePanel => Self::SidePanel,
            PluginWebviewPlace::Stage => Self::Stage,
        }
    }
}

impl From<WebviewPlace> for PluginWebviewPlace {
    fn from(place: WebviewPlace) -> Self {
        match place {
            WebviewPlace::PanelPopover => Self::PanelPopover,
            WebviewPlace::Dialog => Self::Dialog,
            WebviewPlace::SidePanel => Self::SidePanel,
            WebviewPlace::Stage => Self::Stage,
        }
    }
}

/// `plugin://ui`: a plugin changed its UI.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugin://ui")]
pub struct PluginUi {
    pub plugin: String,
    pub change: PluginUiChange,
}

/// `plugin://frame-mute`: mute (or unmute) the sound of one plugin's frames (`plugin` set) or of
/// all of them (`plugin` empty). The frame hosts send `{mumcordWebview:"mute", muted}` to the
/// page's bootstrap.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugin://frame-mute")]
pub struct PluginFrameMute {
    pub plugin: Option<String>,
    pub muted: bool,
}

/// What every plugin frame must currently hear, kept so a window that opens later (a popped-out
/// stage) can still mute its frames for a mute or deafen that happened before.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginFrameMuteState {
    /// All frames are muted (the user is deafened).
    pub all: bool,
    /// Plugins whose frames the user muted, sorted.
    pub plugins: Vec<String>,
}

/// The mute state behind [`PluginFrameMuteState`], kept in the app's managed state.
#[derive(Default)]
pub struct FrameMuteStore(std::sync::Mutex<PluginFrameMuteState>);

impl FrameMuteStore {
    /// Records one `plugin://frame-mute` change.
    pub fn apply(&self, change: &PluginFrameMute) {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &change.plugin {
            None => state.all = change.muted,
            Some(plugin) => {
                let position = state.plugins.binary_search(plugin);
                match (position, change.muted) {
                    (Err(at), true) => state.plugins.insert(at, plugin.clone()),
                    (Ok(at), false) => {
                        state.plugins.remove(at);
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn snapshot(&self) -> PluginFrameMuteState {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// How the user saw the plugin's panel.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginPanelVisibility {
    Hidden,
    Inline,
    Expanded,
}

impl From<PluginPanelVisibility> for WitPanelVisibility {
    fn from(v: PluginPanelVisibility) -> Self {
        match v {
            PluginPanelVisibility::Hidden => Self::Hidden,
            PluginPanelVisibility::Inline => Self::Inline,
            PluginPanelVisibility::Expanded => Self::Expanded,
        }
    }
}

fn animation(a: wit::Animation) -> PluginAnimation {
    match a {
        wit::Animation::Bob => PluginAnimation::Bob,
        wit::Animation::Hop => PluginAnimation::Hop,
        wit::Animation::Wave => PluginAnimation::Wave,
        wit::Animation::Nap => PluginAnimation::Nap,
        wit::Animation::Sparkle => PluginAnimation::Sparkle,
        wit::Animation::Shake => PluginAnimation::Shake,
        wit::Animation::Fade => PluginAnimation::Fade,
    }
}

fn tone(t: wit::Tone) -> PluginTone {
    match t {
        wit::Tone::Neutral => PluginTone::Neutral,
        wit::Tone::Success => PluginTone::Success,
        wit::Tone::Warning => PluginTone::Warning,
        wit::Tone::Danger => PluginTone::Danger,
        wit::Tone::Accent => PluginTone::Accent,
    }
}

fn component(c: wit::Component) -> PluginComponent {
    use PluginComponent as P;
    match c {
        wit::Component::Stack(s) => P::Stack {
            direction: match s.direction {
                wit::Direction::Row => PluginDirection::Row,
                wit::Direction::Column => PluginDirection::Column,
            },
            gap: s.gap,
            align: match s.align {
                wit::Align::Start => PluginAlign::Start,
                wit::Align::Center => PluginAlign::Center,
                wit::Align::End => PluginAlign::End,
                wit::Align::Stretch => PluginAlign::Stretch,
            },
            justify: s.justify.map(|j| match j {
                wit::Justify::Start => PluginJustify::Start,
                wit::Justify::End => PluginJustify::End,
                wit::Justify::SpaceBetween => PluginJustify::SpaceBetween,
                wit::Justify::FillFirst => PluginJustify::FillFirst,
            }),
        },
        wit::Component::Text(t) => P::Text {
            text: t.text,
            style: match t.style {
                wit::TextStyle::Body => PluginTextStyle::Body,
                wit::TextStyle::Caption => PluginTextStyle::Caption,
                wit::TextStyle::Heading => PluginTextStyle::Heading,
                wit::TextStyle::Monospace => PluginTextStyle::Monospace,
            },
            color: t.color,
        },
        wit::Component::Image(i) => P::Image {
            asset: i.asset,
            alt: i.alt,
            width: i.width,
            height: i.height,
        },
        wit::Component::Sprite(s) => P::Sprite {
            asset: s.asset,
            alt: s.alt,
            frame_width: s.frame_width,
            frame_height: s.frame_height,
            frames: s.frames,
            fps: s.fps,
            still_frame: s.still_frame,
        },
        wit::Component::Meter(m) => P::Meter {
            label: m.label,
            value: m.value,
            color: m.color,
        },
        wit::Component::Button(b) => P::Button {
            label: b.label,
            action: b.action,
            kind: match b.kind {
                wit::ButtonKind::Primary => PluginButtonKind::Primary,
                wit::ButtonKind::Secondary => PluginButtonKind::Secondary,
                wit::ButtonKind::Danger => PluginButtonKind::Danger,
            },
            disabled: b.disabled,
            expanded: b.expanded,
            detail: b.detail,
        },
        wit::Component::IconButton(b) => P::IconButton {
            icon: b.icon,
            label: b.label,
            action: b.action,
            disabled: b.disabled,
        },
        wit::Component::Chip(c) => P::Chip {
            text: c.text,
            color: c.color,
            tone: c.tone.map(tone),
        },
        wit::Component::Divider => P::Divider,
        wit::Component::Progress(p) => P::Progress {
            label: p.label,
            value: p.value,
        },
        wit::Component::List(l) => P::List {
            label: l.label,
            reorder_action: l.reorder_action,
        },
        wit::Component::Toggle(t) => P::Toggle {
            label: t.label,
            value: t.value,
            action: t.action,
            disabled: t.disabled,
        },
        wit::Component::Select(s) => P::Select {
            label: s.label,
            options: s
                .options
                .into_iter()
                .map(|o| PluginSelectOption {
                    value: o.value,
                    label: o.label,
                })
                .collect(),
            selected: s.selected,
            action: s.action,
            refresh_action: s.refresh_action,
            disabled: s.disabled,
        },
        wit::Component::Slider(s) => P::Slider {
            label: s.label,
            min: s.min,
            max: s.max,
            step: s.step,
            value: s.value,
            action: s.action,
            disabled: s.disabled,
        },
        wit::Component::TextInput(t) => P::TextInput {
            label: t.label,
            value: t.value,
            placeholder: t.placeholder,
            max_bytes: t.max_bytes,
            purpose: match t.purpose {
                wit::InputPurpose::Plain => PluginInputPurpose::Plain,
                wit::InputPurpose::ServerAddress => PluginInputPurpose::ServerAddress,
            },
            action: t.action,
            disabled: t.disabled,
            help: t.help,
            help_tone: t.help_tone.map(tone),
            error: t.error,
        },
        wit::Component::Password(p) => P::Password {
            label: p.label,
            secret: p.secret,
            action: p.action,
            disabled: p.disabled,
            help: p.help,
            help_tone: p.help_tone.map(tone),
            error: p.error,
        },
        wit::Component::FilePicker(f) => P::FilePicker {
            label: f.label,
            accept: f.accept,
            action: f.action,
            disabled: f.disabled,
        },
        // Unix seconds stay exact in a JavaScript number for millions of years.
        wit::Component::Countdown(c) => P::Countdown {
            label: c.label,
            until: c.until as f64,
        },
        wit::Component::CopyButton(b) => P::CopyButton {
            label: b.label,
            text: b.text,
            kind: match b.kind {
                wit::ButtonKind::Primary => PluginButtonKind::Primary,
                wit::ButtonKind::Secondary => PluginButtonKind::Secondary,
                wit::ButtonKind::Danger => PluginButtonKind::Danger,
            },
        },
    }
}

impl From<wit::Node> for PluginNode {
    fn from(node: wit::Node) -> Self {
        Self {
            component: component(node.component),
            animation: node.animation.map(animation),
            children: node.children,
        }
    }
}

impl PluginUiChange {
    /// The change for `plugin`'s UI update (web view pages get their full URL).
    pub fn new(plugin: &str, update: UiUpdate) -> Self {
        match update {
            UiUpdate::WebviewShow { place, entry } => Self::WebviewShow {
                place: place.into(),
                url: super::webview::url(plugin, &entry),
            },
            other => other.into(),
        }
    }
}

impl From<UiUpdate> for PluginUiChange {
    fn from(update: UiUpdate) -> Self {
        match update {
            UiUpdate::SetTree {
                slot,
                nodes,
                server,
            } => Self::SetTree {
                slot: slot.into(),
                nodes: nodes.into_iter().map(Into::into).collect(),
                server_id: server.map(to_api_server_id),
            },
            UiUpdate::Clear { slot } => Self::Clear { slot: slot.into() },
            UiUpdate::OpenDialog { title, subtitle } => Self::OpenDialog { title, subtitle },
            UiUpdate::CloseDialog => Self::CloseDialog,
            UiUpdate::PanelPopover { open } => Self::PanelPopover { open },
            UiUpdate::OpenPermissions => Self::OpenPermissions,
            UiUpdate::UserMenuEntry { label, sessions } => Self::UserMenuEntry { label, sessions },
            UiUpdate::WebviewShow { place, entry } => Self::WebviewShow {
                place: place.into(),
                url: entry,
            },
            UiUpdate::WebviewHide { place } => Self::WebviewHide {
                place: place.into(),
            },
            UiUpdate::WebviewPost { message, places } => Self::WebviewPost {
                message,
                places: places.into_iter().map(Into::into).collect(),
            },
            UiUpdate::WebviewSizeHint {
                min_width,
                min_height,
            } => Self::WebviewSizeHint {
                min_width,
                min_height,
            },
            UiUpdate::SidePanelStatus { text } => Self::SidePanelStatus { text },
            UiUpdate::StageTree { nodes } => Self::StageTree {
                nodes: nodes.into_iter().map(Into::into).collect(),
            },
        }
    }
}

/// One plugin activity as the stage and the activity line show it (mirrors the host's
/// `ActivitySnapshot` plus the starter's name). Text is untrusted.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct StageActivityView {
    pub id: String,
    pub plugin: String,
    pub plugin_name: String,
    pub title: String,
    pub starter: u32,
    pub starter_name: String,
    pub participants: Vec<u32>,
    pub max: u32,
    pub joined: bool,
    pub started_by_me: bool,
    /// The content is the plugin's web page rather than a tree.
    pub web: bool,
    pub kind: StageActivityKind,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum StageActivityKind {
    /// "<name> started <plugin> · Join".
    Activity,
    /// "<name> is playing <plugin> · Get plugin".
    GetPlugin,
}

impl From<StageActivity> for StageActivityView {
    fn from(a: StageActivity) -> Self {
        let s = a.activity;
        Self {
            id: s.id,
            plugin: s.plugin,
            plugin_name: s.plugin_name,
            title: s.title,
            starter: s.starter,
            starter_name: a.starter_name,
            participants: s.participants,
            max: s.max,
            joined: s.joined,
            started_by_me: s.started_by_me,
            web: s.web,
            kind: match s.kind {
                ActivityKind::Activity => StageActivityKind::Activity,
                ActivityKind::GetPlugin => StageActivityKind::GetPlugin,
            },
        }
    }
}

/// Why `stage_join` failed, for the UI texts ("This activity is full", "no longer running").
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum StageJoinError {
    Gone,
    Full,
    NotPermitted,
    /// The host failed internally; nothing was joined.
    Failed,
}

impl From<JoinError> for StageJoinError {
    fn from(e: JoinError) -> Self {
        match e {
            JoinError::Gone => Self::Gone,
            JoinError::Full => Self::Full,
            JoinError::NotPermitted => Self::NotPermitted,
        }
    }
}

/// The limit text for a plugin's own `stage.start` / `stage.join` that was refused.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum StageRefusal {
    /// "Too many activities in this channel".
    TooMany,
    /// "This activity is full".
    Full,
}

impl From<Refusal> for StageRefusal {
    fn from(r: Refusal) -> Self {
        match r {
            Refusal::TooMany => Self::TooMany,
            Refusal::Full => Self::Full,
        }
    }
}

/// One Apps-menu item (FR-9.53); text is untrusted.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppMenuItem {
    pub plugin: String,
    pub plugin_name: String,
    pub item: String,
    pub label: String,
    pub icon: Option<String>,
    pub enabled: bool,
    pub reason: Option<String>,
}

impl From<AppMenuEntry> for AppMenuItem {
    fn from(e: AppMenuEntry) -> Self {
        Self {
            plugin: e.plugin,
            plugin_name: e.plugin_name,
            item: e.item,
            label: e.label,
            icon: e.icon,
            enabled: e.enabled,
            reason: e.reason,
        }
    }
}

/// What an action needs from the app before the plugin gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionKind {
    /// Passed on as it is.
    Plain,
    /// A `server-address` text input: the typed host becomes reachable for `net.http`.
    ServerAddress,
    /// A password field: the typed text goes into this secret, the plugin gets no value.
    Password { secret: String },
    /// A file picker: the picked path becomes a file handle.
    File,
}

/// The current UI of every plugin, so a window that mounts late gets it and every
/// `ui-action` can be checked against what is on screen.
#[derive(Debug, Default)]
pub struct Trees {
    trees: HashMap<String, HashMap<PluginSlot, Vec<PluginNode>>>,
    /// Title and subtitle of each open dialog.
    dialogs: HashMap<String, (String, Option<String>)>,
    /// Label and the sessions it shows on (`None`: everyone).
    menu_entries: HashMap<String, (String, Option<Vec<u32>>)>,
    /// The page URL of each open frame, by plugin and place.
    webviews: HashMap<(String, PluginWebviewPlace), String>,
    /// The side-panel size hint of each plugin with an open side panel.
    size_hints: HashMap<String, (u32, u32)>,
    /// The status line of each plugin with an open side panel; never empty.
    statuses: HashMap<String, String>,
}

impl Trees {
    /// The user closed a plugin's web view. A web view in the dialog is the whole dialog to the
    /// user (Esc or ✕ closes it), so the dialog ends with it; otherwise a later snapshot would
    /// bring the dialog's tree back as a modal nobody opened.
    pub fn surface_closed(&mut self, plugin: &str, place: PluginWebviewPlace) {
        let change = if place == PluginWebviewPlace::Dialog {
            PluginUiChange::CloseDialog
        } else {
            PluginUiChange::WebviewHide { place }
        };
        self.apply(plugin, &change);
    }

    pub fn apply(&mut self, plugin: &str, change: &PluginUiChange) {
        match change {
            PluginUiChange::SetTree { slot, nodes, .. } => {
                self.trees
                    .entry(plugin.to_owned())
                    .or_default()
                    .insert(slot.clone(), nodes.clone());
            }
            PluginUiChange::Clear { slot } => {
                if let Some(slots) = self.trees.get_mut(plugin) {
                    slots.remove(slot);
                }
            }
            PluginUiChange::OpenDialog { title, subtitle } => {
                self.dialogs
                    .insert(plugin.to_owned(), (title.clone(), subtitle.clone()));
                // The modal dialog takes the popover's frame slot (FR-9.38).
                self.webviews
                    .remove(&(plugin.to_owned(), PluginWebviewPlace::PanelPopover));
            }
            PluginUiChange::CloseDialog => {
                self.dialogs.remove(plugin);
                self.webviews
                    .remove(&(plugin.to_owned(), PluginWebviewPlace::Dialog));
                if let Some(slots) = self.trees.get_mut(plugin) {
                    slots.remove(&PluginSlot::Dialog);
                }
            }
            // An event for the strip, nothing to remember.
            PluginUiChange::PanelPopover { .. } | PluginUiChange::OpenPermissions => {}
            PluginUiChange::UserMenuEntry { label, sessions } => match label {
                Some(label) => {
                    self.menu_entries
                        .insert(plugin.to_owned(), (label.clone(), sessions.clone()));
                }
                None => {
                    self.menu_entries.remove(plugin);
                }
            },
            PluginUiChange::WebviewShow { place, url } => {
                self.webviews
                    .insert((plugin.to_owned(), *place), url.clone());
            }
            PluginUiChange::WebviewHide { place } => {
                self.webviews.remove(&(plugin.to_owned(), *place));
                if *place == PluginWebviewPlace::SidePanel {
                    self.size_hints.remove(plugin);
                    self.statuses.remove(plugin);
                }
            }
            // The stage tree is kept as the `Stage` slot, so a `ui-action` from it is checked like
            // any other and a late window gets it in the snapshot. Empty: the user left.
            PluginUiChange::StageTree { nodes } => {
                if nodes.is_empty() {
                    if let Some(slots) = self.trees.get_mut(plugin) {
                        slots.remove(&PluginSlot::Stage);
                    }
                } else {
                    self.trees
                        .entry(plugin.to_owned())
                        .or_default()
                        .insert(PluginSlot::Stage, nodes.clone());
                }
            }
            // Posts are not replayed.
            PluginUiChange::WebviewPost { .. } => {}
            PluginUiChange::WebviewSizeHint {
                min_width,
                min_height,
            } => {
                self.size_hints
                    .insert(plugin.to_owned(), (*min_width, *min_height));
            }
            PluginUiChange::SidePanelStatus { text } => {
                if text.is_empty() {
                    self.statuses.remove(plugin);
                } else {
                    self.statuses.insert(plugin.to_owned(), text.clone());
                }
            }
        }
    }

    /// Plugins that are no longer running lose their UI.
    pub fn retain(&mut self, running: impl Fn(&str) -> bool) {
        self.trees.retain(|id, _| running(id));
        self.dialogs.retain(|id, _| running(id));
        self.menu_entries.retain(|id, _| running(id));
        self.webviews.retain(|(id, _), _| running(id));
        self.size_hints.retain(|id, _| running(id));
        self.statuses.retain(|id, _| running(id));
    }

    /// Everything on screen, as the changes that rebuild it.
    pub fn snapshot(&self) -> Vec<PluginUi> {
        let mut out = Vec::new();
        for (plugin, slots) in &self.trees {
            for (slot, nodes) in slots {
                let change = if *slot == PluginSlot::Stage {
                    PluginUiChange::StageTree {
                        nodes: nodes.clone(),
                    }
                } else {
                    PluginUiChange::SetTree {
                        slot: slot.clone(),
                        nodes: nodes.clone(),
                        server_id: None,
                    }
                };
                out.push(PluginUi {
                    plugin: plugin.clone(),
                    change,
                });
            }
        }
        for (plugin, (title, subtitle)) in &self.dialogs {
            out.push(PluginUi {
                plugin: plugin.clone(),
                change: PluginUiChange::OpenDialog {
                    title: title.clone(),
                    subtitle: subtitle.clone(),
                },
            });
        }
        for (plugin, (label, sessions)) in &self.menu_entries {
            out.push(PluginUi {
                plugin: plugin.clone(),
                change: PluginUiChange::UserMenuEntry {
                    label: Some(label.clone()),
                    sessions: sessions.clone(),
                },
            });
        }
        // After the dialogs, so a web view in a dialog finds it open.
        for ((plugin, place), url) in &self.webviews {
            out.push(PluginUi {
                plugin: plugin.clone(),
                change: PluginUiChange::WebviewShow {
                    place: *place,
                    url: url.clone(),
                },
            });
        }
        // After the frames, so the side panel the hint is for is open.
        for (plugin, (min_width, min_height)) in &self.size_hints {
            out.push(PluginUi {
                plugin: plugin.clone(),
                change: PluginUiChange::WebviewSizeHint {
                    min_width: *min_width,
                    min_height: *min_height,
                },
            });
        }
        for (plugin, text) in &self.statuses {
            out.push(PluginUi {
                plugin: plugin.clone(),
                change: PluginUiChange::SidePanelStatus { text: text.clone() },
            });
        }
        out
    }

    /// The kind of the enabled component that sends `action` in the slot's current tree;
    /// `None` when no such component is on screen.
    pub fn action_kind(&self, plugin: &str, slot: &PluginSlot, action: &str) -> Option<ActionKind> {
        let nodes = self.trees.get(plugin)?.get(slot)?;
        nodes
            .iter()
            .find_map(|node| kind_of(&node.component, action))
    }
}

fn kind_of(component: &PluginComponent, wanted: &str) -> Option<ActionKind> {
    use PluginComponent as P;
    let (action, disabled, kind) = match component {
        P::Button {
            action, disabled, ..
        }
        | P::IconButton {
            action, disabled, ..
        }
        | P::Toggle {
            action, disabled, ..
        }
        | P::Slider {
            action, disabled, ..
        } => (action.as_str(), *disabled, ActionKind::Plain),
        P::Select {
            action,
            refresh_action,
            disabled,
            ..
        } => {
            let hit = action == wanted || refresh_action.as_deref() == Some(wanted);
            return (hit && !disabled).then_some(ActionKind::Plain);
        }
        P::List {
            reorder_action: Some(action),
            ..
        } => (action.as_str(), false, ActionKind::Plain),
        P::TextInput {
            action,
            disabled,
            purpose,
            ..
        } => {
            let kind = match purpose {
                PluginInputPurpose::Plain => ActionKind::Plain,
                PluginInputPurpose::ServerAddress => ActionKind::ServerAddress,
            };
            (action.as_str(), *disabled, kind)
        }
        P::Password {
            action,
            secret,
            disabled,
            ..
        } => (
            action.as_str(),
            *disabled,
            ActionKind::Password {
                secret: secret.clone(),
            },
        ),
        P::FilePicker {
            action, disabled, ..
        } => (action.as_str(), *disabled, ActionKind::File),
        _ => return None,
    };
    (action == wanted && !disabled).then_some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mute(plugin: Option<&str>, muted: bool) -> PluginFrameMute {
        PluginFrameMute {
            plugin: plugin.map(str::to_owned),
            muted,
        }
    }

    #[test]
    fn frame_mute_store_keeps_deafen_and_per_plugin_state() {
        let store = FrameMuteStore::default();
        assert_eq!(store.snapshot(), PluginFrameMuteState::default());
        store.apply(&mute(None, true));
        store.apply(&mute(Some("b"), true));
        store.apply(&mute(Some("a"), true));
        store.apply(&mute(Some("a"), true));
        assert_eq!(
            store.snapshot(),
            PluginFrameMuteState {
                all: true,
                plugins: vec!["a".into(), "b".into()]
            }
        );
        store.apply(&mute(Some("a"), false));
        store.apply(&mute(Some("zzz"), false));
        store.apply(&mute(None, false));
        assert_eq!(
            store.snapshot(),
            PluginFrameMuteState {
                all: false,
                plugins: vec!["b".into()]
            }
        );
    }

    fn node(component: PluginComponent) -> PluginNode {
        PluginNode {
            component,
            animation: None,
            children: vec![],
        }
    }

    fn set(trees: &mut Trees, slot: PluginSlot, nodes: Vec<PluginNode>) {
        trees.apply(
            "poll",
            &PluginUiChange::SetTree {
                slot,
                nodes,
                server_id: None,
            },
        );
    }

    #[test]
    fn wit_trees_become_ui_trees() {
        let wit_node = wit::Node {
            component: wit::Component::Button(wit::Button {
                label: "Vote".into(),
                action: "vote:1".into(),
                kind: wit::ButtonKind::Primary,
                disabled: false,
                expanded: Some(true),
                detail: Some("Tobias · 20:09".into()),
            }),
            animation: Some(wit::Animation::Hop),
            children: vec![],
        };
        let change: PluginUiChange = UiUpdate::SetTree {
            slot: wit::Slot::ChatCard("poll-1".into()),
            nodes: vec![wit_node],
            server: Some(2),
        }
        .into();
        assert_eq!(
            change,
            PluginUiChange::SetTree {
                slot: PluginSlot::ChatCard {
                    id: "poll-1".into()
                },
                nodes: vec![PluginNode {
                    component: PluginComponent::Button {
                        label: "Vote".into(),
                        action: "vote:1".into(),
                        kind: PluginButtonKind::Primary,
                        disabled: false,
                        expanded: Some(true),
                        detail: Some("Tobias · 20:09".into()),
                    },
                    animation: Some(PluginAnimation::Hop),
                    children: vec![],
                }],
                server_id: Some(2),
            }
        );
        let json = serde_json::to_value(&change).expect("serialises");
        assert_eq!(json["type"], "setTree");
        assert_eq!(json["serverId"], 2);
        assert_eq!(json["slot"]["kind"], "chatCard");
        assert_eq!(json["nodes"][0]["component"]["type"], "button");
    }

    #[test]
    fn actions_must_be_on_screen_and_enabled() {
        let mut trees = Trees::default();
        set(
            &mut trees,
            PluginSlot::Settings,
            vec![
                node(PluginComponent::TextInput {
                    label: "Bot".into(),
                    value: String::new(),
                    placeholder: String::new(),
                    max_bytes: 64,
                    purpose: PluginInputPurpose::ServerAddress,
                    action: "address".into(),
                    disabled: false,
                    help: None,
                    help_tone: None,
                    error: None,
                }),
                node(PluginComponent::Password {
                    label: "Key".into(),
                    secret: "api-key".into(),
                    action: "save-key".into(),
                    disabled: false,
                    help: Some("Not checked yet.".into()),
                    help_tone: Some(PluginTone::Neutral),
                    error: None,
                }),
                node(PluginComponent::Button {
                    label: "Off".into(),
                    action: "off".into(),
                    kind: PluginButtonKind::Secondary,
                    disabled: true,
                    expanded: None,
                    detail: None,
                }),
            ],
        );
        let kind = |action| trees.action_kind("poll", &PluginSlot::Settings, action);
        assert_eq!(kind("address"), Some(ActionKind::ServerAddress));
        assert_eq!(
            kind("save-key"),
            Some(ActionKind::Password {
                secret: "api-key".into()
            })
        );
        assert_eq!(kind("off"), None, "disabled");
        assert_eq!(kind("other"), None, "not on screen");
        assert_eq!(
            trees.action_kind("poll", &PluginSlot::Panel, "address"),
            None,
            "another slot"
        );
    }

    #[test]
    fn stage_errors_and_refusals_map_one_to_one() {
        assert_eq!(StageJoinError::from(JoinError::Gone), StageJoinError::Gone);
        assert_eq!(StageJoinError::from(JoinError::Full), StageJoinError::Full);
        assert_eq!(
            StageJoinError::from(JoinError::NotPermitted),
            StageJoinError::NotPermitted
        );
        assert_eq!(StageRefusal::from(Refusal::TooMany), StageRefusal::TooMany);
        assert_eq!(StageRefusal::from(Refusal::Full), StageRefusal::Full);
    }

    #[test]
    fn the_stage_slot_has_no_1_0_form() {
        assert!(PluginSlot::Stage.into_wit().is_none());
        assert!(matches!(
            PluginSlot::Panel.into_wit(),
            Some(wit::Slot::Panel)
        ));
    }

    #[test]
    fn the_stage_tree_is_replayed_and_its_actions_are_checked() {
        let mut trees = Trees::default();
        let button = node(PluginComponent::Button {
            label: "Roll".into(),
            action: "roll".into(),
            kind: PluginButtonKind::Primary,
            disabled: false,
            expanded: None,
            detail: None,
        });
        trees.apply(
            "poll",
            &PluginUiChange::StageTree {
                nodes: vec![button],
            },
        );
        assert!(matches!(
            trees.snapshot().as_slice(),
            [PluginUi {
                change: PluginUiChange::StageTree { nodes },
                ..
            }] if nodes.len() == 1
        ));
        assert_eq!(
            trees.action_kind("poll", &PluginSlot::Stage, "roll"),
            Some(ActionKind::Plain)
        );
        trees.apply("poll", &PluginUiChange::StageTree { nodes: vec![] });
        assert!(trees.snapshot().is_empty(), "left: nothing to replay");
        assert_eq!(trees.action_kind("poll", &PluginSlot::Stage, "roll"), None);
    }

    #[test]
    fn closing_the_dialog_and_forgetting_remove_the_ui() {
        let mut trees = Trees::default();
        let button = node(PluginComponent::Button {
            label: "Go".into(),
            action: "go".into(),
            kind: PluginButtonKind::Primary,
            disabled: false,
            expanded: None,
            detail: None,
        });
        set(&mut trees, PluginSlot::Dialog, vec![button.clone()]);
        set(&mut trees, PluginSlot::Panel, vec![button]);
        trees.apply(
            "poll",
            &PluginUiChange::OpenDialog {
                title: "Poll".into(),
                subtitle: Some("Night Owls".into()),
            },
        );
        assert_eq!(trees.snapshot().len(), 3);
        trees.apply("poll", &PluginUiChange::CloseDialog);
        assert_eq!(trees.snapshot().len(), 1);
        assert!(
            trees
                .action_kind("poll", &PluginSlot::Dialog, "go")
                .is_none()
        );
        trees.retain(|id| id != "poll");
        assert!(trees.snapshot().is_empty());
    }

    #[test]
    fn web_views_are_in_the_snapshot_and_close_with_their_dialog() {
        let mut trees = Trees::default();
        let show = |place| PluginUiChange::WebviewShow {
            place,
            url: "mumcord-web://localhost/snacks/index.html".into(),
        };
        trees.apply(
            "snacks",
            &PluginUiChange::OpenDialog {
                title: "Snacks".into(),
                subtitle: None,
            },
        );
        trees.apply("snacks", &show(PluginWebviewPlace::Dialog));
        trees.apply(
            "snacks",
            &PluginUiChange::WebviewPost {
                message: "hi".into(),
                places: vec![PluginWebviewPlace::Dialog],
            },
        );
        let snapshot = trees.snapshot();
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot[1].change, show(PluginWebviewPlace::Dialog));
        trees.apply("snacks", &PluginUiChange::CloseDialog);
        assert!(trees.snapshot().is_empty());
        trees.apply("snacks", &show(PluginWebviewPlace::PanelPopover));
        trees.apply(
            "snacks",
            &PluginUiChange::WebviewHide {
                place: PluginWebviewPlace::PanelPopover,
            },
        );
        assert!(trees.snapshot().is_empty());
        trees.apply("snacks", &show(PluginWebviewPlace::PanelPopover));
        trees.retain(|_| false);
        assert!(trees.snapshot().is_empty());
    }

    #[test]
    fn closing_the_dialog_web_view_ends_the_dialog_but_not_other_frames() {
        let mut trees = Trees::default();
        let show = |place| PluginUiChange::WebviewShow {
            place,
            url: "mumcord-web://localhost/snacks/index.html".into(),
        };
        trees.apply(
            "snacks",
            &PluginUiChange::OpenDialog {
                title: "Snacks".into(),
                subtitle: None,
            },
        );
        trees.apply("snacks", &show(PluginWebviewPlace::Dialog));
        trees.apply("snacks", &show(PluginWebviewPlace::SidePanel));
        trees.surface_closed("snacks", PluginWebviewPlace::Dialog);
        assert_eq!(
            trees
                .snapshot()
                .into_iter()
                .map(|ui| ui.change)
                .collect::<Vec<_>>(),
            vec![show(PluginWebviewPlace::SidePanel)]
        );
        trees.surface_closed("snacks", PluginWebviewPlace::SidePanel);
        assert!(trees.snapshot().is_empty());
    }

    #[test]
    fn each_place_keeps_its_own_frame_and_the_side_panel_its_hint() {
        let mut trees = Trees::default();
        let show = |place| PluginUiChange::WebviewShow {
            place,
            url: "mumcord-web://localhost/board/index.html".into(),
        };
        trees.apply("board", &show(PluginWebviewPlace::Stage));
        trees.apply("board", &show(PluginWebviewPlace::SidePanel));
        let hint = PluginUiChange::WebviewSizeHint {
            min_width: 320,
            min_height: 200,
        };
        trees.apply("board", &hint);
        let snapshot = trees.snapshot();
        assert_eq!(snapshot.len(), 3);
        assert_eq!(snapshot[2].change, hint);
        trees.apply(
            "board",
            &PluginUiChange::WebviewHide {
                place: PluginWebviewPlace::SidePanel,
            },
        );
        let snapshot = trees.snapshot();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].change, show(PluginWebviewPlace::Stage));
    }

    #[test]
    fn the_side_panel_status_is_replayed_until_cleared_or_the_panel_closes() {
        let mut trees = Trees::default();
        trees.apply(
            "board",
            &PluginUiChange::WebviewShow {
                place: PluginWebviewPlace::SidePanel,
                url: "mumcord-web://localhost/board/index.html".into(),
            },
        );
        let status = |text: &str| PluginUiChange::SidePanelStatus { text: text.into() };
        trees.apply("board", &status("3 drawing"));
        let snapshot = trees.snapshot();
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot[1].change, status("3 drawing"));
        trees.apply("board", &status(""));
        assert_eq!(trees.snapshot().len(), 1);
        trees.apply("board", &status("relay"));
        trees.apply(
            "board",
            &PluginUiChange::WebviewHide {
                place: PluginWebviewPlace::SidePanel,
            },
        );
        assert!(trees.snapshot().is_empty());
    }

    #[test]
    fn selects_lists_and_toggles_take_plain_actions_unless_disabled() {
        let mut trees = Trees::default();
        set(
            &mut trees,
            PluginSlot::Panel,
            vec![
                node(PluginComponent::Select {
                    label: "Game".into(),
                    options: Vec::new(),
                    selected: None,
                    action: "pick".into(),
                    refresh_action: Some("reload".into()),
                    disabled: false,
                }),
                node(PluginComponent::List {
                    label: "Queue".into(),
                    reorder_action: Some("move".into()),
                }),
                node(PluginComponent::Toggle {
                    label: "Loud".into(),
                    value: false,
                    action: "loud".into(),
                    disabled: true,
                }),
                node(PluginComponent::FilePicker {
                    label: "File".into(),
                    accept: Vec::new(),
                    action: "file".into(),
                    disabled: false,
                }),
            ],
        );
        let kind = |action| trees.action_kind("poll", &PluginSlot::Panel, action);
        assert_eq!(kind("pick"), Some(ActionKind::Plain));
        assert_eq!(kind("reload"), Some(ActionKind::Plain));
        assert_eq!(kind("move"), Some(ActionKind::Plain));
        assert_eq!(kind("file"), Some(ActionKind::File));
        assert_eq!(kind("loud"), None, "disabled");
    }

    #[test]
    fn app_menu_entries_keep_every_field() {
        let item = AppMenuItem::from(AppMenuEntry {
            plugin: "poll".into(),
            plugin_name: "Poll".into(),
            item: "new".into(),
            label: "New poll".into(),
            icon: Some("chart".into()),
            enabled: false,
            reason: Some("Join a channel first".into()),
        });
        assert_eq!(
            item,
            AppMenuItem {
                plugin: "poll".into(),
                plugin_name: "Poll".into(),
                item: "new".into(),
                label: "New poll".into(),
                icon: Some("chart".into()),
                enabled: false,
                reason: Some("Join a channel first".into()),
            }
        );
    }

    fn rendered(component: wit::Component) -> serde_json::Value {
        let node = wit::Node {
            component,
            animation: None,
            children: vec![],
        };
        serde_json::to_value(PluginNode::from(node).component).expect("serialises")
    }

    #[test]
    fn every_wit_component_reaches_the_ui_with_all_its_fields() {
        use serde_json::json;
        let cases = [
            (
                wit::Component::Stack(wit::Stack {
                    direction: wit::Direction::Column,
                    gap: 2,
                    align: wit::Align::Center,
                    justify: Some(wit::Justify::SpaceBetween),
                }),
                json!({"type": "stack", "direction": "column", "gap": 2, "align": "center",
                       "justify": "spaceBetween"}),
            ),
            (
                wit::Component::Text(wit::Text {
                    text: "Hi".into(),
                    style: wit::TextStyle::Monospace,
                    color: Some("#fff".into()),
                }),
                json!({"type": "text", "text": "Hi", "style": "monospace", "color": "#fff"}),
            ),
            (
                wit::Component::Image(wit::Image {
                    asset: "assets/a.png".into(),
                    alt: "A".into(),
                    width: 16,
                    height: 8,
                }),
                json!({"type": "image", "asset": "assets/a.png", "alt": "A", "width": 16,
                       "height": 8}),
            ),
            (
                wit::Component::Sprite(wit::Sprite {
                    asset: "assets/s.png".into(),
                    alt: "S".into(),
                    frame_width: 4,
                    frame_height: 5,
                    frames: 6,
                    fps: 7,
                    still_frame: 1,
                }),
                json!({"type": "sprite", "asset": "assets/s.png", "alt": "S", "frameWidth": 4,
                       "frameHeight": 5, "frames": 6, "fps": 7, "stillFrame": 1}),
            ),
            (
                wit::Component::Meter(wit::Meter {
                    label: "HP".into(),
                    value: 0.5,
                    color: None,
                }),
                json!({"type": "meter", "label": "HP", "value": 0.5, "color": null}),
            ),
            (
                wit::Component::IconButton(wit::IconButton {
                    icon: "dice".into(),
                    label: "Roll".into(),
                    action: "roll".into(),
                    disabled: true,
                }),
                json!({"type": "iconButton", "icon": "dice", "label": "Roll", "action": "roll",
                       "disabled": true}),
            ),
            (
                wit::Component::Chip(wit::Chip {
                    text: "new".into(),
                    color: Some("red".into()),
                    tone: None,
                }),
                json!({"type": "chip", "text": "new", "color": "red", "tone": null}),
            ),
            (wit::Component::Divider, json!({"type": "divider"})),
            (
                wit::Component::Progress(wit::Progress {
                    label: "Up".into(),
                    value: Some(0.25),
                }),
                json!({"type": "progress", "label": "Up", "value": 0.25}),
            ),
            (
                wit::Component::List(wit::ListProps {
                    label: "Queue".into(),
                    reorder_action: Some("move".into()),
                }),
                json!({"type": "list", "label": "Queue", "reorderAction": "move"}),
            ),
            (
                wit::Component::Toggle(wit::Toggle {
                    label: "On".into(),
                    value: true,
                    action: "on".into(),
                    disabled: false,
                }),
                json!({"type": "toggle", "label": "On", "value": true, "action": "on",
                       "disabled": false}),
            ),
            (
                wit::Component::Select(wit::Select {
                    label: "Pick".into(),
                    options: vec![wit::SelectOption {
                        value: "a".into(),
                        label: "A".into(),
                    }],
                    selected: Some("a".into()),
                    action: "pick".into(),
                    refresh_action: Some("more".into()),
                    disabled: false,
                }),
                json!({"type": "select", "label": "Pick",
                       "options": [{"value": "a", "label": "A"}], "selected": "a",
                       "action": "pick", "refreshAction": "more", "disabled": false}),
            ),
            (
                wit::Component::Slider(wit::Slider {
                    label: "Vol".into(),
                    min: 0.0,
                    max: 1.0,
                    step: 0.5,
                    value: 0.5,
                    action: "vol".into(),
                    disabled: false,
                }),
                json!({"type": "slider", "label": "Vol", "min": 0.0, "max": 1.0, "step": 0.5,
                       "value": 0.5, "action": "vol", "disabled": false}),
            ),
            (
                wit::Component::TextInput(wit::TextInput {
                    label: "Bot".into(),
                    value: "x".into(),
                    placeholder: "host".into(),
                    max_bytes: 64,
                    purpose: wit::InputPurpose::ServerAddress,
                    action: "bot".into(),
                    disabled: false,
                    help: Some("Help".into()),
                    help_tone: Some(wit::Tone::Warning),
                    error: None,
                }),
                json!({"type": "textInput", "label": "Bot", "value": "x", "placeholder": "host",
                       "maxBytes": 64, "purpose": "serverAddress", "action": "bot",
                       "disabled": false, "help": "Help", "helpTone": "warning", "error": null}),
            ),
            (
                wit::Component::TextInput(wit::TextInput {
                    label: "Name".into(),
                    value: String::new(),
                    placeholder: String::new(),
                    max_bytes: 8,
                    purpose: wit::InputPurpose::Plain,
                    action: "name".into(),
                    disabled: true,
                    help: None,
                    help_tone: None,
                    error: Some("Too long".into()),
                }),
                json!({"type": "textInput", "label": "Name", "value": "", "placeholder": "",
                       "maxBytes": 8, "purpose": "plain", "action": "name", "disabled": true,
                       "help": null, "helpTone": null, "error": "Too long"}),
            ),
            (
                wit::Component::Password(wit::Password {
                    label: "Key".into(),
                    secret: "api".into(),
                    action: "key".into(),
                    disabled: false,
                    help: Some("Stored safely".into()),
                    help_tone: Some(wit::Tone::Danger),
                    error: None,
                }),
                json!({"type": "password", "label": "Key", "secret": "api", "action": "key",
                       "disabled": false, "help": "Stored safely", "helpTone": "danger",
                       "error": null}),
            ),
            (
                wit::Component::FilePicker(wit::FilePicker {
                    label: "File".into(),
                    accept: vec![".png".into()],
                    action: "file".into(),
                    disabled: false,
                }),
                json!({"type": "filePicker", "label": "File", "accept": [".png"],
                       "action": "file", "disabled": false}),
            ),
            (
                wit::Component::Countdown(wit::Countdown {
                    label: "Ends".into(),
                    until: 1000,
                }),
                json!({"type": "countdown", "label": "Ends", "until": 1000.0}),
            ),
        ];
        for (component, expected) in cases {
            let json = rendered(component);
            for (key, value) in expected.as_object().expect("object") {
                assert_eq!(&json[key], value, "{key} of {expected}");
            }
        }
    }

    #[test]
    fn wit_enums_keep_every_value() {
        for (kind, name) in [
            (wit::ButtonKind::Primary, "primary"),
            (wit::ButtonKind::Secondary, "secondary"),
            (wit::ButtonKind::Danger, "danger"),
        ] {
            let button = rendered(wit::Component::Button(wit::Button {
                label: "B".into(),
                action: "b".into(),
                kind,
                disabled: false,
                expanded: None,
                detail: None,
            }));
            let copy = rendered(wit::Component::CopyButton(wit::CopyButton {
                label: "Copy".into(),
                text: "abc".into(),
                kind,
            }));
            assert_eq!(
                (&button["kind"], &copy["kind"]),
                (&name.into(), &name.into())
            );
            assert_eq!(copy["text"], "abc");
        }
        for (tone, name) in [
            (wit::Tone::Neutral, "neutral"),
            (wit::Tone::Success, "success"),
            (wit::Tone::Warning, "warning"),
            (wit::Tone::Danger, "danger"),
            (wit::Tone::Accent, "accent"),
        ] {
            let chip = rendered(wit::Component::Chip(wit::Chip {
                text: "t".into(),
                color: None,
                tone: Some(tone),
            }));
            assert_eq!(chip["tone"], name);
        }
        for (style, name) in [
            (wit::TextStyle::Body, "body"),
            (wit::TextStyle::Caption, "caption"),
            (wit::TextStyle::Heading, "heading"),
        ] {
            let text = rendered(wit::Component::Text(wit::Text {
                text: "t".into(),
                style,
                color: None,
            }));
            assert_eq!(text["style"], name);
        }
        for (align, justify, names) in [
            (
                wit::Align::Start,
                Some(wit::Justify::Start),
                ("start", "start"),
            ),
            (wit::Align::End, Some(wit::Justify::End), ("end", "end")),
            (
                wit::Align::Stretch,
                Some(wit::Justify::FillFirst),
                ("stretch", "fillFirst"),
            ),
        ] {
            let stack = rendered(wit::Component::Stack(wit::Stack {
                direction: wit::Direction::Row,
                gap: 0,
                align,
                justify,
            }));
            assert_eq!(stack["direction"], "row");
            assert_eq!(
                (&stack["align"], &stack["justify"]),
                (&names.0.into(), &names.1.into())
            );
        }
        for (animation, name) in [
            (wit::Animation::Bob, "bob"),
            (wit::Animation::Hop, "hop"),
            (wit::Animation::Wave, "wave"),
            (wit::Animation::Nap, "nap"),
            (wit::Animation::Sparkle, "sparkle"),
            (wit::Animation::Shake, "shake"),
            (wit::Animation::Fade, "fade"),
        ] {
            let node = PluginNode::from(wit::Node {
                component: wit::Component::Divider,
                animation: Some(animation),
                children: vec![1, 2],
            });
            assert_eq!(node.children, vec![1, 2]);
            let json = serde_json::to_value(node).expect("serialises");
            assert_eq!(json["animation"], name);
        }
    }

    #[test]
    fn service_ui_updates_become_ui_changes() {
        let place = WebviewPlace::SidePanel;
        let cases = [
            (
                UiUpdate::Clear {
                    slot: wit::Slot::MemberBadge(3),
                },
                PluginUiChange::Clear {
                    slot: PluginSlot::MemberBadge { session: 3 },
                },
            ),
            (UiUpdate::CloseDialog, PluginUiChange::CloseDialog),
            (
                UiUpdate::PanelPopover { open: true },
                PluginUiChange::PanelPopover { open: true },
            ),
            (UiUpdate::OpenPermissions, PluginUiChange::OpenPermissions),
            (
                UiUpdate::UserMenuEntry {
                    label: Some("Kick".into()),
                    sessions: Some(vec![4]),
                },
                PluginUiChange::UserMenuEntry {
                    label: Some("Kick".into()),
                    sessions: Some(vec![4]),
                },
            ),
            (
                UiUpdate::WebviewShow {
                    place,
                    entry: "index.html".into(),
                },
                PluginUiChange::WebviewShow {
                    place: PluginWebviewPlace::SidePanel,
                    url: super::super::webview::url("poll", "index.html"),
                },
            ),
            (
                UiUpdate::WebviewHide {
                    place: WebviewPlace::PanelPopover,
                },
                PluginUiChange::WebviewHide {
                    place: PluginWebviewPlace::PanelPopover,
                },
            ),
            (
                UiUpdate::WebviewPost {
                    message: "hi".into(),
                    places: vec![WebviewPlace::Dialog, WebviewPlace::Stage],
                },
                PluginUiChange::WebviewPost {
                    message: "hi".into(),
                    places: vec![PluginWebviewPlace::Dialog, PluginWebviewPlace::Stage],
                },
            ),
            (
                UiUpdate::WebviewSizeHint {
                    min_width: 10,
                    min_height: 20,
                },
                PluginUiChange::WebviewSizeHint {
                    min_width: 10,
                    min_height: 20,
                },
            ),
            (
                UiUpdate::SidePanelStatus { text: "3".into() },
                PluginUiChange::SidePanelStatus { text: "3".into() },
            ),
            (
                UiUpdate::StageTree {
                    nodes: vec![wit::Node {
                        component: wit::Component::Divider,
                        animation: None,
                        children: vec![],
                    }],
                },
                PluginUiChange::StageTree {
                    nodes: vec![node(PluginComponent::Divider)],
                },
            ),
        ];
        for (update, expected) in cases {
            assert_eq!(PluginUiChange::new("poll", update), expected);
        }
        // Only `new` knows the plugin, so a plain conversion keeps the entry as it is.
        assert_eq!(
            PluginUiChange::from(UiUpdate::WebviewShow {
                place,
                entry: "index.html".into(),
            }),
            PluginUiChange::WebviewShow {
                place: PluginWebviewPlace::SidePanel,
                url: "index.html".into(),
            }
        );
        for slot in [
            wit::Slot::Panel,
            wit::Slot::ProfileCard(1),
            wit::Slot::ChatDecoration(2),
            wit::Slot::Settings,
            wit::Slot::Dialog,
        ] {
            let ours = PluginSlot::from(slot.clone());
            assert_eq!(
                format!("{:?}", ours.into_wit()),
                format!("{:?}", Some(slot))
            );
        }
    }

    #[test]
    fn cleared_slots_and_user_menu_entries_follow_the_plugin() {
        let mut trees = Trees::default();
        set(
            &mut trees,
            PluginSlot::Panel,
            vec![node(PluginComponent::Divider)],
        );
        let entry = PluginUiChange::UserMenuEntry {
            label: Some("Invite".into()),
            sessions: None,
        };
        trees.apply("poll", &entry);
        trees.apply("poll", &PluginUiChange::PanelPopover { open: true });
        trees.apply("poll", &PluginUiChange::OpenPermissions);
        let changes: Vec<_> = trees.snapshot().into_iter().map(|ui| ui.change).collect();
        assert_eq!(changes.len(), 2);
        assert!(changes.contains(&entry));

        trees.apply(
            "poll",
            &PluginUiChange::Clear {
                slot: PluginSlot::Panel,
            },
        );
        trees.apply(
            "ghost",
            &PluginUiChange::Clear {
                slot: PluginSlot::Panel,
            },
        );
        assert_eq!(
            trees
                .snapshot()
                .into_iter()
                .map(|ui| ui.change)
                .collect::<Vec<_>>(),
            vec![entry]
        );
        trees.apply(
            "poll",
            &PluginUiChange::UserMenuEntry {
                label: None,
                sessions: None,
            },
        );
        assert!(trees.snapshot().is_empty());
    }

    #[test]
    fn stage_activities_carry_the_starter_name() {
        use mumcord_plugins::stage::ActivitySnapshot;
        for (kind, view_kind) in [
            (ActivityKind::Activity, StageActivityKind::Activity),
            (ActivityKind::GetPlugin, StageActivityKind::GetPlugin),
        ] {
            let view = StageActivityView::from(StageActivity {
                activity: ActivitySnapshot {
                    id: "a1".into(),
                    plugin: "chess".into(),
                    plugin_name: "Chess".into(),
                    title: "Game".into(),
                    starter: 3,
                    participants: vec![3, 4],
                    max: 2,
                    joined: true,
                    started_by_me: false,
                    web: true,
                    kind,
                },
                starter_name: "Ann".into(),
            });
            assert_eq!(
                view,
                StageActivityView {
                    id: "a1".into(),
                    plugin: "chess".into(),
                    plugin_name: "Chess".into(),
                    title: "Game".into(),
                    starter: 3,
                    starter_name: "Ann".into(),
                    participants: vec![3, 4],
                    max: 2,
                    joined: true,
                    started_by_me: false,
                    web: true,
                    kind: view_kind,
                }
            );
        }
    }
}
