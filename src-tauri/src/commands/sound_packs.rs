//! Sound packs and own sounds (#1113, FR-1.27b): the commands behind the Sounds card of
//! Settings → Notifications and its import, replace and manage dialogs. The engine reads and
//! checks every file; the UI only gets the reports.

use mumcord_engine::Engine;
use mumcord_engine::sound_packs::{CustomReport, PackInfo, PackReport};
use tauri::{State, WebviewWindow};

use super::events::NotifyEvent;
use super::file_dialog;
use super::types::ApiResult;

/// File types the pack picker offers.
const PACK_EXTENSIONS: [&str; 2] = ["mcsounds", "zip"];

/// File types the replace dialog offers.
const SOUND_EXTENSIONS: [&str; 5] = ["ogg", "opus", "wav", "mp3", "flac"];

/// The bundled packs, then the imported ones.
#[tauri::command]
pub async fn sound_packs_list(engine: State<'_, Engine>) -> ApiResult<Vec<PackInfo>> {
    Ok(engine.sound_packs().await?)
}

/// "Import sound pack": asks for a pack file and reads it for the import dialog; `null` when
/// the user cancelled. `title` and `filter_name` are the translated picker texts.
#[tauri::command]
pub async fn sound_pack_pick(
    window: WebviewWindow,
    engine: State<'_, Engine>,
    title: String,
    filter_name: String,
) -> ApiResult<Option<PackReport>> {
    let Some(path) =
        file_dialog::pick_file(&window, &title, &filter_name, &PACK_EXTENSIONS).await?
    else {
        return Ok(None);
    };
    Ok(Some(engine.sound_pack_inspect(path).await?))
}

/// ▶ next to a sound in the import dialog.
#[tauri::command]
pub fn sound_pack_preview_pending(engine: State<'_, Engine>, name: String) -> ApiResult<()> {
    engine.sound_pack_preview_pending(&name);
    Ok(())
}

/// "Install" in the import dialog: installs the pack and chooses it. Returns its id.
#[tauri::command]
pub async fn sound_pack_install(engine: State<'_, Engine>) -> ApiResult<String> {
    Ok(engine.sound_pack_install().await?)
}

/// "Remove" in the manage dialog; only for imported packs.
#[tauri::command]
pub async fn sound_pack_remove(engine: State<'_, Engine>, id: String) -> ApiResult<()> {
    Ok(engine.sound_pack_remove(id).await?)
}

/// ▶ on a pack card: the pack's join sound at the notification volume.
#[tauri::command]
pub fn sound_pack_preview(engine: State<'_, Engine>, id: String) -> ApiResult<()> {
    engine.preview_sound_pack(&id);
    Ok(())
}

/// "Replace sound" and "Choose another file": asks for an audio file and reads it for the
/// replace dialog; `null` when the user cancelled.
#[tauri::command]
pub async fn custom_sound_pick(
    window: WebviewWindow,
    engine: State<'_, Engine>,
    title: String,
    filter_name: String,
) -> ApiResult<Option<CustomReport>> {
    let Some(path) =
        file_dialog::pick_file(&window, &title, &filter_name, &SOUND_EXTENSIONS).await?
    else {
        return Ok(None);
    };
    Ok(Some(engine.custom_sound_inspect(path).await?))
}

/// ▶ in the replace dialog, with the volume trim in dB.
#[tauri::command]
pub fn custom_sound_preview(engine: State<'_, Engine>, trim_db: i8) -> ApiResult<()> {
    engine.custom_sound_preview(trim_db);
    Ok(())
}

/// "Use this sound": the picked file becomes the own sound of `event`.
#[tauri::command]
pub async fn custom_sound_save(
    engine: State<'_, Engine>,
    event: NotifyEvent,
    trim_db: i8,
) -> ApiResult<()> {
    Ok(engine.custom_sound_save(event.into(), trim_db).await?)
}

/// "Reset" in a row's ⋯ menu (one event) or "Reset all" in the manage dialog.
#[tauri::command]
pub async fn custom_sound_reset(
    engine: State<'_, Engine>,
    events: Vec<NotifyEvent>,
) -> ApiResult<()> {
    Ok(engine
        .custom_sound_reset(events.into_iter().map(Into::into).collect())
        .await?)
}
