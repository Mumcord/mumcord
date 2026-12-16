//! The seam between the `ui`, `peers` and `chat` host functions and whoever carries them out:
//! the plugin service in the client (UI pushes, plugin messaging, chat posting) and the mock host
//! of `mumcord-plugin test`. The host functions check the permission first and then hand the
//! call over unchanged; without a [`PluginIo`] these calls return `not-permitted`.

use std::fmt::Debug;

use mumcord_store::ServerId;

use crate::api::host_calls::{Picture, PostOutcome, Waiter};
use crate::api::relay::{RelayStatus, SendError as RelaySendError};
use crate::api::webview::WebviewPlace;
use crate::runtime::wit::peers::Target;
use crate::runtime::wit::types::{BotInfo, Error, Peer};
use crate::runtime::wit::ui::{Node, Slot, UserMenuFilter};

/// What a new activity shows (WIT `stage.stage-content`), already checked.
#[derive(Debug, Clone)]
pub enum StageContent {
    Tree(Vec<Node>),
    /// The entry below `web/`.
    Web(String),
}

/// Carries out what a plugin asks of the UI, other users and the chat. `plugin` is the id of
/// the calling plugin; its permission for the call has already been checked.
///
/// `server` on chat-facing calls is the server of the event the plugin is handling (see
/// [`crate::chat::ChatRef`]); `None` outside a chat event, where the voice server is meant.
///
/// Every method runs on the plugin's own thread inside its call budget (50 ms, 500 ms during
/// `start`), so it must return quickly: queue work, don't wait for the network or the UI.
pub trait PluginIo: Send + Sync + Debug {
    /// `ui.set-tree`: replaces the tree of a slot. A new chat card goes into `server`'s chat.
    fn set_tree(
        &self,
        plugin: &str,
        slot: Slot,
        nodes: Vec<Node>,
        server: Option<ServerId>,
    ) -> Result<(), Error>;
    /// `ui.clear`.
    fn clear(&self, plugin: &str, slot: Slot);
    /// `ui.open-dialog` and `ui.open-dialog-with`.
    fn open_dialog(
        &self,
        plugin: &str,
        title: String,
        subtitle: Option<String>,
    ) -> Result<(), Error>;
    /// `ui.close-dialog`.
    fn close_dialog(&self, plugin: &str);
    /// `ui.set-user-menu-entry`.
    fn set_user_menu_entry(&self, plugin: &str, label: Option<String>) -> Result<(), Error>;
    /// `ui.set-user-menu-entry-for`: the entry only for users matching `filter` (label and
    /// session count already checked).
    fn set_user_menu_entry_for(
        &self,
        plugin: &str,
        label: String,
        filter: UserMenuFilter,
    ) -> Result<(), Error>;
    /// `ui.open-panel-popover`: the caller (api/ui.rs) checked `ui.panel`; the implementation
    /// checks that a user gesture is fresh and answers not-permitted otherwise.
    fn open_panel_popover(&self, plugin: &str) -> Result<(), Error>;
    /// `ui.close-panel-popover`.
    fn close_panel_popover(&self, plugin: &str);
    /// `ui.open-permissions`.
    fn open_permissions(&self, plugin: &str) -> Result<(), Error>;
    /// `app-menu.set-state`: the caller checked `ui.app-menu`.
    fn app_menu_set_state(
        &self,
        plugin: &str,
        item: &str,
        enabled: bool,
        reason: Option<String>,
    ) -> Result<(), Error>;
    /// `peers.send`.
    fn peer_send(&self, plugin: &str, to: Target, kind: u8, payload: Vec<u8>) -> Result<(), Error>;
    /// `peers.start-game-burst`.
    fn start_game_burst(&self, plugin: &str) -> Result<(), Error>;
    /// `peers.presence`: the user's channel, the user first.
    fn presence(&self, plugin: &str) -> Result<Vec<Peer>, Error>;
    /// `peers.bot`: the bot info of a user in the user's channel.
    fn bot(&self, plugin: &str, session: u32) -> Result<Option<BotInfo>, Error>;
    /// `chat.send`: posts "[Name] text" into `server`'s chat if a user gesture allows it.
    fn chat_send(&self, plugin: &str, text: String, server: Option<ServerId>) -> Result<(), Error>;
    /// `chat.line-hash`: the hash of the line `chat_send` would post (it includes the plugin's
    /// name, which only the implementation knows).
    fn line_hash(&self, plugin: &str, text: &str) -> u32;
    /// `chat.supersede`: `sender` is a session on `server`.
    fn supersede(
        &self,
        plugin: &str,
        card_id: String,
        sender: u32,
        hash: u32,
        server: Option<ServerId>,
    ) -> Result<(), Error>;
    /// `chat.replace` (`card` set) and `chat.hide` (`None`): `token` must be one the host issued
    /// to `plugin` with a chat event. Hosts without a chat refuse it.
    fn replace_message(
        &self,
        _plugin: &str,
        _token: u64,
        _card: Option<String>,
    ) -> Result<(), Error> {
        Err(Error::NotPermitted)
    }
    /// `webview.show` (FR-6.46, FR-9.39): the permissions for `place` are checked; the host
    /// checks the gesture for a new side panel. Hosts without web views refuse it.
    fn webview_show(
        &self,
        _plugin: &str,
        _place: WebviewPlace,
        _entry: String,
    ) -> Result<(), Error> {
        Err(Error::NotPermitted)
    }
    /// `webview.hide`.
    fn webview_hide(&self, _plugin: &str) {}
    /// `webview.post`: a message to the plugin's pages.
    fn webview_post(&self, _plugin: &str, _message: String) -> Result<(), Error> {
        Err(Error::NotPermitted)
    }
    /// `webview.set-size-hint` for the plugin's open side panel (`ui.side-panel` checked).
    fn webview_set_size_hint(
        &self,
        _plugin: &str,
        _min_width: u32,
        _min_height: u32,
    ) -> Result<(), Error> {
        Err(Error::NotPermitted)
    }
    /// `webview.set-status` for the plugin's open side panel (`ui.side-panel` checked; `text`
    /// already cleaned, empty clears the line).
    fn webview_set_status(&self, _plugin: &str, _text: String) -> Result<(), Error> {
        Err(Error::NotPermitted)
    }
    /// Opens the stage frame of an activity started with web content (`stage.start` with
    /// `stage-content.web`, FR-9.46). The caller has checked `ui.stage` and the gesture.
    fn stage_web_show(&self, _plugin: &str, _entry: String) -> Result<(), Error> {
        Err(Error::NotPermitted)
    }
    /// `stage.start` (FR-9.45, FR-9.46): the caller checked `ui.stage`, the title and the content
    /// (and `ui.webview` for web content). Checks the gesture, the channel and the limits, opens
    /// web content and returns the new activity id.
    fn stage_start(
        &self,
        _plugin: &str,
        _title: String,
        _content: StageContent,
    ) -> Result<String, Error> {
        Err(Error::NotPermitted)
    }
    /// `stage.join` from the plugin's own Join button: needs a fresh gesture.
    fn stage_join(&self, _plugin: &str, _activity: &str) -> Result<(), Error> {
        Err(Error::NotPermitted)
    }
    /// `stage.leave`.
    fn stage_leave(&self, _plugin: &str) {}
    /// `stage.end`.
    fn stage_end(&self, _plugin: &str) {}
    /// `stage.set-tree`: the caller validated the tree; `invalid` without a tree activity.
    fn stage_set_tree(&self, _plugin: &str, _nodes: Vec<Node>) -> Result<(), Error> {
        Err(Error::NotPermitted)
    }
    /// `files.save` (FR-9.103): `name` is already a plain file name and `data` within the
    /// limit. Checks and uses up the gesture, then hands the dialog to the app; the caller
    /// waits on the answer (true = saved). Hosts without dialogs refuse it.
    fn files_save(
        &self,
        _plugin: &str,
        _name: String,
        _data: Vec<u8>,
    ) -> Result<Waiter<bool>, Error> {
        Err(Error::NotPermitted)
    }
    /// `files.import-picture` (FR-9.105): checks and uses up the gesture, then hands the picker
    /// to the app; the caller waits on the answer (`None` = cancelled).
    fn files_import_picture(
        &self,
        _plugin: &str,
    ) -> Result<Waiter<Result<Option<Picture>, Error>>, Error> {
        Err(Error::NotPermitted)
    }
    /// `chat.post-image` (FR-9.104): `png` is a checked PNG and `alt` within the limit. Checks
    /// and uses up the gesture, then hands the image to the app for `server`'s chat (see
    /// [`PluginIo::chat_send`]); the caller waits on how it went out.
    fn chat_post_image(
        &self,
        _plugin: &str,
        _png: Vec<u8>,
        _alt: String,
        _server: Option<ServerId>,
    ) -> Result<Waiter<Result<PostOutcome, Error>>, Error> {
        Err(Error::NotPermitted)
    }
    /// `relay.status()` for a plugin holding `peers.relay` (FR-9.57).
    fn relay_status(&self, _plugin: &str) -> RelayStatus {
        RelayStatus::NoRelay
    }
    /// `relay.send-channel` / `relay.send-direct`: the caller checked the 64 KiB limit;
    /// `permitted` tells whether the plugin holds `peers.relay`. Checks reach, the plugin's rate
    /// and the path (relay or Mumble fallback).
    fn relay_send(
        &self,
        _plugin: &str,
        _target: crate::messaging::Target,
        _data: Vec<u8>,
        _fallback: bool,
        _permitted: bool,
    ) -> Result<(), RelaySendError> {
        Err(RelaySendError::Unavailable)
    }
}

/// A [`PluginIo`] for tests: answers every call with success and records its name.
#[cfg(test)]
pub(crate) mod recording {
    use std::sync::{Mutex, PoisonError};

    use super::*;
    use crate::api::host_calls::reply_channel;

    #[derive(Debug, Default)]
    pub(crate) struct RecordingIo {
        calls: Mutex<Vec<String>>,
    }

    impl RecordingIo {
        fn note(&self, call: impl Into<String>) {
            self.calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(call.into());
        }

        /// The calls so far, oldest first; empties the record.
        pub(crate) fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.calls.lock().unwrap_or_else(PoisonError::into_inner))
        }
    }

    impl PluginIo for RecordingIo {
        fn set_tree(
            &self,
            _plugin: &str,
            _slot: Slot,
            nodes: Vec<Node>,
            _server: Option<ServerId>,
        ) -> Result<(), Error> {
            self.note(format!("set_tree {}", nodes.len()));
            Ok(())
        }
        fn clear(&self, _plugin: &str, _slot: Slot) {
            self.note("clear");
        }
        fn open_dialog(
            &self,
            _plugin: &str,
            title: String,
            subtitle: Option<String>,
        ) -> Result<(), Error> {
            self.note(format!("open_dialog {title} {subtitle:?}"));
            Ok(())
        }
        fn close_dialog(&self, _plugin: &str) {
            self.note("close_dialog");
        }
        fn set_user_menu_entry(&self, _plugin: &str, label: Option<String>) -> Result<(), Error> {
            self.note(format!("set_user_menu_entry {label:?}"));
            Ok(())
        }
        fn set_user_menu_entry_for(
            &self,
            _plugin: &str,
            label: String,
            _filter: UserMenuFilter,
        ) -> Result<(), Error> {
            self.note(format!("set_user_menu_entry_for {label}"));
            Ok(())
        }
        fn open_panel_popover(&self, _plugin: &str) -> Result<(), Error> {
            self.note("open_panel_popover");
            Ok(())
        }
        fn close_panel_popover(&self, _plugin: &str) {
            self.note("close_panel_popover");
        }
        fn open_permissions(&self, _plugin: &str) -> Result<(), Error> {
            self.note("open_permissions");
            Ok(())
        }
        fn app_menu_set_state(
            &self,
            _plugin: &str,
            item: &str,
            enabled: bool,
            reason: Option<String>,
        ) -> Result<(), Error> {
            self.note(format!("app_menu_set_state {item} {enabled} {reason:?}"));
            Ok(())
        }
        fn peer_send(
            &self,
            _plugin: &str,
            _to: Target,
            kind: u8,
            payload: Vec<u8>,
        ) -> Result<(), Error> {
            self.note(format!("peer_send {kind} {}", payload.len()));
            Ok(())
        }
        fn start_game_burst(&self, _plugin: &str) -> Result<(), Error> {
            self.note("start_game_burst");
            Ok(())
        }
        fn presence(&self, _plugin: &str) -> Result<Vec<Peer>, Error> {
            self.note("presence");
            Ok(vec![Peer {
                session: 1,
                name: "Ada".into(),
                key: None,
            }])
        }
        fn bot(&self, _plugin: &str, session: u32) -> Result<Option<BotInfo>, Error> {
            self.note(format!("bot {session}"));
            Ok(None)
        }
        fn chat_send(
            &self,
            _plugin: &str,
            text: String,
            _server: Option<ServerId>,
        ) -> Result<(), Error> {
            self.note(format!("chat_send {text}"));
            Ok(())
        }
        fn line_hash(&self, _plugin: &str, text: &str) -> u32 {
            u32::try_from(text.len()).unwrap_or(u32::MAX)
        }
        fn supersede(
            &self,
            _plugin: &str,
            card_id: String,
            sender: u32,
            hash: u32,
            _server: Option<ServerId>,
        ) -> Result<(), Error> {
            self.note(format!("supersede {card_id} {sender} {hash}"));
            Ok(())
        }
        fn replace_message(
            &self,
            _plugin: &str,
            token: u64,
            card: Option<String>,
        ) -> Result<(), Error> {
            self.note(format!("replace_message {token} {card:?}"));
            Ok(())
        }
        fn webview_show(
            &self,
            _plugin: &str,
            place: WebviewPlace,
            entry: String,
        ) -> Result<(), Error> {
            self.note(format!("webview_show {place:?} {entry}"));
            Ok(())
        }
        fn webview_hide(&self, _plugin: &str) {
            self.note("webview_hide");
        }
        fn webview_post(&self, _plugin: &str, message: String) -> Result<(), Error> {
            self.note(format!("webview_post {message}"));
            Ok(())
        }
        fn webview_set_size_hint(
            &self,
            _plugin: &str,
            min_width: u32,
            min_height: u32,
        ) -> Result<(), Error> {
            self.note(format!("webview_set_size_hint {min_width} {min_height}"));
            Ok(())
        }
        fn webview_set_status(&self, _plugin: &str, text: String) -> Result<(), Error> {
            self.note(format!("webview_set_status {text}"));
            Ok(())
        }
        fn stage_start(
            &self,
            _plugin: &str,
            title: String,
            _content: StageContent,
        ) -> Result<String, Error> {
            self.note(format!("stage_start {title}"));
            Ok("act-1".into())
        }
        fn stage_join(&self, _plugin: &str, activity: &str) -> Result<(), Error> {
            self.note(format!("stage_join {activity}"));
            Ok(())
        }
        fn stage_leave(&self, _plugin: &str) {
            self.note("stage_leave");
        }
        fn stage_end(&self, _plugin: &str) {
            self.note("stage_end");
        }
        fn stage_set_tree(&self, _plugin: &str, nodes: Vec<Node>) -> Result<(), Error> {
            self.note(format!("stage_set_tree {}", nodes.len()));
            Ok(())
        }
        fn files_save(
            &self,
            _plugin: &str,
            name: String,
            data: Vec<u8>,
        ) -> Result<Waiter<bool>, Error> {
            self.note(format!("files_save {name} {}", data.len()));
            let (reply, waiter) = reply_channel();
            reply.send(true);
            Ok(waiter)
        }
        fn files_import_picture(
            &self,
            _plugin: &str,
        ) -> Result<Waiter<Result<Option<Picture>, Error>>, Error> {
            self.note("files_import_picture");
            let (reply, waiter) = reply_channel();
            reply.send(Ok(Some(Picture {
                name: "a.png".into(),
                data: vec![1, 2, 3],
            })));
            Ok(waiter)
        }
        fn chat_post_image(
            &self,
            _plugin: &str,
            png: Vec<u8>,
            _alt: String,
            _server: Option<ServerId>,
        ) -> Result<Waiter<Result<PostOutcome, Error>>, Error> {
            self.note(format!("chat_post_image {}", png.len()));
            let (reply, waiter) = reply_channel();
            reply.send(Ok(PostOutcome::FileOffer));
            Ok(waiter)
        }
        fn relay_status(&self, _plugin: &str) -> RelayStatus {
            RelayStatus::Available
        }
        fn relay_send(
            &self,
            _plugin: &str,
            target: crate::messaging::Target,
            data: Vec<u8>,
            fallback: bool,
            permitted: bool,
        ) -> Result<(), RelaySendError> {
            self.note(format!(
                "relay_send {target:?} {} {fallback} {permitted}",
                data.len()
            ));
            Ok(())
        }
    }

    /// A plugin `id` holding `granted`, wired to a [`RecordingIo`]; the receiver gets what it
    /// asks the app to do.
    pub(crate) fn fixture(
        id: &str,
        granted: &[&str],
    ) -> (
        crate::runtime::PluginState,
        std::sync::Arc<RecordingIo>,
        tokio::sync::mpsc::UnboundedReceiver<crate::host::HostEvent>,
    ) {
        let io = std::sync::Arc::new(RecordingIo::default());
        let ctx = crate::runtime::HostContext {
            io: Some(io.clone()),
            ..Default::default()
        };
        ctx.grants.set(id, granted.iter().copied());
        let (state, events) = crate::runtime::PluginState::for_test(id, std::sync::Arc::new(ctx));
        (state, io, events)
    }

    /// An io that only knows the required calls: every optional one keeps its default.
    #[derive(Debug, Default)]
    pub(crate) struct BareIo;

    impl PluginIo for BareIo {
        fn set_tree(
            &self,
            _: &str,
            _: Slot,
            _: Vec<Node>,
            _: Option<ServerId>,
        ) -> Result<(), Error> {
            Ok(())
        }
        fn clear(&self, _: &str, _: Slot) {}
        fn open_dialog(&self, _: &str, _: String, _: Option<String>) -> Result<(), Error> {
            Ok(())
        }
        fn close_dialog(&self, _: &str) {}
        fn set_user_menu_entry(&self, _: &str, _: Option<String>) -> Result<(), Error> {
            Ok(())
        }
        fn set_user_menu_entry_for(
            &self,
            _: &str,
            _: String,
            _: UserMenuFilter,
        ) -> Result<(), Error> {
            Ok(())
        }
        fn open_panel_popover(&self, _: &str) -> Result<(), Error> {
            Ok(())
        }
        fn close_panel_popover(&self, _: &str) {}
        fn open_permissions(&self, _: &str) -> Result<(), Error> {
            Ok(())
        }
        fn app_menu_set_state(
            &self,
            _: &str,
            _: &str,
            _: bool,
            _: Option<String>,
        ) -> Result<(), Error> {
            Ok(())
        }
        fn peer_send(&self, _: &str, _: Target, _: u8, _: Vec<u8>) -> Result<(), Error> {
            Ok(())
        }
        fn start_game_burst(&self, _: &str) -> Result<(), Error> {
            Ok(())
        }
        fn presence(&self, _: &str) -> Result<Vec<Peer>, Error> {
            Ok(vec![])
        }
        fn bot(&self, _: &str, _: u32) -> Result<Option<BotInfo>, Error> {
            Ok(None)
        }
        fn chat_send(&self, _: &str, _: String, _: Option<ServerId>) -> Result<(), Error> {
            Ok(())
        }
        fn line_hash(&self, _: &str, _: &str) -> u32 {
            0
        }
        fn supersede(
            &self,
            _: &str,
            _: String,
            _: u32,
            _: u32,
            _: Option<ServerId>,
        ) -> Result<(), Error> {
            Ok(())
        }
    }

    #[test]
    fn a_host_without_the_optional_calls_refuses_or_ignores_them() {
        let io = BareIo;
        let node = Node {
            component: crate::runtime::wit::ui::Component::Divider,
            animation: None,
            children: vec![],
        };
        let filter = UserMenuFilter {
            bot_name: None,
            bot_module: None,
            sessions: vec![],
        };
        assert_eq!(io.set_tree("p", Slot::Panel, vec![node], None), Ok(()));
        io.clear("p", Slot::Panel);
        assert_eq!(io.open_dialog("p", "T".into(), None), Ok(()));
        io.close_dialog("p");
        assert_eq!(io.set_user_menu_entry("p", None), Ok(()));
        assert_eq!(io.set_user_menu_entry_for("p", "L".into(), filter), Ok(()));
        assert_eq!(io.open_panel_popover("p"), Ok(()));
        io.close_panel_popover("p");
        assert_eq!(io.open_permissions("p"), Ok(()));
        assert_eq!(io.app_menu_set_state("p", "i", true, None), Ok(()));
        assert_eq!(io.peer_send("p", Target::Channel, 1, vec![]), Ok(()));
        assert_eq!(io.start_game_burst("p"), Ok(()));
        assert!(io.presence("p").expect("presence").is_empty());
        assert!(io.bot("p", 1).expect("bot").is_none());
        assert_eq!(io.chat_send("p", "t".into(), None), Ok(()));
        assert_eq!(io.line_hash("p", "t"), 0);
        assert_eq!(io.supersede("p", "c".into(), 1, 2, None), Ok(()));
        assert_eq!(io.replace_message("p", 1, None), Err(Error::NotPermitted));
        assert_eq!(
            io.webview_show("p", WebviewPlace::Dialog, "a.html".into()),
            Err(Error::NotPermitted)
        );
        io.webview_hide("p");
        assert_eq!(io.webview_post("p", "m".into()), Err(Error::NotPermitted));
        assert_eq!(
            io.webview_set_size_hint("p", 1, 2),
            Err(Error::NotPermitted)
        );
        assert_eq!(
            io.webview_set_status("p", "s".into()),
            Err(Error::NotPermitted)
        );
        assert_eq!(
            io.stage_web_show("p", "a.html".into()),
            Err(Error::NotPermitted)
        );
        assert_eq!(
            io.stage_start("p", "t".into(), StageContent::Web("a.html".into())),
            Err(Error::NotPermitted)
        );
        assert_eq!(io.stage_join("p", "a"), Err(Error::NotPermitted));
        io.stage_leave("p");
        io.stage_end("p");
        assert_eq!(io.stage_set_tree("p", vec![]), Err(Error::NotPermitted));
        assert!(matches!(
            io.files_save("p", "a".into(), vec![]),
            Err(Error::NotPermitted)
        ));
        assert!(matches!(
            io.files_import_picture("p"),
            Err(Error::NotPermitted)
        ));
        assert!(matches!(
            io.chat_post_image("p", vec![], String::new(), None),
            Err(Error::NotPermitted)
        ));
        assert_eq!(io.relay_status("p"), RelayStatus::NoRelay);
        assert_eq!(
            io.relay_send("p", crate::messaging::Target::Channel, vec![], false, true),
            Err(RelaySendError::Unavailable)
        );
    }
}
