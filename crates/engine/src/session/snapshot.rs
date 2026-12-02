//! The snapshot of a server: everything the UI needs to draw it from scratch.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

use mumble_client_protocol::ServerState;
use mumcord_store::ServerId;

use super::convert::channel_view;
use super::machine::format_fingerprint;
use super::{Core, Engine, Inner, ServerInfoView, Snapshot, UserView, convert, followed_ids, lock};

impl Engine {
    /// Snapshot of the server the voice pipeline is bound to (in-game overlay, FR-2.2).
    pub fn snapshot(&self) -> Option<Snapshot> {
        let core = lock(&self.inner.core);
        self.inner.snapshot(&core, core.audio_server?)
    }

    pub fn snapshot_of(&self, server_id: ServerId) -> Option<Snapshot> {
        let core = lock(&self.inner.core);
        self.inner.snapshot(&core, server_id)
    }
}

impl Inner {
    pub(super) fn snapshot(&self, core: &Core, server_id: ServerId) -> Option<Snapshot> {
        let slot = core.slots.get(&server_id)?;
        let session = slot.session.as_ref()?;
        let store = lock(&self.store);
        let saved_server = store.server(server_id).ok().flatten();
        let tls_fingerprint = store.trusted_cert(server_id).ok().flatten();
        session.handle.with_state(|s: &ServerState| {
            let users: Vec<UserView> = s
                .users
                .values()
                .map(|u| {
                    let mut view =
                        self.user_view_of(server_id, u, slot.people.setting(&store, server_id, u));
                    // The server's echo of the mute/deafen just sent may still be on its way.
                    if Some(u.session) == s.session {
                        view.self_mute = slot.self_voice.mute;
                        view.self_deaf = slot.self_voice.deaf;
                    }
                    view
                })
                .collect();
            let mumcord_users = u32::try_from(
                users
                    .iter()
                    .filter(|u| u.mumcord_features.is_some())
                    .count(),
            )
            .unwrap_or(u32::MAX);
            Some(Snapshot {
                server_id,
                self_session: s.session?,
                info: ServerInfoView {
                    default_channel_id: session.default_channel_id,
                    server_label: saved_server.as_ref().map(|s| s.label.clone()),
                    server_address: saved_server.as_ref().map(|s| s.address.clone()),
                    server_port: saved_server.as_ref().map(|s| s.port),
                    tls_fingerprint: session
                        .tls
                        .as_ref()
                        .map(|c| format_fingerprint(&c.sha256_hex))
                        .or(tls_fingerprint),
                    mumcord_users,
                    tls_issuer: session.tls.as_ref().and_then(|c| c.issuer.clone()),
                    tls_valid_from: session.tls.as_ref().and_then(|c| c.valid_from.clone()),
                    tls_valid_until: session.tls.as_ref().and_then(|c| c.valid_until.clone()),
                    tls_certificate_pem: session.tls.as_ref().map(|c| c.pem.clone()),
                    ..convert::server_info_view(s)
                },
                channels: s.channels.values().map(|c| channel_view(s, c)).collect(),
                users,
                followed_channel_ids: followed_ids(&store, server_id, s),
                listened_channel_ids: crate::follow::listened_ids(&self.listened, server_id),
                unread: Vec::new(),
                read_only: slot.self_voice.own().is_none(),
                rejoin_channel_id: session.rejoin_offer,
            })
        })
    }
}
