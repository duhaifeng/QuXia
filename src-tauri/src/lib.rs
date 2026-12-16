use quxia_core::enrich;
use quxia_core::library::Library;
use quxia_core::scan::scan_root;
use quxia_core::types::*;
use quxia_core::watch::FolderWatch;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{Manager, State};

struct AppState {
    library: Mutex<Library>,
}

fn map_err(err: quxia_core::Error) -> String {
    err.to_string()
}

#[tauri::command]
fn list_roots(state: State<AppState>) -> Result<Vec<LibraryRoot>, String> {
    state.library.lock().unwrap().roots().map_err(map_err)
}

#[tauri::command]
fn add_root(state: State<AppState>, path: String) -> Result<LibraryRoot, String> {
    state.library.lock().unwrap().add_root(&path).map_err(map_err)
}

#[tauri::command]
fn remove_root(state: State<AppState>, root_id: i64) -> Result<(), String> {
    state
        .library
        .lock()
        .unwrap()
        .remove_root(root_id)
        .map_err(map_err)
}

#[tauri::command]
fn rescan_all(state: State<AppState>) -> Result<usize, String> {
    rescan_library(&state.library)
}

#[tauri::command]
fn folder_tree(state: State<AppState>) -> Result<Vec<FolderNode>, String> {
    state.library.lock().unwrap().folder_tree().map_err(map_err)
}

#[tauri::command]
fn list_albums(state: State<AppState>) -> Result<Vec<NamedCount>, String> {
    state.library.lock().unwrap().albums().map_err(map_err)
}

#[tauri::command]
fn list_artists(state: State<AppState>) -> Result<Vec<NamedCount>, String> {
    state.library.lock().unwrap().artists().map_err(map_err)
}

#[tauri::command]
fn list_playlists(state: State<AppState>) -> Result<Vec<Playlist>, String> {
    state.library.lock().unwrap().playlists().map_err(map_err)
}

#[tauri::command]
fn query_tracks(state: State<AppState>, query: TrackQuery) -> Result<Vec<Track>, String> {
    state
        .library
        .lock()
        .unwrap()
        .query_tracks(&query)
        .map_err(map_err)
}

#[tauri::command]
fn play_tracks(
    state: State<AppState>,
    ids: Vec<i64>,
    start_id: Option<i64>,
) -> Result<PlayerSnapshot, String> {
    state
        .library
        .lock()
        .unwrap()
        .play_tracks(&ids, start_id)
        .map_err(map_err)
}

#[tauri::command]
fn toggle_playback(state: State<AppState>) -> Result<PlayerSnapshot, String> {
    state
        .library
        .lock()
        .unwrap()
        .toggle_playback()
        .map_err(map_err)
}

#[tauri::command]
fn next_track(state: State<AppState>) -> Result<PlayerSnapshot, String> {
    state.library.lock().unwrap().next_track().map_err(map_err)
}

#[tauri::command]
fn prev_track(state: State<AppState>) -> Result<PlayerSnapshot, String> {
    state.library.lock().unwrap().prev_track().map_err(map_err)
}

#[tauri::command]
fn seek(state: State<AppState>, position_ms: u64) -> Result<PlayerSnapshot, String> {
    state
        .library
        .lock()
        .unwrap()
        .seek(position_ms)
        .map_err(map_err)
}

#[tauri::command]
fn set_volume(state: State<AppState>, volume: f32) -> Result<PlayerSnapshot, String> {
    state
        .library
        .lock()
        .unwrap()
        .set_volume(volume)
        .map_err(map_err)
}

#[tauri::command]
fn player_snapshot(state: State<AppState>) -> Result<PlayerSnapshot, String> {
    state
        .library
        .lock()
        .unwrap()
        .player_snapshot()
        .map_err(map_err)
}

#[tauri::command]
fn lyrics_for(state: State<AppState>, track_id: i64) -> Result<LyricsPayload, String> {
    state
        .library
        .lock()
        .unwrap()
        .lyrics_for(track_id)
        .map_err(map_err)
}

#[tauri::command]
async fn enrich_track(state: State<'_, AppState>, track_id: i64) -> Result<Track, String> {
    let track = state
        .library
        .lock()
        .unwrap()
        .track(track_id)
        .map_err(map_err)?
        .ok_or_else(|| "找不到曲目".to_string())?;
    let (need_lyrics, need_meta) = Library::enrich_needs(&track);
    if !need_lyrics && !need_meta {
        return Ok(track);
    }
    let facts = Library::enrich_facts(&track);
    let found = tauri::async_runtime::spawn_blocking(move || {
        enrich::lookup(&facts, need_lyrics, need_meta)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(map_err)?;
    state
        .library
        .lock()
        .unwrap()
        .apply_enrichment(track, found, need_lyrics)
        .map_err(map_err)
}

#[tauri::command]
fn cover_data_url(state: State<AppState>, track_id: i64) -> Result<Option<String>, String> {
    let bytes = state
        .library
        .lock()
        .unwrap()
        .cover_bytes(track_id)
        .map_err(map_err)?;
    Ok(bytes.map(|data| {
        let mime = if data.starts_with(&[0x89, b'P', b'N', b'G']) {
            "image/png"
        } else {
            "image/jpeg"
        };
        format!(
            "data:{mime};base64,{}",
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, data)
        )
    }))
}

#[tauri::command]
fn update_tags(state: State<AppState>, track_id: i64, edit: TagEdit) -> Result<Track, String> {
    state
        .library
        .lock()
        .unwrap()
        .update_tags(track_id, edit)
        .map_err(map_err)
}

#[tauri::command]
fn rename_track(
    state: State<AppState>,
    track_id: i64,
    new_name: Option<String>,
) -> Result<Track, String> {
    state
        .library
        .lock()
        .unwrap()
        .rename_track(track_id, new_name)
        .map_err(map_err)
}

#[tauri::command]
fn move_track(state: State<AppState>, track_id: i64, dest_dir: String) -> Result<Track, String> {
    state
        .library
        .lock()
        .unwrap()
        .move_track(track_id, &dest_dir)
        .map_err(map_err)
}

#[tauri::command]
fn delete_tracks(state: State<AppState>, ids: Vec<i64>, delete_files: bool) -> Result<(), String> {
    state
        .library
        .lock()
        .unwrap()
        .delete_tracks(&ids, delete_files)
        .map_err(map_err)
}

#[tauri::command]
fn create_playlist(state: State<AppState>, name: String) -> Result<Playlist, String> {
    state
        .library
        .lock()
        .unwrap()
        .create_playlist(&name)
        .map_err(map_err)
}

#[tauri::command]
fn rename_playlist(state: State<AppState>, id: i64, name: String) -> Result<(), String> {
    state
        .library
        .lock()
        .unwrap()
        .rename_playlist(id, &name)
        .map_err(map_err)
}

#[tauri::command]
fn delete_playlist(state: State<AppState>, id: i64) -> Result<(), String> {
    state
        .library
        .lock()
        .unwrap()
        .delete_playlist(id)
        .map_err(map_err)
}

#[tauri::command]
fn add_to_playlist(state: State<AppState>, playlist_id: i64, track_ids: Vec<i64>) -> Result<(), String> {
    state
        .library
        .lock()
        .unwrap()
        .add_to_playlist(playlist_id, &track_ids)
        .map_err(map_err)
}

#[tauri::command]
fn get_settings(state: State<AppState>) -> Result<Settings, String> {
    state.library.lock().unwrap().settings().map_err(map_err)
}

#[tauri::command]
fn save_settings(state: State<AppState>, settings: Settings) -> Result<(), String> {
    state
        .library
        .lock()
        .unwrap()
        .save_settings(&settings)
        .map_err(map_err)
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let library = Library::open(Library::default_data_dir()).map_err(|e| e.to_string())?;
            let roots: Vec<String> = library
                .roots()
                .unwrap_or_default()
                .into_iter()
                .map(|r| r.path)
                .collect();
            app.manage(AppState {
                library: Mutex::new(library),
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || watch_loop(handle, roots));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_roots,
            add_root,
            remove_root,
            rescan_all,
            folder_tree,
            list_albums,
            list_artists,
            list_playlists,
            query_tracks,
            play_tracks,
            toggle_playback,
            next_track,
            prev_track,
            seek,
            set_volume,
            player_snapshot,
            lyrics_for,
            enrich_track,
            cover_data_url,
            update_tags,
            rename_track,
            move_track,
            delete_tracks,
            create_playlist,
            rename_playlist,
            delete_playlist,
            add_to_playlist,
            get_settings,
            save_settings
        ])
        .run(tauri::generate_context!())
        .expect("启动 QuXia 失败");
}

fn rescan_library(library: &Mutex<Library>) -> Result<usize, String> {
    let roots = library.lock().unwrap().roots().map_err(map_err)?;
    let mut total = 0;
    for root in roots {
        let tracks = scan_root(Path::new(&root.path)).map_err(map_err)?;
        total += tracks.len();
        library
            .lock()
            .unwrap()
            .apply_root_scan(root.id, &tracks)
            .map_err(map_err)?;
    }
    Ok(total)
}

fn watch_loop(app: tauri::AppHandle, mut roots: Vec<String>) {
    loop {
        if let Some(state) = app.try_state::<AppState>() {
            roots = state
                .library
                .lock()
                .unwrap()
                .roots()
                .unwrap_or_default()
                .into_iter()
                .map(|root| root.path)
                .collect();
        }
        if roots.is_empty() {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        let Ok(watch) = FolderWatch::start(&roots) else {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        let started = roots.clone();
        loop {
            if watch.wait_debounced(Duration::from_secs(2)) {
                if let Some(state) = app.try_state::<AppState>() {
                    let _ = rescan_library(&state.library);
                }
            }
            let current = app
                .try_state::<AppState>()
                .and_then(|state| state.library.lock().ok().and_then(|lib| lib.roots().ok()))
                .unwrap_or_default()
                .into_iter()
                .map(|root| root.path)
                .collect::<Vec<_>>();
            if current != started {
                break;
            }
        }
    }
}
