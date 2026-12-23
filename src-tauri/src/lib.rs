//! Tauri commands of the Android app. Everything that talks to Deezer lives in `deez-core`.

use deez_core::{
    api,
    deezer::{Deezer, Quality},
    media::{self, Media},
};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc};
use tauri::{Manager, State};

struct App {
    deezer: Arc<Deezer>,
    media: Arc<Media>,
    port: u16,
}

type CmdResult<T> = Result<T, String>;

fn err(e: anyhow::Error) -> String {
    e.to_string()
}

/// Who is signed in (`account` is null when nobody is) and where the player finds audio.
#[tauri::command]
async fn status(app: State<'_, App>) -> CmdResult<Value> {
    Ok(json!({
        "account": app.deezer.account().await.map_err(err)?,
        "media_base": format!("http://127.0.0.1:{}/{}", app.port, app.media.token),
    }))
}

#[tauri::command]
async fn sign_in(app: State<'_, App>, arl: String) -> CmdResult<()> {
    app.deezer.sign_in(&arl).await.map_err(err)?;
    app.media.reset();
    Ok(())
}

/// Signs in with the arl of the newest "*.arl" (or "arl.txt") file of the Download
/// folder, where `adb push` puts it, then deletes that file. A second line, when there
/// is one, is the id of the family profile to use.
#[tauri::command]
async fn import_arl(app: State<'_, App>) -> CmdResult<()> {
    let (path, arl) = newest_arl(Path::new("/storage/emulated/0/Download"))?
        .ok_or("No .arl file in the Download folder")?;
    let mut lines = arl.lines().map(str::trim).filter(|l| !l.is_empty());
    app.deezer.sign_in(lines.next().unwrap_or("")).await.map_err(err)?;
    if let Some(profile) = lines.next() {
        // A profile that has left the plan is no reason to refuse the session.
        let _ = app.deezer.switch_profile(profile).await;
    }
    app.media.reset();
    let _ = std::fs::remove_file(path);
    Ok(())
}

fn newest_arl(dir: &Path) -> CmdResult<Option<(std::path::PathBuf, String)>> {
    let denied = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "DeezPortal is not allowed to read files. Allow storage access and try again.".to_string(),
        _ => format!("Cannot read the Download folder: {e}"),
    };
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(denied(e)),
    };
    let newest = entries
        .flatten()
        .filter(|f| {
            let p = f.path();
            p.extension().is_some_and(|x| x == "arl") || p.file_name().is_some_and(|n| n == "arl.txt")
        })
        .filter_map(|f| f.metadata().ok().filter(|m| m.is_file() && m.len() < 4096).map(|m| (m.modified().ok(), f.path())))
        .max_by_key(|(modified, _)| *modified);
    let Some((_, path)) = newest else { return Ok(None) };
    let content = std::fs::read_to_string(&path).map_err(denied)?;
    Ok(Some((path, content.trim().to_string())))
}

#[tauri::command]
fn sign_out(app: State<'_, App>) {
    app.deezer.sign_out();
    app.media.reset();
}

#[tauri::command]
async fn profiles(app: State<'_, App>) -> CmdResult<Value> {
    app.deezer.profiles().await.map_err(err)
}

#[tauri::command]
async fn switch_profile(app: State<'_, App>, id: String) -> CmdResult<()> {
    app.deezer.switch_profile(&id).await.map_err(err)?;
    app.media.reset();
    Ok(())
}

#[tauri::command]
fn set_quality(app: State<'_, App>, quality: Quality) {
    app.deezer.set_quality(quality);
    app.media.reset();
}

#[tauri::command]
async fn library(app: State<'_, App>) -> CmdResult<Value> {
    api::library(&app.deezer).await.map_err(err)
}

#[tauri::command]
async fn favorites(app: State<'_, App>) -> CmdResult<Value> {
    api::favorites(&app.deezer).await.map_err(err)
}

#[tauri::command]
async fn favorite_ids(app: State<'_, App>) -> CmdResult<Value> {
    api::favorite_ids(&app.deezer).await.map_err(err)
}

#[tauri::command]
async fn set_favorite(app: State<'_, App>, id: String, on: bool) -> CmdResult<()> {
    api::set_favorite(&app.deezer, &id, on).await.map_err(err)
}

#[tauri::command]
async fn flow(app: State<'_, App>) -> CmdResult<Value> {
    api::flow(&app.deezer).await.map_err(err)
}

#[tauri::command]
async fn charts(app: State<'_, App>) -> CmdResult<Value> {
    api::charts(&app.deezer).await.map_err(err)
}

#[tauri::command]
async fn playlist(app: State<'_, App>, id: String) -> CmdResult<Value> {
    api::playlist_page(&app.deezer, &id).await.map_err(err)
}

#[tauri::command]
async fn album(app: State<'_, App>, id: String) -> CmdResult<Value> {
    api::album_page(&app.deezer, &id).await.map_err(err)
}

#[tauri::command]
async fn artist(app: State<'_, App>, id: String) -> CmdResult<Value> {
    api::artist_page(&app.deezer, &id).await.map_err(err)
}

#[tauri::command]
async fn search(app: State<'_, App>, query: String) -> CmdResult<Value> {
    api::search(&app.deezer, query.trim()).await.map_err(err)
}

/// Resolves a track before it is played, so that a track Deezer refuses gives a message
/// instead of a silent player. Returns the format that will be played.
#[tauri::command]
async fn prepare(app: State<'_, App>, id: String) -> CmdResult<String> {
    Ok(app.media.plan(&id).await.map_err(err)?.format)
}

/// Reports a finished (or skipped) listen to Deezer.
#[tauri::command]
async fn listened(app: State<'_, App>, id: String, seconds: u64, started: u64) -> CmdResult<()> {
    let format = app.media.plan(&id).await.map(|p| p.format).unwrap_or_else(|_| "MP3_128".into());
    app.deezer.listened(&id, &format, seconds, started).await.map_err(err)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let deezer = Deezer::new(app.path().app_data_dir()?)?;
            let media = Media::new(deezer.clone());
            let (port, listener) = media::bind()?;
            tauri::async_runtime::spawn(media::serve(listener, media.clone()));
            app.manage(App { deezer, media, port });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            status,
            sign_in,
            import_arl,
            sign_out,
            profiles,
            switch_profile,
            set_quality,
            library,
            favorites,
            favorite_ids,
            set_favorite,
            flow,
            charts,
            playlist,
            album,
            artist,
            search,
            prepare,
            listened,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_arl_file_is_found() {
        let dir = std::env::temp_dir().join(format!("deezportal-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(newest_arl(&dir).unwrap().is_none());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        assert!(newest_arl(&dir).unwrap().is_none());
        for (name, age) in [("old.arl", 100), ("arl.txt", 10)] {
            std::fs::write(dir.join(name), format!(" {name}\n")).unwrap();
            let f = std::fs::File::options().write(true).open(dir.join(name)).unwrap();
            f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(age)).unwrap();
        }
        let (path, content) = newest_arl(&dir).unwrap().unwrap();
        assert_eq!(path, dir.join("arl.txt"));
        assert_eq!(content, "arl.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
