//! Loopback HTTP server the webview's <audio> element plays from. A request for a track
//! is answered by downloading the encrypted file from Deezer's CDN and decrypting it on
//! the fly; nothing is written to disk. Range requests (seeking) are passed on, moved
//! back to the start of a 2048-byte chunk because that is where decryption can start.
//! Every URL carries a random per-run token so other local apps cannot use the server.

use crate::{
    crypt::{Stripe, CHUNK},
    deezer::{Deezer, Stream},
};
use anyhow::{bail, Result};
use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use bytes::Bytes;
use futures_util::StreamExt;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

/// How long a resolved CDN address is reused (the player asks several ranges of one
/// track; Deezer's addresses stay valid for much longer than this).
const PLAN_TTL: Duration = Duration::from_secs(10 * 60);
/// Times a broken CDN connection is resumed before the stream is given up.
const RESUMES: u32 = 4;

pub struct Media {
    deezer: Arc<Deezer>,
    pub token: String,
    plans: Mutex<HashMap<String, (Instant, Stream)>>,
}

impl Media {
    pub fn new(deezer: Arc<Deezer>) -> Arc<Self> {
        Arc::new(Self {
            deezer,
            token: uuid::Uuid::new_v4().simple().to_string(),
            plans: Mutex::new(HashMap::new()),
        })
    }

    /// Forget resolved addresses (after a change of quality, profile or account).
    pub fn reset(&self) {
        self.plans.lock().unwrap().clear();
    }

    /// The CDN address of a track, resolved once.
    pub async fn plan(&self, id: &str) -> Result<Stream> {
        {
            let mut plans = self.plans.lock().unwrap();
            plans.retain(|_, (at, _)| at.elapsed() < PLAN_TTL);
            if let Some((_, s)) = plans.get(id) {
                return Ok(s.clone());
            }
        }
        let s = self.deezer.stream(id).await?;
        self.plans.lock().unwrap().insert(id.to_string(), (Instant::now(), s.clone()));
        Ok(s)
    }

    fn forget(&self, id: &str) {
        self.plans.lock().unwrap().remove(id);
    }

    /// Opens the CDN file at `from` (a chunk boundary). Returns the response and the
    /// size of the whole file.
    async fn open(&self, id: &str, from: u64) -> Result<(Stream, reqwest::Response, u64)> {
        for attempt in 0..2 {
            let plan = self.plan(id).await?;
            let resp = self
                .deezer
                .http()
                .get(&plan.url)
                .header(header::RANGE, format!("bytes={from}-"))
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("The track cannot be downloaded: {}", e.without_url()))?;
            let status = resp.status();
            if status == StatusCode::RANGE_NOT_SATISFIABLE {
                bail!("past the end");
            }
            if !status.is_success() {
                // The signed address has expired: resolve a new one, once.
                self.forget(id);
                if attempt == 0 {
                    continue;
                }
                bail!("Deezer's server answered {status}");
            }
            let total = resp
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit('/').next())
                .and_then(|v| v.parse::<u64>().ok())
                .or_else(|| resp.content_length().map(|n| n + if status == StatusCode::PARTIAL_CONTENT { from } else { 0 }));
            let Some(total) = total else { bail!("Deezer's server did not give the size") };
            if status != StatusCode::PARTIAL_CONTENT && from != 0 {
                bail!("Deezer's server ignored the requested position");
            }
            return Ok((plan, resp, total));
        }
        unreachable!()
    }
}

/// "bytes=a-b" or "bytes=a-". Anything else is treated as the whole file.
fn parse_range(h: &HeaderMap) -> Option<(u64, Option<u64>)> {
    let v = h.get(header::RANGE)?.to_str().ok()?.strip_prefix("bytes=")?;
    let (a, b) = v.split_once('-')?;
    let a = a.trim().parse().ok()?;
    let b = b.trim();
    Some((a, if b.is_empty() { None } else { Some(b.parse().ok()?) }))
}

fn content_type(format: &str) -> &'static str {
    if format.starts_with("FLAC") {
        "audio/flac"
    } else {
        "audio/mpeg"
    }
}

async fn track(State(m): State<Arc<Media>>, Path((token, id)): Path<(String, String)>, headers: HeaderMap) -> Response {
    if token != m.token {
        return StatusCode::FORBIDDEN.into_response();
    }
    let range = parse_range(&headers);
    let start = range.map(|r| r.0).unwrap_or(0);
    let aligned = start - start % CHUNK as u64;
    let (plan, upstream, total) = match m.open(&id, aligned).await {
        Ok(x) => x,
        Err(e) if e.to_string() == "past the end" => return StatusCode::RANGE_NOT_SATISFIABLE.into_response(),
        Err(e) => return (StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    };
    if start >= total {
        return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
    }
    let end = range.and_then(|r| r.1).unwrap_or(u64::MAX).min(total - 1);
    if end < start {
        return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
    }
    let length = end - start + 1;

    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(8);
    let media = m.clone();
    let key_id = plan.key_id.clone();
    tokio::spawn(async move {
        let mut stripe = Stripe::new(&key_id, aligned / CHUNK as u64);
        let mut upstream = Some(upstream);
        let mut consumed = aligned; // encrypted bytes read from the CDN so far
        let mut skip = (start - aligned) as usize; // plain bytes before the requested start
        let mut left = length; // plain bytes still owed to the player
        let mut resumes = 0;
        'file: while left > 0 {
            let resp = match upstream.take() {
                Some(r) => r,
                None => match media.open(&id, consumed).await {
                    Ok((_, r, _)) => r,
                    Err(_) if resumes < RESUMES => {
                        resumes += 1;
                        tokio::time::sleep(Duration::from_millis(400 * resumes as u64)).await;
                        continue;
                    }
                    Err(e) => {
                        let _ = tx.send(Err(std::io::Error::other(e.to_string()))).await;
                        return;
                    }
                },
            };
            let mut body = resp.bytes_stream();
            loop {
                let piece = match body.next().await {
                    Some(Ok(p)) => p,
                    // The connection broke: ask again from where it stopped. `consumed` need
                    // not be a chunk boundary, the decryptor keeps the partial chunk.
                    Some(Err(_)) if resumes < RESUMES => {
                        resumes += 1;
                        continue 'file;
                    }
                    Some(Err(e)) => {
                        let _ = tx.send(Err(std::io::Error::other(e.to_string()))).await;
                        return;
                    }
                    None => break 'file,
                };
                consumed += piece.len() as u64;
                let mut plain = stripe.feed(&piece);
                if consumed >= total {
                    plain.extend(stripe.finish());
                }
                if skip > 0 {
                    let n = skip.min(plain.len());
                    plain.drain(..n);
                    skip -= n;
                }
                if plain.len() as u64 > left {
                    plain.truncate(left as usize);
                }
                if plain.is_empty() {
                    continue;
                }
                left -= plain.len() as u64;
                // The player went away (next track, seek): stop downloading.
                if tx.send(Ok(Bytes::from(plain))).await.is_err() {
                    return;
                }
                if left == 0 {
                    return;
                }
            }
        }
    });

    let mut resp = Response::new(Body::from_stream(ReceiverStream::new(rx)));
    *resp.status_mut() = if range.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK };
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type(&plan.format)));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    if range.is_some() {
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")) {
            h.insert(header::CONTENT_RANGE, v);
        }
    }
    resp
}

pub fn bind() -> Result<(u16, std::net::TcpListener)> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    Ok((listener.local_addr()?.port(), listener))
}

pub async fn serve(listener: std::net::TcpListener, media: Arc<Media>) {
    let app = Router::new().route("/{token}/track/{id}", get(track)).with_state(media);
    match tokio::net::TcpListener::from_std(listener) {
        Ok(l) => {
            let _ = axum::serve(l, app).await;
        }
        Err(e) => eprintln!("media server failed: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_parsed() {
        let mut h = HeaderMap::new();
        assert_eq!(parse_range(&h), None);
        h.insert(header::RANGE, HeaderValue::from_static("bytes=100-"));
        assert_eq!(parse_range(&h), Some((100, None)));
        h.insert(header::RANGE, HeaderValue::from_static("bytes=0-1"));
        assert_eq!(parse_range(&h), Some((0, Some(1))));
        h.insert(header::RANGE, HeaderValue::from_static("bytes=-500"));
        assert_eq!(parse_range(&h), None);
    }
}
