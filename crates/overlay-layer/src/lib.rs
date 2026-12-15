//! Mumcord's in-game overlay library for Linux (FR-1.46b), drawn inside games. The Vulkan layer
//! (`VK_LAYER_MUMCORD_overlay`, implicit layer manifest from `src-tauri`) and the OpenGL
//! `LD_PRELOAD` fallback come from the `ingame-overlay` crate; this library only adds Mumcord's
//! names and its renderer: it decodes Mumcord's content (`mumcord_overlay_ipc::content`) and
//! draws the panel with `mumcord_overlay_ipc::render`.
//!
//! It draws nothing while Mumcord is not running, the overlay is off for the game, or anything
//! fails. See `docs/engine-api.md` (In-game overlay).

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::OnceLock;

    use ingame_overlay::layer::LayerConfig;
    use ingame_overlay::{Frame, Image};
    use mumcord_overlay_ipc::render::{self, FontRef};

    /// Margin between the overlay and the screen edges at a display scale of 1.
    const MARGIN: f32 = 16.0;

    static CONFIG: LayerConfig = LayerConfig {
        app: mumcord_overlay_ipc::APP,
        render: draw,
    };

    ingame_overlay::export_layer!(CONFIG);

    fn font() -> Option<&'static FontRef<'static>> {
        static FONT: OnceLock<Option<FontRef<'static>>> = OnceLock::new();
        FONT.get_or_init(render::font).as_ref()
    }

    /// Mumcord's panel for `content`, or `None` for anything malformed or nothing to show.
    fn draw(content: &[u8], scale: f32) -> Option<Frame> {
        let (config, scene) = mumcord_overlay_ipc::content::decode(content).ok()?;
        let image = render::render(&config, &scene, font()?, scale)?;
        Some(Frame {
            image: Image {
                width: image.width,
                height: image.height,
                pixels: image.pixels,
            },
            corner: config.corner,
            // Positive and small.
            #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
            margin: (MARGIN * scale).round() as u32,
        })
    }
}
