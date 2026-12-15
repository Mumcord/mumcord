//! Link previews, video player cards and inline images for links and images in messages
//! (FR-1.49, FR-1.50, FR-1.55).

use mumcord_engine::{
    AudioFormat as EngineAudioFormat, Engine, MusicKind as EngineMusicKind,
    MusicService as EngineMusicService, QueryOutcome, VideoProvider,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State, WebviewWindow};

use super::file_dialog::{SaveDialog, pick_save_path};
use super::servers::{DeepLinkOpened, LinkOutcome, parse_link};
use super::types::{ApiError, ApiResult, ErrorCode};
use crate::watch_player::PlayerServer;

/// Preview card of a link. All text is plain text, never HTML.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct LinkPreview {
    /// The link as posted, without fragment.
    pub url: String,
    pub site_name: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    /// Preview image as a `data:` URL (fetched and re-encoded by the engine).
    pub image: Option<String>,
    /// Set for YouTube and Twitch links: show a player card.
    pub video: Option<VideoEmbed>,
    /// Set for music service links and music pages: show a music card (issue #262).
    pub music: Option<MusicEmbed>,
    /// The link serves an image: show it inline (`inline_image`) instead of a card.
    pub is_image: bool,
    /// The link serves an audio file: show the audio player (`audio_info`) instead of a card.
    pub is_audio: bool,
}

/// An external image or image link, ready to show inline (FR-1.55).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct InlineImage {
    /// The image link as posted, without fragment.
    pub url: String,
    /// The image as a `data:` URL (fetched by the engine; still images re-encoded, animated
    /// GIF/WebP unchanged).
    pub src: String,
    /// Size of `src` in pixels.
    pub width: u32,
    pub height: u32,
    pub animated: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum VideoSite {
    Youtube,
    Twitch,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoEmbed {
    pub site: VideoSite,
    /// Embedded player URL; load it only after the user clicks play. Twitch needs
    /// `&parent=<host of the page>` appended.
    pub player_url: String,
    /// Channel or uploader name.
    pub channel: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MusicService {
    Spotify,
    Soundcloud,
    YoutubeMusic,
    AppleMusic,
    Tidal,
    Deezer,
    Bandcamp,
    /// Another page that says it is music.
    Other,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MusicKind {
    Track,
    Album,
    Playlist,
    Artist,
    Episode,
    Show,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MusicEmbed {
    pub service: MusicService,
    pub kind: MusicKind,
    /// The service's official embed; load it only after the user clicks play. `null`: the
    /// service has no usable embed, the card only links to it.
    pub player_url: Option<String>,
    /// Artist or uploader, when the service names one.
    pub artist: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum AudioFormat {
    Mp3,
    Ogg,
    Aac,
    Mp4,
    Wav,
    Flac,
    Webm,
}

/// A direct audio link before the click (issue #260).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct AudioInfo {
    /// The link as posted, without fragment.
    pub url: String,
    /// Sniffed from the file's first bytes.
    pub format: AudioFormat,
    /// File size in bytes, when the server said (capped at 4 GB; larger files are refused).
    pub size: Option<u32>,
}

/// Opens a link from a message in the system browser after the user clicked it. Only
/// http(s) and mailto links open.
#[tauri::command]
pub fn open_link(url: String) -> ApiResult<()> {
    if !crate::browser::is_openable(&url) {
        return Err(ApiError::new(
            ErrorCode::InvalidInput,
            "only http(s) and mailto links open",
        ));
    }
    crate::browser::open_url(url.trim())
        .map_err(|error| ApiError::new(ErrorCode::Io, error.to_string()))
}

/// Preview of an http(s) link in a message; `null` when previews are switched off in the
/// settings (then nothing is fetched) or there is nothing to show.
#[tauri::command]
pub async fn link_preview(
    engine: State<'_, Engine>,
    url: String,
) -> ApiResult<Option<LinkPreview>> {
    Ok(engine.link_preview(&url).await.map(Into::into))
}

/// What the public server query answered for a `mumble://` link (issue #175). `privacyOff` means
/// nothing was asked because the link-preview switch is off; `unreachable` means the server did not
/// answer within the query timeout. The figures are untrusted server data, shown as plain text.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MumbleLinkStats {
    PrivacyOff,
    Unreachable,
    Answered {
        ping_ms: u32,
        users: u32,
        max_users: u32,
        version: String,
    },
}

/// Live figures for the card of a `mumble://` link. Only the engine contacts the network, the
/// query never connects, and nothing is asked while the link-preview switch is off (issue #175).
#[tauri::command]
pub async fn mumble_link_stats(
    engine: State<'_, Engine>,
    url: String,
    refresh: bool,
) -> ApiResult<MumbleLinkStats> {
    let link = parse_link(&url)?;
    Ok(engine
        .server_query(&link.address, link.port, refresh)
        .await
        .into())
}

impl From<QueryOutcome> for MumbleLinkStats {
    fn from(outcome: QueryOutcome) -> Self {
        match outcome {
            QueryOutcome::Answered(query) => Self::Answered {
                ping_ms: query.ping_ms,
                users: query.users,
                max_users: query.max_users,
                version: query.version.to_string(),
            },
            QueryOutcome::NotAllowed => Self::PrivacyOff,
            QueryOutcome::Unreachable => Self::Unreachable,
        }
    }
}

/// A card's Join: the same handling as a `mumble://` link that came from outside (FR-2.13), so the
/// server bar shows the server, a running connection joins the channel and an unknown server is
/// offered for saving. Only a click on the card gets here.
#[tauri::command]
pub async fn mumble_link_join(app: AppHandle, url: String) -> ApiResult<LinkOutcome> {
    let link = parse_link(&url)?;
    let engine = app.state::<Engine>();
    let outcome = crate::deeplink::resolve(&engine, &link).await;
    crate::deeplink::deliver(
        &app,
        DeepLinkOpened {
            link: link.clone(),
            outcome: outcome.clone(),
        },
    );
    Ok(outcome)
}

/// An external image (`<img src>` in a message) or direct image link, ready to show inline;
/// `null` when previews are switched off in the settings (then nothing is fetched) or the
/// image cannot be shown (blocked address, too large, unsupported format).
#[tauri::command]
pub async fn inline_image(
    engine: State<'_, Engine>,
    url: String,
) -> ApiResult<Option<InlineImage>> {
    Ok(engine.inline_image(&url).await.map(Into::into))
}

impl From<mumcord_engine::InlineImage> for InlineImage {
    fn from(i: mumcord_engine::InlineImage) -> Self {
        Self {
            url: i.url,
            src: i.data_url,
            width: i.width,
            height: i.height,
            animated: i.animated,
        }
    }
}

/// Format and size of a direct audio link (issue #260), read from the start of the file;
/// `null` when previews are switched off in the settings (then nothing is fetched) or the link
/// is not a playable audio file (blocked address, too large, unsupported format).
#[tauri::command]
pub async fn audio_info(engine: State<'_, Engine>, url: String) -> ApiResult<Option<AudioInfo>> {
    Ok(engine.audio_info(&url).await.map(Into::into))
}

impl From<mumcord_engine::AudioInfo> for AudioInfo {
    fn from(i: mumcord_engine::AudioInfo) -> Self {
        Self {
            url: i.url,
            format: i.format.into(),
            size: i.size.map(|n| u32::try_from(n).unwrap_or(u32::MAX)),
        }
    }
}

/// The audio file of a direct audio link as a `data:` URL of its sniffed type, fetched by the
/// engine after the user clicked play (issue #260); `null` when previews are switched off or
/// the file cannot be played.
#[tauri::command]
pub async fn audio_file(engine: State<'_, Engine>, url: String) -> ApiResult<Option<String>> {
    Ok(engine.audio_file(&url).await.map(|f| f.data_url()))
}

/// Asks where to save the audio file of a direct audio link and saves it there (issue #260).
/// The engine fetches it again with the same checks as for playing. Returns false when the user
/// cancelled the save dialog.
#[tauri::command]
pub async fn audio_save(
    window: WebviewWindow,
    engine: State<'_, Engine>,
    url: String,
    dialog: SaveDialog,
) -> ApiResult<bool> {
    let path = pick_save_path(&window, dialog).await?;
    save_audio(&engine, &url, path).await
}

/// Saves the audio file of `url` to `path`, the save dialog's answer (`None`: cancelled).
async fn save_audio(
    engine: &Engine,
    url: &str,
    path: Option<std::path::PathBuf>,
) -> ApiResult<bool> {
    let Some(path) = path else {
        return Ok(false);
    };
    let file = engine
        .audio_file(url)
        .await
        .ok_or_else(|| ApiError::new(ErrorCode::InvalidInput, "not a playable audio file"))?;
    std::fs::write(&path, file.bytes)
        .map_err(|err| ApiError::new(ErrorCode::Io, err.to_string()))?;
    Ok(true)
}

/// Hides the preview card of `url` under a message for good (QA.42). Messages that were not
/// stored (history saving off) keep nothing; the UI hides the card for the session.
#[tauri::command]
pub fn preview_dismiss(
    engine: State<'_, Engine>,
    message_id: String,
    url: String,
) -> ApiResult<()> {
    Ok(engine.preview_dismiss(&message_id, &url)?)
}

/// "Clear now": deletes all cached link previews, thumbnails and images. Returns the freed
/// size in bytes (capped at 4 GB; the cache is far smaller).
#[tauri::command]
pub async fn preview_cache_clear(engine: State<'_, Engine>) -> ApiResult<u32> {
    let freed = engine.preview_cache_clear().await?;
    Ok(u32::try_from(freed).unwrap_or(u32::MAX))
}

impl From<mumcord_engine::LinkPreview> for LinkPreview {
    fn from(p: mumcord_engine::LinkPreview) -> Self {
        Self {
            url: p.url,
            site_name: p.site_name,
            title: p.title,
            description: p.description,
            image: p.image,
            video: p.video.map(|v| VideoEmbed {
                site: match v.provider {
                    VideoProvider::Youtube => VideoSite::Youtube,
                    VideoProvider::Twitch => VideoSite::Twitch,
                },
                player_url: v.player_url,
                channel: v.channel,
            }),
            music: p.music.map(|m| MusicEmbed {
                service: m.service.into(),
                kind: m.kind.into(),
                player_url: m.player_url,
                artist: m.artist,
            }),
            is_image: p.image_link,
            is_audio: p.audio_link,
        }
    }
}

impl From<EngineMusicService> for MusicService {
    fn from(s: EngineMusicService) -> Self {
        match s {
            EngineMusicService::Spotify => Self::Spotify,
            EngineMusicService::Soundcloud => Self::Soundcloud,
            EngineMusicService::YoutubeMusic => Self::YoutubeMusic,
            EngineMusicService::AppleMusic => Self::AppleMusic,
            EngineMusicService::Tidal => Self::Tidal,
            EngineMusicService::Deezer => Self::Deezer,
            EngineMusicService::Bandcamp => Self::Bandcamp,
            EngineMusicService::Other => Self::Other,
        }
    }
}

impl From<EngineMusicKind> for MusicKind {
    fn from(k: EngineMusicKind) -> Self {
        match k {
            EngineMusicKind::Track => Self::Track,
            EngineMusicKind::Album => Self::Album,
            EngineMusicKind::Playlist => Self::Playlist,
            EngineMusicKind::Artist => Self::Artist,
            EngineMusicKind::Episode => Self::Episode,
            EngineMusicKind::Show => Self::Show,
        }
    }
}

impl From<EngineAudioFormat> for AudioFormat {
    fn from(f: EngineAudioFormat) -> Self {
        match f {
            EngineAudioFormat::Mp3 => Self::Mp3,
            EngineAudioFormat::Ogg => Self::Ogg,
            EngineAudioFormat::Aac => Self::Aac,
            EngineAudioFormat::Mp4 => Self::Mp4,
            EngineAudioFormat::Wav => Self::Wav,
            EngineAudioFormat::Flac => Self::Flac,
            EngineAudioFormat::Webm => Self::Webm,
        }
    }
}

/// One remembered emoji (spec 27 FR-27.10, FR-27.24).
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct EmojiUsage {
    pub emoji: String,
    pub text_uses: u32,
    pub reaction_uses: u32,
    pub last_used_at: f64,
}

/// The emoji the person used, most recently used first. Local only, never synced.
#[tauri::command]
pub fn emoji_usage(engine: State<'_, Engine>) -> ApiResult<Vec<EmojiUsage>> {
    Ok(engine
        .emoji_usage()?
        .into_iter()
        .map(|u| EmojiUsage {
            emoji: u.emoji,
            text_uses: u.text_uses,
            reaction_uses: u.reaction_uses,
            last_used_at: u.last_used_at as f64,
        })
        .collect())
}

/// Counts one use of an emoji (base form without skin tone) in text or as a reaction.
#[tauri::command]
pub fn emoji_use(engine: State<'_, Engine>, emoji: String, reaction: bool) -> ApiResult<()> {
    let kind = if reaction {
        mumcord_engine::store::EmojiUse::Reaction
    } else {
        mumcord_engine::store::EmojiUse::Text
    };
    Ok(engine.emoji_use(&emoji, kind)?)
}

/// Links of the saved GIF favorites, most recently used first.
#[tauri::command]
pub fn gif_favorites(engine: State<'_, Engine>) -> ApiResult<Vec<String>> {
    Ok(engine.gif_favorites()?.into_iter().map(|f| f.url).collect())
}

/// Saves an http(s) image link as a favorite (at most 200; the least recently used go first).
#[tauri::command]
pub fn gif_favorite_add(engine: State<'_, Engine>, url: String) -> ApiResult<()> {
    Ok(engine.gif_favorite_add(&url)?)
}

#[tauri::command]
pub fn gif_favorite_remove(engine: State<'_, Engine>, url: String) -> ApiResult<()> {
    Ok(engine.gif_favorite_remove(&url)?)
}

/// Moves a favorite to the front of the list after it was sent.
#[tauri::command]
pub fn gif_favorite_use(engine: State<'_, Engine>, url: String) -> ApiResult<()> {
    Ok(engine.gif_favorite_use(&url)?)
}

/// URL of the loopback page that plays a YouTube or Twitch card inline (FR-2.41a); starts its
/// server on first use. Every call needs a later `embed_player_close`.
#[tauri::command]
pub async fn embed_player_open(player: State<'_, PlayerServer>) -> ApiResult<String> {
    player
        .open_embed()
        .map_err(|e| ApiError::new(ErrorCode::Io, format!("player server: {e}")))
}

/// The inline player of a chat card closed; the server stops once nothing plays.
#[tauri::command]
pub fn embed_player_close(player: State<'_, PlayerServer>) -> ApiResult<()> {
    player.close_embed();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestApp;

    #[test]
    fn only_web_and_mail_links_open() {
        let refused = open_link("file:///etc/passwd".into()).expect_err("file link");
        assert_eq!(refused.code, ErrorCode::InvalidInput);
        let refused = open_link("javascript:alert(1)".into()).expect_err("script link");
        assert_eq!(refused.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn a_preview_with_a_video_and_music_card_keeps_both() {
        let preview = LinkPreview::from(mumcord_engine::LinkPreview {
            url: "https://example.org/v".into(),
            site_name: Some("Example".into()),
            title: Some("Title".into()),
            description: None,
            image: Some("data:image/png;base64,AA==".into()),
            video: Some(mumcord_engine::VideoEmbed {
                provider: VideoProvider::Twitch,
                player_url: "https://player.twitch.tv/?channel=x".into(),
                channel: Some("x".into()),
            }),
            music: Some(mumcord_engine::MusicEmbed {
                service: EngineMusicService::Bandcamp,
                kind: EngineMusicKind::Album,
                player_url: None,
                artist: Some("Band".into()),
            }),
            image_link: false,
            audio_link: true,
        });
        assert_eq!(preview.site_name.as_deref(), Some("Example"));
        assert_eq!(
            preview.video,
            Some(VideoEmbed {
                site: VideoSite::Twitch,
                player_url: "https://player.twitch.tv/?channel=x".into(),
                channel: Some("x".into()),
            })
        );
        assert_eq!(
            preview.music,
            Some(MusicEmbed {
                service: MusicService::Bandcamp,
                kind: MusicKind::Album,
                player_url: None,
                artist: Some("Band".into()),
            })
        );
        assert!(!preview.is_image);
        assert!(preview.is_audio);
    }

    #[test]
    fn every_music_service_kind_and_audio_format_has_its_own_name() {
        let services: Vec<MusicService> = [
            EngineMusicService::Spotify,
            EngineMusicService::Soundcloud,
            EngineMusicService::YoutubeMusic,
            EngineMusicService::AppleMusic,
            EngineMusicService::Tidal,
            EngineMusicService::Deezer,
            EngineMusicService::Bandcamp,
            EngineMusicService::Other,
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            services,
            [
                MusicService::Spotify,
                MusicService::Soundcloud,
                MusicService::YoutubeMusic,
                MusicService::AppleMusic,
                MusicService::Tidal,
                MusicService::Deezer,
                MusicService::Bandcamp,
                MusicService::Other,
            ]
        );
        let kinds: Vec<MusicKind> = [
            EngineMusicKind::Track,
            EngineMusicKind::Album,
            EngineMusicKind::Playlist,
            EngineMusicKind::Artist,
            EngineMusicKind::Episode,
            EngineMusicKind::Show,
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            kinds,
            [
                MusicKind::Track,
                MusicKind::Album,
                MusicKind::Playlist,
                MusicKind::Artist,
                MusicKind::Episode,
                MusicKind::Show,
            ]
        );
        let formats: Vec<AudioFormat> = [
            EngineAudioFormat::Mp3,
            EngineAudioFormat::Ogg,
            EngineAudioFormat::Aac,
            EngineAudioFormat::Mp4,
            EngineAudioFormat::Wav,
            EngineAudioFormat::Flac,
            EngineAudioFormat::Webm,
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            formats,
            [
                AudioFormat::Mp3,
                AudioFormat::Ogg,
                AudioFormat::Aac,
                AudioFormat::Mp4,
                AudioFormat::Wav,
                AudioFormat::Flac,
                AudioFormat::Webm,
            ]
        );
    }

    #[test]
    fn inline_images_and_audio_files_keep_their_details() {
        let image = InlineImage::from(mumcord_engine::InlineImage {
            url: "https://example.org/a.gif".into(),
            data_url: "data:image/gif;base64,AA==".into(),
            width: 10,
            height: 20,
            animated: true,
        });
        assert_eq!(image.src, "data:image/gif;base64,AA==");
        assert_eq!((image.width, image.height), (10, 20));
        assert!(image.animated);
        let audio = AudioInfo::from(mumcord_engine::AudioInfo {
            url: "https://example.org/a.ogg".into(),
            format: EngineAudioFormat::Ogg,
            size: Some(u64::MAX),
        });
        assert_eq!(audio.format, AudioFormat::Ogg);
        assert_eq!(audio.size, Some(u32::MAX));
    }

    #[test]
    fn a_server_that_was_not_asked_or_did_not_answer_has_no_numbers() {
        assert_eq!(
            MumbleLinkStats::from(QueryOutcome::NotAllowed),
            MumbleLinkStats::PrivacyOff
        );
        assert_eq!(
            MumbleLinkStats::from(QueryOutcome::Unreachable),
            MumbleLinkStats::Unreachable
        );
    }

    #[test]
    fn an_answering_server_shows_its_numbers_and_a_query_waits_for_the_privacy_switch() {
        let version = mumble_client_protocol::MumbleVersion::new(1, 5, 735);
        let answered = QueryOutcome::Answered(mumcord_engine::server_query::ServerQuery {
            ping_ms: 12,
            users: 3,
            max_users: 50,
            version,
        });
        assert_eq!(
            MumbleLinkStats::from(answered),
            MumbleLinkStats::Answered {
                ping_ms: 12,
                users: 3,
                max_users: 50,
                version: version.to_string(),
            }
        );

        let t = TestApp::new();
        let mut settings = t.engine().settings().expect("settings");
        settings.link_previews = false;
        t.block_on(t.engine().update_settings(settings))
            .expect("saved");
        let stats = t
            .block_on(mumble_link_stats(
                t.engine(),
                "mumble://127.0.0.1:9".into(),
                false,
            ))
            .expect("stats");
        assert_eq!(stats, MumbleLinkStats::PrivacyOff, "nothing was asked");
    }

    #[test]
    fn a_cancelled_or_unplayable_audio_save_writes_nothing() {
        let t = TestApp::new();
        let url = "http://127.0.0.1:9/song.mp3";
        assert!(
            !t.block_on(save_audio(&t.engine(), url, None))
                .expect("cancel")
        );
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("song.mp3");
        let refused = t
            .block_on(save_audio(&t.engine(), url, Some(path.clone())))
            .expect_err("nothing to save");
        assert_eq!(refused.code, ErrorCode::InvalidInput);
        assert!(!path.exists());
    }

    #[test]
    fn a_link_that_is_no_mumble_link_has_no_stats() {
        let t = TestApp::new();
        let refused = t
            .block_on(mumble_link_stats(
                t.engine(),
                "https://example.org".into(),
                false,
            ))
            .expect_err("not a mumble link");
        assert_eq!(refused.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn links_that_serve_nothing_show_nothing() {
        let t = TestApp::new();
        let url = || "http://127.0.0.1:9/nothing".to_owned();
        assert_eq!(
            t.block_on(link_preview(t.engine(), url()))
                .expect("preview"),
            None
        );
        assert_eq!(
            t.block_on(inline_image(t.engine(), url())).expect("image"),
            None
        );
        assert_eq!(
            t.block_on(audio_info(t.engine(), url())).expect("audio"),
            None
        );
        assert_eq!(
            t.block_on(audio_file(t.engine(), url())).expect("file"),
            None
        );
        preview_dismiss(t.engine(), "12".into(), url()).expect("dismiss");
        let freed = t
            .block_on(preview_cache_clear(t.engine()))
            .expect("clear cache");
        assert_eq!(freed, 0);
    }

    #[test]
    fn emoji_use_is_counted_per_kind() {
        let t = TestApp::new();
        assert!(emoji_usage(t.engine()).expect("usage").is_empty());
        emoji_use(t.engine(), "🎉".into(), false).expect("text");
        emoji_use(t.engine(), "🎉".into(), true).expect("reaction");
        emoji_use(t.engine(), "🎉".into(), true).expect("reaction");
        let usage = emoji_usage(t.engine()).expect("usage");
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].emoji, "🎉");
        assert_eq!((usage[0].text_uses, usage[0].reaction_uses), (1, 2));
        assert!(usage[0].last_used_at > 0.0);
    }

    #[test]
    fn gif_favorites_are_added_used_and_removed() {
        let t = TestApp::new();
        let a = "https://example.org/a.gif".to_owned();
        let b = "https://example.org/b.gif".to_owned();
        gif_favorite_add(t.engine(), a.clone()).expect("add a");
        gif_favorite_add(t.engine(), b.clone()).expect("add b");
        gif_favorite_use(t.engine(), a.clone()).expect("use a");
        let favorites = gif_favorites(t.engine()).expect("list");
        assert_eq!(favorites.len(), 2);
        assert!(favorites.contains(&a) && favorites.contains(&b));
        gif_favorite_remove(t.engine(), a).expect("remove a");
        assert_eq!(gif_favorites(t.engine()).expect("list"), [b]);
        let refused = gif_favorite_add(t.engine(), "ftp://x".into()).expect_err("not http");
        assert_eq!(refused.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn the_embed_player_page_is_served_on_localhost() {
        let t = TestApp::new();
        t.app.manage(PlayerServer::default());
        let url = t
            .block_on(embed_player_open(t.app.state::<PlayerServer>()))
            .expect("open");
        assert!(url.ends_with("/embed.html"), "{url}");
        t.block_on(async { embed_player_close(t.app.state::<PlayerServer>()) })
            .expect("close");
    }
}
