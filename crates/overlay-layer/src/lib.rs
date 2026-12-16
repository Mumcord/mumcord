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

    #[cfg(test)]
    mod tests {
        use ingame_overlay::Corner;
        use mumcord_overlay_ipc::content::{self, Config, Person, Scene};

        use super::*;

        fn config(enabled: bool) -> Config {
            Config {
                enabled,
                corner: Corner::BottomRight,
                size_percent: 100,
                opacity_percent: 100,
                show_whole_channel: false,
                show_channel_name: true,
            }
        }

        fn scene() -> Scene {
            Scene {
                channel: "Lobby".into(),
                people: vec![Person {
                    name: "Ana".into(),
                    talking: true,
                    muted: false,
                    deafened: false,
                    is_self: false,
                }],
            }
        }

        #[test]
        fn draws_the_rendered_panel_in_the_configured_corner_with_a_scaled_margin() {
            let content = content::encode(&config(true), &scene());
            let expected =
                render::render(&config(true), &scene(), font().expect("font"), 1.5).expect("panel");

            let frame = draw(&content, 1.5).expect("frame");

            assert_eq!(frame.corner, Corner::BottomRight);
            assert_eq!(frame.margin, 24);
            assert_eq!(frame.image.width, expected.width);
            assert_eq!(frame.image.height, expected.height);
            assert_eq!(frame.image.pixels, expected.pixels);
        }

        #[test]
        fn draws_nothing_for_malformed_content_or_a_disabled_overlay() {
            assert!(draw(&[0xff, 0x00, 0x13], 1.0).is_none());
            assert!(draw(&content::encode(&config(false), &scene()), 1.0).is_none());
        }
    }
}
