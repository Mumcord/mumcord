//! The IPC server (Linux), built on `ingame_overlay::server`: each game that loaded the layer
//! connects, says who it is, and gets Mumcord's content for it (see
//! [`mumcord_overlay_ipc::content`]) plus a heartbeat. The socket is abstract, so games inside the
//! Steam Linux Runtime container reach it; connections from other users are refused.

use std::sync::Arc;

use ingame_overlay::server;
use mumcord_overlay_ipc::{Config, Hello, Scene};

use mumcord_engine::store::GameKey;

use super::{Shared, key_of};

pub use ingame_overlay::server::Server;

/// One connected game and what it was last sent, to log changes only.
pub struct Game {
    key: GameKey,
    last: Option<(Config, Scene)>,
}

struct Provider(Arc<Shared>);

impl server::Provider for Provider {
    type Game = Game;

    fn connected(&self, hello: &Hello) -> Option<Game> {
        let key = key_of(hello);
        self.0.record_seen(super::SeenGame {
            key: key.clone(),
            exe: hello.exe.clone(),
        });
        tracing::info!(api = ?hello.api, "in-game overlay: a game connected");
        Some(Game { key, last: None })
    }

    fn content(&self, game: &mut Game) -> Vec<u8> {
        let config = self.0.config_for(&game.key);
        let scene = if config.enabled {
            self.0.scene_for(&game.key)
        } else {
            Scene::default()
        };
        let content = mumcord_overlay_ipc::content::encode(&config, &scene);
        if game.last.as_ref() != Some(&(config, scene.clone())) {
            log_change(game.last.as_ref(), &config, &scene);
            game.last = Some((config, scene));
        }
        content
    }
}

/// Logs what a game is sent, without names.
fn log_change(last: Option<&(Config, Scene)>, config: &Config, scene: &Scene) {
    if last.is_none_or(|(c, _)| c != config) {
        tracing::debug!(enabled = config.enabled, "in-game overlay: config sent");
    }
    if config.enabled {
        tracing::debug!(
            people_count = scene.people.len(),
            talking_count = scene.people.iter().filter(|p| p.talking).count(),
            "in-game overlay: scene sent"
        );
    }
}

/// Starts the server. Fails with `AddrInUse` while another Mumcord already serves this user.
pub fn start(shared: Arc<Shared>) -> std::io::Result<Server> {
    server::start(mumcord_overlay_ipc::APP, Arc::new(Provider(shared)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mumcord_engine::store::{InGameOverlayMode, InGameOverlaySettings};
    use server::Provider as _;

    #[test]
    fn a_connected_game_is_remembered_and_gets_its_content() {
        let shared = Arc::new(Shared::default());
        let provider = Provider(shared.clone());
        let hello = Hello {
            version: 1,
            api: mumcord_overlay_ipc::Api::Vulkan,
            pid: 1,
            steam_app_id: None,
            exe: "mygame".into(),
        };
        let mut game = provider.connected(&hello).expect("accepted");
        assert_eq!(game.key, GameKey::Exe("mygame".into()));
        assert_eq!(shared.seen_games().len(), 1);
        assert_eq!(shared.seen_games()[0].exe, "mygame");

        // Switched off: the game gets the config and an empty scene.
        let mut settings = InGameOverlaySettings {
            mode: InGameOverlayMode::Off,
            ..InGameOverlaySettings::default()
        };
        shared.set_settings(settings.clone());
        let off = shared.config_for(&game.key);
        assert!(!off.enabled);
        assert_eq!(
            provider.content(&mut game),
            mumcord_overlay_ipc::content::encode(&off, &Scene::default())
        );
        assert_eq!(game.last, Some((off, Scene::default())));

        settings.mode = InGameOverlayMode::On;
        shared.set_settings(settings);
        let on = shared.config_for(&game.key);
        assert!(on.enabled);
        let scene = shared.scene_for(&game.key);
        assert_eq!(
            provider.content(&mut game),
            mumcord_overlay_ipc::content::encode(&on, &scene)
        );
        assert_eq!(game.last, Some((on, scene)));
    }
}
