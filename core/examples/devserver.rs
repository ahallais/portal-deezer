//! Runs the interface in a desktop browser, for working on `ui/` without the Portal:
//!   cargo run -p deez-core --example devserver -- <state dir> [port]
//! then open http://127.0.0.1:<port>/ at 1920×1080 (or 1080×1920).
//!
//! `window.__TAURI__` is replaced by a shim that posts each command here. Real account,
//! real audio. The state folder holds a session: delete it when done.

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use deez_core::{api, deezer::Deezer, media, media::Media};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc};

const SHIM: &str = r#"
window.__TAURI__ = {
  core: {
    invoke: async (cmd, args) => {
      const r = await fetch("/invoke/" + cmd, { method: "POST", body: JSON.stringify(args || {}) });
      const v = await r.json();
      if (!r.ok) throw v;
      return v;
    },
  },
};
"#;

struct Dev {
    deezer: Arc<Deezer>,
    media: Arc<Media>,
    media_port: u16,
    ui: PathBuf,
}

async fn invoke(State(d): State<Arc<Dev>>, Path(cmd): Path<String>, body: Bytes) -> Response {
    let a: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let dz = &d.deezer;
    let out: anyhow::Result<Value> = async {
        Ok(match cmd.as_str() {
            "status" => json!({
                "account": dz.account().await?,
                "media_base": format!("http://127.0.0.1:{}/{}", d.media_port, d.media.token),
            }),
            "sign_in" => {
                dz.sign_in(&s("arl")).await?;
                d.media.reset();
                Value::Null
            }
            "sign_out" => {
                dz.sign_out();
                d.media.reset();
                Value::Null
            }
            "profiles" => dz.profiles().await?,
            "switch_profile" => {
                dz.switch_profile(&s("id")).await?;
                d.media.reset();
                Value::Null
            }
            "set_quality" => {
                dz.set_quality(serde_json::from_value(a["quality"].clone())?);
                d.media.reset();
                Value::Null
            }
            "library" => api::library(dz).await?,
            "favorites" => api::favorites(dz).await?,
            "favorite_ids" => api::favorite_ids(dz).await?,
            "set_favorite" => {
                api::set_favorite(dz, &s("id"), a["on"].as_bool().unwrap_or(false)).await?;
                Value::Null
            }
            "flow" => api::flow(dz).await?,
            "charts" => api::charts(dz).await?,
            "playlist" => api::playlist_page(dz, &s("id")).await?,
            "album" => api::album_page(dz, &s("id")).await?,
            "artist" => api::artist_page(dz, &s("id")).await?,
            "search" => api::search(dz, s("query").trim()).await?,
            "prepare" => json!(d.media.plan(&s("id")).await?.format),
            // Not sent from the preview: test runs must not count as listens.
            "listened" => {
                println!("listened {} {}s", s("id"), a["seconds"]);
                Value::Null
            }
            other => anyhow::bail!("{other} is not available in the browser preview"),
        })
    }
    .await;
    let (status, v) = match out {
        Ok(v) => (StatusCode::OK, v),
        Err(e) => (StatusCode::BAD_REQUEST, json!(e.to_string())),
    };
    (status, [(header::CONTENT_TYPE, "application/json")], v.to_string()).into_response()
}

async fn file(d: Arc<Dev>, name: String) -> Response {
    if name == "__shim.js" {
        return ([(header::CONTENT_TYPE, "text/javascript")], SHIM).into_response();
    }
    if name.contains("..") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(mut data) = std::fs::read(d.ui.join(&name)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let ctype = match name.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css",
        Some("js") => "text/javascript",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    };
    if name == "index.html" {
        let html = String::from_utf8_lossy(&data)
            .replace("<script src=\"app.js\">", "<script src=\"__shim.js\"></script>\n  <script src=\"app.js\">");
        data = html.into_bytes();
    }
    ([(header::CONTENT_TYPE, ctype), (header::CACHE_CONTROL, "no-store")], data).into_response()
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(a.get(1).expect("usage: devserver <state dir> [port]"));
    let port: u16 = a.get(2).and_then(|p| p.parse().ok()).unwrap_or(1420);
    let deezer = Deezer::new(dir)?;
    let media = Media::new(deezer.clone());
    let (media_port, listener) = media::bind()?;
    tokio::spawn(media::serve(listener, media.clone()));
    let dev = Arc::new(Dev {
        deezer,
        media,
        media_port,
        ui: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ui"),
    });
    let app = Router::new()
        .route("/invoke/{cmd}", post(invoke))
        .route("/", get(|State(d): State<Arc<Dev>>| file(d, "index.html".into())))
        .route("/{*name}", get(|State(d): State<Arc<Dev>>, Path(name): Path<String>| file(d, name)))
        .with_state(dev);
    let l = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("http://127.0.0.1:{port}/");
    axum::serve(l, app).await?;
    Ok(())
}
