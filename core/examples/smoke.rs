//! Read-only check against the real service:
//!   cargo run -p deez-core --example smoke -- <state dir> [arl file]
//! Signs in with the arl file when the state folder has no session yet, then prints the
//! shape of what the interface would get and checks that a decrypted stream is audio.

use deez_core::{api, deezer::Deezer, media, media::Media};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let d = Deezer::new(PathBuf::from(a.get(1).expect("usage: smoke <state dir> [arl file]")))?;
    if !d.has_session() {
        let arl = std::fs::read_to_string(a.get(2).expect("no session yet: give an arl file"))?;
        d.sign_in(&arl).await?;
    }
    let acc = d.account().await?;
    println!("account: {} ({}), hq {} lossless {}", acc["name"], acc["offer"], acc["can_hq"], acc["can_lossless"]);
    let profiles = d.profiles().await?;
    let names: Vec<String> = profiles.as_array().unwrap().iter().map(|p| format!("{}{}", p["name"].as_str().unwrap_or(""), if p["current"] == true { "*" } else { "" })).collect();
    println!("profiles: {}", names.join(", "));
    if let Some(want) = a.get(3) {
        let p = profiles.as_array().unwrap().iter().find(|p| p["name"].as_str() == Some(want)).expect("no such profile");
        d.switch_profile(p["id"].as_str().unwrap()).await?;
        println!("switched to {}", d.account().await?["name"]);
    }
    let (lib, fav, flow, charts, ids) = tokio::join!(api::library(&d), api::favorites(&d), api::flow(&d), api::charts(&d), api::favorite_ids(&d));
    let (lib, fav, flow, charts, ids) = (lib?, fav?, flow?, charts?, ids?);
    let n = |v: &serde_json::Value| v.as_array().map(|a| a.len()).unwrap_or(0);
    println!("library: {} playlists, {} albums, {} artists", n(&lib["playlists"]), n(&lib["albums"]), n(&lib["artists"]));
    println!("favorites: {} tracks, {} ids; flow: {}; charts: {} tracks {} playlists {} albums", n(&fav["tracks"]), n(&ids), n(&flow["tracks"]), n(&charts["tracks"]), n(&charts["playlists"]), n(&charts["albums"]));
    let first = &fav["tracks"][0];
    println!("first favorite keys: {:?}", first.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()));
    let s = api::search(&d, "daft punk").await?;
    println!("search: {} tracks {} albums {} artists {} playlists", n(&s["tracks"]), n(&s["albums"]), n(&s["artists"]), n(&s["playlists"]));
    let art = api::artist_page(&d, s["artists"][0]["id"].as_str().unwrap()).await?;
    println!("artist {}: {} top, {} albums, {} related", art["name"], n(&art["top"]), n(&art["albums"]), n(&art["related"]));
    let alb = api::album_page(&d, s["albums"][0]["id"].as_str().unwrap()).await?;
    println!("album {} ({}): {} tracks", alb["title"], alb["year"], n(&alb["tracks"]));
    let pl = api::playlist_page(&d, charts["playlists"][0]["id"].as_str().unwrap()).await?;
    println!("playlist {}: {} tracks", pl["title"], n(&pl["tracks"]));

    // The stream, through the same server the app uses.
    let m = Media::new(d.clone());
    let (port, listener) = media::bind()?;
    tokio::spawn(media::serve(listener, m.clone()));
    let id = s["tracks"][0]["id"].as_str().unwrap();
    let url = format!("http://127.0.0.1:{port}/{}/track/{id}", m.token);
    let http = reqwest::Client::new();
    let whole = http.get(&url).send().await?;
    let ctype = whole.headers()["content-type"].to_str()?.to_string();
    let whole = whole.bytes().await?;
    let magic = match &whole[..4] {
        b"fLaC" => "FLAC",
        [b'I', b'D', b'3', _] => "MP3 (ID3)",
        [0xff, b, ..] if b & 0xe0 == 0xe0 => "MP3 (frame)",
        _ => "NOT AUDIO",
    };
    println!("stream: {} bytes, {ctype}, starts as {magic}", whole.len());
    for (from, to) in [(5000usize, 9999usize), (2048, 4095), (whole.len() - 3000, whole.len() - 1), (1, 1)] {
        let part = http.get(&url).header("range", format!("bytes={from}-{to}")).send().await?;
        let (status, cr) = (part.status(), part.headers().get("content-range").map(|v| v.to_str().unwrap().to_string()));
        let part = part.bytes().await?;
        println!("range {from}-{to}: {status} {cr:?} same as whole: {}", part[..] == whole[from..=to]);
    }
    let open = http.get(&url).header("range", format!("bytes={}-", whole.len() - 70000)).send().await?.bytes().await?;
    println!("open range: same as whole: {}", open[..] == whole[whole.len() - 70000..]);
    println!("wrong token: {}", http.get(url.replace(&m.token, "x")).send().await?.status());
    Ok(())
}
