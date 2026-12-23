//! Deezer session and calls. The only credential is the "arl" cookie of a signed-in
//! deezer.com session; it is kept in `session.json` in the app's private folder and sent
//! to Deezer only. The password never passes through this code.

use anyhow::{anyhow, bail, Context, Result};
use reqwest::{header, Client};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, RwLock},
    time::Duration,
};

const GW: &str = "https://www.deezer.com/ajax/gw-light.php";
const MEDIA: &str = "https://media.deezer.com/v1/get_url";
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

/// Error text the interface recognises to show the sign-in screen again.
pub const EXPIRED: &str = "session-expired";
pub const SIGNED_OUT: &str = "signed-out";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// MP3 128 kbit/s
    Normal,
    /// MP3 320 kbit/s
    #[default]
    High,
    /// FLAC
    Lossless,
}

/// What is kept between runs.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Stored {
    arl: String,
    /// Family profile to use ("" = the account owner's).
    #[serde(default)]
    profile: String,
    #[serde(default)]
    quality: Quality,
}

/// One answer of deezer.getUserData.
#[derive(Clone, Default)]
struct Live {
    sid: String,
    api_token: String,
    license: String,
    user_id: String,
    name: String,
    picture: String,
    offer: String,
    loved_playlist: String,
    can_hq: bool,
    can_lossless: bool,
    family: bool,
}

#[derive(Clone, Debug)]
pub struct Stream {
    pub url: String,
    /// "MP3_128", "MP3_320" or "FLAC"
    pub format: String,
    /// The id the decryption key derives from (differs from the requested one when
    /// Deezer substitutes a newer copy of the same song).
    pub key_id: String,
}

pub struct Deezer {
    http: Client,
    file: PathBuf,
    stored: RwLock<Option<Stored>>,
    live: RwLock<Option<Live>>,
    /// One login at a time; the others wait and reuse its result.
    login: tokio::sync::Mutex<()>,
}

/// Deezer sends ids as numbers or strings depending on the call.
pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn gw_error(v: &Value) -> Option<String> {
    match &v["error"] {
        Value::Object(o) if !o.is_empty() => Some(
            o.iter()
                .map(|(k, v)| format!("{k}: {}", v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

impl Deezer {
    pub fn new(dir: PathBuf) -> Result<Arc<Self>> {
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("session.json");
        let stored = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Stored>(&b).ok())
            .filter(|s| !s.arl.is_empty());
        let http = Client::builder()
            .user_agent(UA)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .build()?;
        Ok(Arc::new(Self {
            http,
            file,
            stored: RwLock::new(stored),
            live: RwLock::new(None),
            login: tokio::sync::Mutex::new(()),
        }))
    }

    pub fn http(&self) -> &Client {
        &self.http
    }

    fn save(&self) {
        let Some(s) = self.stored.read().unwrap().clone() else {
            let _ = std::fs::remove_file(&self.file);
            return;
        };
        let tmp = self.file.with_extension("tmp");
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let written = o
            .open(&tmp)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &serde_json::to_vec(&s).unwrap_or_default()));
        if written.is_ok() {
            let _ = std::fs::rename(&tmp, &self.file);
        }
    }

    pub fn has_session(&self) -> bool {
        self.stored.read().unwrap().is_some()
    }

    pub fn quality(&self) -> Quality {
        self.stored.read().unwrap().as_ref().map(|s| s.quality).unwrap_or_default()
    }

    pub fn set_quality(&self, q: Quality) {
        if let Some(s) = self.stored.write().unwrap().as_mut() {
            s.quality = q;
        }
        self.save();
    }

    fn arl(&self) -> Result<String> {
        self.stored.read().unwrap().as_ref().map(|s| s.arl.clone()).ok_or_else(|| anyhow!(SIGNED_OUT))
    }

    fn cookie(arl: &str, sid: &str) -> String {
        if sid.is_empty() {
            format!("arl={arl}")
        } else {
            format!("arl={arl}; sid={sid}")
        }
    }

    async fn call(&self, cookie: &str, api_token: &str, method: &str, body: &Value) -> Result<(Value, Option<String>)> {
        let resp = self
            .http
            .post(GW)
            .query(&[("method", method), ("input", "3"), ("api_version", "1.0"), ("api_token", api_token)])
            .header(header::COOKIE, cookie)
            .json(body)
            .send()
            .await
            .map_err(|e| anyhow!("Deezer cannot be reached: {}", e.without_url()))?;
        let sid = resp
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|c| c.strip_prefix("sid=").map(|r| r.split(';').next().unwrap_or("").to_string()));
        let status = resp.status();
        let v: Value = resp
            .json()
            .await
            .map_err(|_| anyhow!("Deezer answered {status} to {method}"))?;
        Ok((v, sid))
    }

    async fn user_data(&self, arl: &str, sid: &str) -> Result<Live> {
        let (v, new_sid) = self.call(&Self::cookie(arl, sid), "", "deezer.getUserData", &json!({})).await?;
        let r = &v["results"];
        let user = &r["USER"];
        let user_id = text(&user["USER_ID"]);
        let api_token = text(&r["checkForm"]);
        if api_token.is_empty() || user_id.is_empty() || user_id == "0" {
            if let Some(e) = gw_error(&v).filter(|e| !e.contains("AUTH")) {
                bail!("Deezer: {e}");
            }
            bail!(EXPIRED);
        }
        let o = &user["OPTIONS"];
        let flag = |k: &str| o[k].as_bool().unwrap_or(false);
        Ok(Live {
            sid: new_sid.unwrap_or_else(|| sid.to_string()),
            api_token,
            license: text(&o["license_token"]),
            name: Some(text(&user["BLOG_NAME"])).filter(|n| !n.is_empty()).unwrap_or_else(|| text(&user["FIRSTNAME"])),
            picture: text(&user["USER_PICTURE"]),
            offer: text(&r["OFFER_NAME"]),
            loved_playlist: text(&user["LOVEDTRACKS_ID"]),
            can_hq: flag("web_hq") || flag("mobile_hq"),
            can_lossless: flag("web_lossless") || flag("mobile_lossless"),
            family: user["MULTI_ACCOUNT"]["ENABLED"].as_bool().unwrap_or(false),
            user_id,
        })
    }

    /// Opens a session for `arl` and enters `profile` when it is not the owner's.
    /// Returns the session and whether the profile could be entered.
    async fn open(&self, arl: &str, profile: &str) -> Result<(Live, bool)> {
        let live = self.user_data(arl, "").await?;
        if profile.is_empty() || profile == live.user_id {
            return Ok((live, true));
        }
        let Ok(account) = profile.parse::<u64>() else { return Ok((live, false)) };
        let (v, _) = self
            .call(&Self::cookie(arl, &live.sid), &live.api_token, "user.loginMulti", &json!({ "account_id": account }))
            .await?;
        if gw_error(&v).is_some() {
            return Ok((live, false));
        }
        // Same sid, now bound to the chosen profile.
        let switched = self.user_data(arl, &live.sid).await?;
        let ok = switched.user_id == profile;
        Ok((switched, ok))
    }

    async fn relogin(&self, stale_token: Option<&str>) -> Result<Live> {
        let _guard = self.login.lock().await;
        if let Some(l) = self.live.read().unwrap().clone() {
            // Someone else logged in while this call waited for the lock.
            if stale_token != Some(l.api_token.as_str()) {
                return Ok(l);
            }
        }
        let (arl, profile) = {
            let s = self.stored.read().unwrap();
            let s = s.as_ref().ok_or_else(|| anyhow!(SIGNED_OUT))?;
            (s.arl.clone(), s.profile.clone())
        };
        let (live, entered) = self.open(&arl, &profile).await?;
        if !entered {
            // The profile left the family plan: fall back to the owner's.
            if let Some(s) = self.stored.write().unwrap().as_mut() {
                s.profile.clear();
            }
            self.save();
        }
        *self.live.write().unwrap() = Some(live.clone());
        Ok(live)
    }

    async fn session(&self) -> Result<Live> {
        if let Some(l) = self.live.read().unwrap().clone() {
            return Ok(l);
        }
        self.relogin(None).await
    }

    /// Stores a new arl after checking that Deezer accepts it.
    pub async fn sign_in(&self, arl: &str) -> Result<()> {
        let arl = arl.trim().trim_start_matches("arl=").trim();
        if arl.len() < 100 || !arl.bytes().all(|b| b.is_ascii_alphanumeric()) {
            bail!("This is not an arl: it is a long string of letters and digits");
        }
        let _guard = self.login.lock().await;
        let live = self.user_data(arl, "").await.map_err(|e| match e.to_string().as_str() {
            EXPIRED => anyhow!("Deezer refused this arl: it is wrong or has expired"),
            _ => e,
        })?;
        let quality = self.quality();
        *self.stored.write().unwrap() = Some(Stored { arl: arl.to_string(), profile: String::new(), quality });
        *self.live.write().unwrap() = Some(live);
        self.save();
        Ok(())
    }

    pub fn sign_out(&self) {
        *self.stored.write().unwrap() = None;
        *self.live.write().unwrap() = None;
        self.save();
    }

    /// Who is signed in, or null. Never fails for a missing or refused session.
    pub async fn account(&self) -> Result<Value> {
        if !self.has_session() {
            return Ok(Value::Null);
        }
        let l = match self.session().await {
            Ok(l) => l,
            Err(e) if e.to_string() == EXPIRED => {
                // Keep the file: the interface says the session expired and asks again.
                return Ok(json!({ "expired": true }));
            }
            Err(e) => return Err(e),
        };
        Ok(json!({
            "id": l.user_id,
            "name": l.name,
            "picture": l.picture,
            "offer": l.offer,
            "family": l.family,
            "loved_playlist": l.loved_playlist,
            "can_hq": l.can_hq,
            "can_lossless": l.can_lossless,
            "quality": self.quality(),
        }))
    }

    pub async fn user_id(&self) -> Result<String> {
        Ok(self.session().await?.user_id)
    }

    /// One gw-light call; returns its "results". Logs in again once when the token
    /// went stale.
    pub async fn gw(&self, method: &str, body: Value) -> Result<Value> {
        let arl = self.arl()?;
        let mut live = self.session().await?;
        for attempt in 0..2 {
            let (mut v, _) = self.call(&Self::cookie(&arl, &live.sid), &live.api_token, method, &body).await?;
            match gw_error(&v) {
                None => return Ok(v["results"].take()),
                Some(e) if attempt == 0 && (e.contains("TOKEN") || e.contains("AUTH")) => {
                    live = self.relogin(Some(&live.api_token)).await?;
                }
                Some(e) => bail!("Deezer ({method}): {e}"),
            }
        }
        unreachable!()
    }

    // ------------------------------------------------------------- profiles

    /// The profiles of a family plan this session may switch to (empty otherwise).
    pub async fn profiles(&self) -> Result<Value> {
        let live = self.session().await?;
        if !live.family {
            return Ok(json!([]));
        }
        let r = self.gw("deezer.getChildAccounts", json!({})).await?;
        let list: Vec<Value> = r
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["EXTRA_FAMILY"]["IS_LOGGABLE_AS"].as_bool().unwrap_or(false))
            .map(|c| {
                let id = text(&c["USER_ID"]);
                json!({
                    "current": id == live.user_id,
                    "id": id,
                    "name": text(&c["BLOG_NAME"]),
                    "picture": text(&c["USER_PICTURE"]),
                    "kid": c["IS_KID"].as_bool().unwrap_or(false),
                    "owner": text(&c["PARENT_ID"]).is_empty(),
                })
            })
            .collect();
        Ok(Value::Array(list))
    }

    /// Switches to another profile of the family plan and remembers it.
    pub async fn switch_profile(&self, id: &str) -> Result<()> {
        if id.parse::<u64>().is_err() {
            bail!("Bad profile id");
        }
        let _guard = self.login.lock().await;
        let arl = self.arl()?;
        let (live, entered) = self.open(&arl, id).await?;
        if !entered {
            bail!("Deezer did not let this session use that profile");
        }
        if let Some(s) = self.stored.write().unwrap().as_mut() {
            s.profile = id.to_string();
        }
        *self.live.write().unwrap() = Some(live);
        self.save();
        Ok(())
    }

    // --------------------------------------------------------------- stream

    async fn media_url(&self, license: &str, token: &str, formats: &[&str]) -> Result<Result<(String, String), String>> {
        let formats: Vec<Value> = formats.iter().map(|f| json!({ "cipher": "BF_CBC_STRIPE", "format": f })).collect();
        let v: Value = self
            .http
            .post(MEDIA)
            .json(&json!({
                "license_token": license,
                "media": [{ "type": "FULL", "formats": formats }],
                "track_tokens": [token],
            }))
            .send()
            .await
            .map_err(|e| anyhow!("Deezer cannot be reached: {}", e.without_url()))?
            .json()
            .await
            .context("Deezer's media answer cannot be read")?;
        let d = &v["data"][0];
        let m = &d["media"][0];
        if let Some(url) = m["sources"][0]["url"].as_str() {
            return Ok(Ok((url.to_string(), text(&m["format"]))));
        }
        let e = &d["errors"][0];
        let e = if e.is_null() { &v["errors"][0] } else { e };
        Ok(Err(e["message"].as_str().unwrap_or("no stream for this track").to_string()))
    }

    /// Where to download a track from, in the best format the account and the chosen
    /// quality allow.
    pub async fn stream(&self, track_id: &str) -> Result<Stream> {
        if track_id.is_empty() || !track_id.bytes().all(|b| b.is_ascii_digit()) {
            bail!("Bad track id");
        }
        let mut id = track_id.to_string();
        let mut last = String::new();
        // Deezer may name a replacement for a copy it no longer serves; follow it once or twice.
        for _ in 0..3 {
            let song = self.gw("song.getData", json!({ "sng_id": id })).await?;
            let token = text(&song["TRACK_TOKEN"]);
            let fallback = text(&song["FALLBACK"]["SNG_ID"]);
            if !token.is_empty() {
                let mut live = self.session().await?;
                let mut formats = vec!["MP3_128", "MP3_64", "MP3_MISC"];
                let q = self.quality();
                if q != Quality::Normal && live.can_hq {
                    formats.insert(0, "MP3_320");
                }
                if q == Quality::Lossless && live.can_lossless {
                    formats.insert(0, "FLAC");
                }
                for attempt in 0..2 {
                    match self.media_url(&live.license, &token, &formats).await? {
                        Ok((url, format)) => return Ok(Stream { url, format, key_id: id }),
                        Err(e) => last = e,
                    }
                    if attempt == 0 {
                        // The license token rotates; a fresh login gives the current one.
                        live = self.relogin(Some(&live.api_token)).await?;
                    }
                }
            }
            if fallback.is_empty() || fallback == id || !fallback.bytes().all(|b| b.is_ascii_digit()) {
                break;
            }
            id = fallback;
        }
        if last.is_empty() {
            last = "no stream for this track".into();
        }
        bail!("This track cannot be played: {last}")
    }

    /// Tells Deezer that a track was listened to for `seconds`, as its own player does:
    /// this is what feeds the listening history, the recommendations and the artists' pay.
    pub async fn listened(&self, track_id: &str, format: &str, seconds: u64, started: u64) -> Result<()> {
        let Ok(id) = track_id.parse::<u64>() else { bail!("Bad track id") };
        self.gw(
            "log.listen",
            json!({
                "params": {
                    "media": { "id": id.to_string(), "type": "song", "format": format },
                    "type": 0,
                    "stat": { "seek": 0, "pause": 0, "sync": 0 },
                    "lt": seconds,
                    "ctxt": {},
                    "payload": {},
                    "dev": { "v": "10020240101", "t": 0 },
                    "ls": [],
                    "ts_listen": started,
                }
            }),
        )
        .await?;
        Ok(())
    }
}
