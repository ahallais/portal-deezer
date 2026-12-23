//! Deezer's answers reduced to what the interface shows. Pictures are passed as their
//! hash; the interface builds the address for the size it needs.

use crate::deezer::{text, Deezer};
use anyhow::Result;
use serde_json::{json, Value};

/// Longest list fetched in one go (a playlist can hold 2000 tracks).
const MANY: u32 = 2000;

fn track(t: &Value) -> Option<Value> {
    let id = text(&t["SNG_ID"]);
    // Negative ids are the user's own uploaded files: another download path, not handled.
    if id.is_empty() || id.starts_with('-') {
        return None;
    }
    let version = text(&t["VERSION"]);
    let mut title = text(&t["SNG_TITLE"]);
    if !version.is_empty() && !title.contains(&version) {
        title = format!("{title} {version}");
    }
    let artists: Vec<String> = t["ARTISTS"]
        .as_array()
        .map(|a| a.iter().map(|x| text(&x["ART_NAME"])).filter(|n| !n.is_empty()).collect())
        .unwrap_or_default();
    let mut artist = text(&t["ART_NAME"]);
    if artists.len() > 1 && artists.len() <= 4 {
        artist = artists.join(", ");
    }
    Some(json!({
        "id": id,
        "title": title,
        "artist": artist,
        "artist_id": text(&t["ART_ID"]),
        "album": text(&t["ALB_TITLE"]),
        "album_id": text(&t["ALB_ID"]),
        "cover": text(&t["ALB_PICTURE"]),
        "duration": text(&t["DURATION"]).parse::<u64>().unwrap_or(0),
        "explicit": text(&t["EXPLICIT_LYRICS"]) == "1"
            || matches!(t["EXPLICIT_TRACK_CONTENT"]["EXPLICIT_LYRICS_STATUS"].as_u64(), Some(1 | 4)),
        "playable": t["RIGHTS"].as_object().map(|r| !r.is_empty()).unwrap_or(true),
    }))
}

fn tracks(list: &Value) -> Vec<Value> {
    list.as_array().into_iter().flatten().filter_map(track).collect()
}

fn album(a: &Value) -> Option<Value> {
    let id = text(&a["ALB_ID"]);
    if id.is_empty() {
        return None;
    }
    let date = ["ORIGINAL_RELEASE_DATE", "PHYSICAL_RELEASE_DATE", "DIGITAL_RELEASE_DATE"]
        .iter()
        .map(|k| text(&a[*k]))
        .find(|d| d.len() >= 4 && !d.starts_with("0000"))
        .unwrap_or_default();
    Some(json!({
        "id": id,
        "title": text(&a["ALB_TITLE"]),
        "artist": text(&a["ART_NAME"]),
        "artist_id": text(&a["ART_ID"]),
        "cover": text(&a["ALB_PICTURE"]),
        "year": date.get(..4).unwrap_or(""),
    }))
}

fn artist(a: &Value) -> Option<Value> {
    let id = text(&a["ART_ID"]);
    if id.is_empty() {
        return None;
    }
    Some(json!({
        "id": id,
        "name": text(&a["ART_NAME"]),
        "picture": text(&a["ART_PICTURE"]),
        "fans": a["NB_FAN"].as_u64().unwrap_or(0),
    }))
}

fn playlist(p: &Value) -> Option<Value> {
    let id = text(&p["PLAYLIST_ID"]);
    if id.is_empty() {
        return None;
    }
    Some(json!({
        "id": id,
        "title": text(&p["TITLE"]),
        "owner": text(&p["PARENT_USERNAME"]),
        "picture": text(&p["PLAYLIST_PICTURE"]),
        // "cover" for the loved tracks, "playlist" for the others
        "picture_type": Some(text(&p["PICTURE_TYPE"])).filter(|t| !t.is_empty()).unwrap_or_else(|| "playlist".into()),
        "count": text(&p["NB_SONG"]).parse::<u64>().unwrap_or(0),
    }))
}

fn list(v: &Value, f: fn(&Value) -> Option<Value>) -> Vec<Value> {
    v.as_array().into_iter().flatten().filter_map(f).collect()
}

async fn profile_tab(d: &Deezer, user: &str, tab: &str) -> Result<Value> {
    d.gw("deezer.pageProfile", json!({ "user_id": user, "tab": tab, "nb": 200 })).await
}

/// The signed-in profile's library: playlists, albums and artists.
pub async fn library(d: &Deezer) -> Result<Value> {
    let user = d.user_id().await?;
    let (p, al, ar) = tokio::join!(
        profile_tab(d, &user, "playlists"),
        profile_tab(d, &user, "albums"),
        profile_tab(d, &user, "artists"),
    );
    // One failing tab must not hide the others; the first one decides for the session.
    let p = p?;
    let empty = Value::Null;
    let (al, ar) = (al.unwrap_or(empty.clone()), ar.unwrap_or(empty));
    Ok(json!({
        "playlists": list(&p["TAB"]["playlists"]["data"], playlist),
        "albums": list(&al["TAB"]["albums"]["data"], album),
        "artists": list(&ar["TAB"]["artists"]["data"], artist),
    }))
}

/// The loved tracks, newest first.
pub async fn favorites(d: &Deezer) -> Result<Value> {
    let user = d.user_id().await?;
    let r = d.gw("favorite_song.getList", json!({ "user_id": user, "nb": MANY, "start": 0 })).await?;
    let mut data: Vec<&Value> = r["data"].as_array().into_iter().flatten().collect();
    data.sort_by_key(|t| std::cmp::Reverse(t["DATE_ADD"].as_u64().unwrap_or(0)));
    Ok(json!({ "tracks": data.into_iter().filter_map(track).collect::<Vec<_>>() }))
}

/// Ids of the loved tracks, to draw the hearts.
pub async fn favorite_ids(d: &Deezer) -> Result<Value> {
    let r = d.gw("song.getFavoriteIds", json!({ "nb": 10000, "start": 0, "checksum": null })).await?;
    let ids: Vec<String> = r["data"].as_array().into_iter().flatten().map(|t| text(&t["SNG_ID"])).collect();
    Ok(json!(ids))
}

pub async fn set_favorite(d: &Deezer, track_id: &str, on: bool) -> Result<()> {
    let method = if on { "favorite_song.add" } else { "favorite_song.remove" };
    d.gw(method, json!({ "SNG_ID": track_id })).await?;
    Ok(())
}

/// The next batch of the personal, endless Flow.
pub async fn flow(d: &Deezer) -> Result<Value> {
    let user = d.user_id().await?;
    let r = d.gw("radio.getUserRadio", json!({ "user_id": user })).await?;
    let data = if r["data"].is_array() { &r["data"] } else { &r };
    Ok(json!({ "tracks": tracks(data) }))
}

pub async fn playlist_page(d: &Deezer, id: &str) -> Result<Value> {
    let r = d
        .gw(
            "deezer.pagePlaylist",
            json!({ "playlist_id": id, "lang": "en", "nb": MANY, "start": 0, "tab": 0, "tags": true, "header": true }),
        )
        .await?;
    let mut head = playlist(&r["DATA"]).unwrap_or_else(|| json!({ "id": id }));
    head["tracks"] = json!(tracks(&r["SONGS"]["data"]));
    Ok(head)
}

pub async fn album_page(d: &Deezer, id: &str) -> Result<Value> {
    let r = d.gw("deezer.pageAlbum", json!({ "alb_id": id, "lang": "en", "header": true, "tab": 0 })).await?;
    let mut head = album(&r["DATA"]).unwrap_or_else(|| json!({ "id": id }));
    head["label"] = json!(text(&r["DATA"]["LABEL_NAME"]));
    head["tracks"] = json!(tracks(&r["SONGS"]["data"]));
    Ok(head)
}

pub async fn artist_page(d: &Deezer, id: &str) -> Result<Value> {
    let r = d.gw("deezer.pageArtist", json!({ "art_id": id, "lang": "en", "tab": 0 })).await?;
    let mut head = artist(&r["DATA"]).unwrap_or_else(|| json!({ "id": id }));
    head["top"] = json!(tracks(&r["TOP"]["data"]));
    head["albums"] = json!(list(&r["ALBUMS"]["data"], album));
    head["related"] = json!(list(&r["RELATED_ARTISTS"]["data"], artist));
    Ok(head)
}

pub async fn search(d: &Deezer, query: &str) -> Result<Value> {
    let r = d
        .gw(
            "deezer.pageSearch",
            json!({ "query": query, "start": 0, "nb": 40, "suggest": true, "artist_suggest": true, "top_tracks": true }),
        )
        .await?;
    Ok(json!({
        "tracks": tracks(&r["TRACK"]["data"]),
        "albums": list(&r["ALBUM"]["data"], album),
        "artists": list(&r["ARTIST"]["data"], artist),
        "playlists": list(&r["PLAYLIST"]["data"], playlist),
    }))
}

/// The country's most played tracks and playlists (Deezer's public chart).
pub async fn charts(d: &Deezer) -> Result<Value> {
    let v: Value = d
        .http()
        .get("https://api.deezer.com/chart/0?limit=50")
        .send()
        .await?
        .json()
        .await?;
    let hash = |x: &Value| text(&x["md5_image"]);
    let tracks: Vec<Value> = v["tracks"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            json!({
                "id": text(&t["id"]),
                "title": text(&t["title"]),
                "artist": text(&t["artist"]["name"]),
                "artist_id": text(&t["artist"]["id"]),
                "album": text(&t["album"]["title"]),
                "album_id": text(&t["album"]["id"]),
                "cover": hash(&t["album"]),
                "duration": t["duration"].as_u64().unwrap_or(0),
                "explicit": t["explicit_lyrics"].as_bool().unwrap_or(false),
                "playable": true,
            })
        })
        .collect();
    let playlists: Vec<Value> = v["playlists"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            json!({
                "id": text(&p["id"]),
                "title": text(&p["title"]),
                "owner": text(&p["user"]["name"]),
                "picture": hash(p),
                "picture_type": Some(text(&p["picture_type"])).filter(|t| !t.is_empty()).unwrap_or_else(|| "playlist".into()),
                "count": p["nb_tracks"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    let albums: Vec<Value> = v["albums"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            json!({
                "id": text(&a["id"]),
                "title": text(&a["title"]),
                "artist": text(&a["artist"]["name"]),
                "artist_id": text(&a["artist"]["id"]),
                "cover": hash(a),
                "year": "",
            })
        })
        .collect();
    Ok(json!({ "tracks": tracks, "playlists": playlists, "albums": albums }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_are_reduced_and_uploads_skipped() {
        let t = json!({ "SNG_ID": 12, "SNG_TITLE": "Song", "VERSION": "(Live)", "ART_NAME": "A", "ART_ID": "3",
            "ARTISTS": [{ "ART_NAME": "A" }, { "ART_NAME": "B" }], "ALB_TITLE": "Al", "ALB_ID": "9",
            "ALB_PICTURE": "abc", "DURATION": "195", "EXPLICIT_TRACK_CONTENT": { "EXPLICIT_LYRICS_STATUS": 1 } });
        let r = track(&t).unwrap();
        assert_eq!(r["id"], "12");
        assert_eq!(r["title"], "Song (Live)");
        assert_eq!(r["artist"], "A, B");
        assert_eq!(r["duration"], 195);
        assert_eq!(r["explicit"], true);
        assert!(track(&json!({ "SNG_ID": "-2000001", "SNG_TITLE": "mine" })).is_none());
        assert!(track(&json!({})).is_none());
    }

    #[test]
    fn albums_take_the_first_real_date() {
        let a = album(&json!({ "ALB_ID": "1", "ALB_TITLE": "T", "ORIGINAL_RELEASE_DATE": "0000-00-00",
            "PHYSICAL_RELEASE_DATE": "2013-05-17" }))
        .unwrap();
        assert_eq!(a["year"], "2013");
    }
}
