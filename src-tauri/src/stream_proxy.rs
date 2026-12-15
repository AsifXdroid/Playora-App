use std::collections::hash_map::RandomState;
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, Hasher};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use futures::StreamExt;
use reqwest::header::{
    ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, IF_RANGE, RANGE,
};
use reqwest::Client;
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;
use tokio::sync::RwLock;
use url::Url;

const MAX_PROXY_ENTRIES: usize = 128;
static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
struct ProxyEntries {
    map: HashMap<String, StreamEntry>,
    order: VecDeque<String>,
}

impl ProxyEntries {
    fn insert(&mut self, token: String, entry: StreamEntry) {
        if self.map.contains_key(&token) {
            self.order.retain(|t| t != &token);
        }
        while self.map.len() >= MAX_PROXY_ENTRIES {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(token.clone());
        self.map.insert(token, entry);
    }

    fn get_and_touch(&mut self, token: &str) -> Option<StreamEntry> {
        let entry = self.map.get(token).cloned()?;
        self.order.retain(|t| t != token);
        self.order.push_back(token.to_string());
        Some(entry)
    }
}

fn generate_token() -> String {
    let seq = TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(seq);
    let r1 = hasher.finish();
    let mut hasher2 = RandomState::new().build_hasher();
    hasher2.write_u64(r1 ^ seq.rotate_left(17));
    let r2 = hasher2.finish();
    format!("{r1:016x}{r2:016x}")
}

#[derive(Clone)]
pub struct StreamEntry {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub subtitle_url: Option<String>,
}

#[derive(Clone)]
pub struct LocalStreamProxy {
    pub port: u16,
    entries: Arc<RwLock<ProxyEntries>>,
    client: Client,
}

impl LocalStreamProxy {
    pub async fn start() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("Failed to bind local stream proxy: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Failed to get proxy port: {e}"))?
            .port();

        let client = Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .read_timeout(std::time::Duration::from_secs(30))
            .build()
            .unwrap_or_default();

        let proxy = Self {
            port,
            entries: Arc::new(RwLock::new(ProxyEntries::default())),
            client,
        };

        let entries_bg = Arc::clone(&proxy.entries);
        let client_bg = proxy.client.clone();
        let port_bg = proxy.port;
        tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        let _ = stream.set_nodelay(true);
                        let entries = Arc::clone(&entries_bg);
                        let client = client_bg.clone();
                        tokio::spawn(async move {
                            let _ = handle_connection(stream, entries, client, port_bg).await;
                        });
                    }
                    Err(_) => {
                        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                    }
                }
            }
        });

        Ok(proxy)
    }

    pub async fn register(&self, entry: StreamEntry) -> (String, Option<String>) {
        let token = generate_token();
        let has_sub = entry
            .subtitle_url
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());

        let filename = filename_from_url(&entry.url);

        {
            let mut entries = self.entries.write().await;
            entries.insert(token.clone(), entry);
        }

        let stream_url = format!("http://127.0.0.1:{}/p/{}/{}", self.port, token, filename);
        let sub_url = if has_sub {
            Some(format!("http://127.0.0.1:{}/sub/{}.vtt", self.port, token))
        } else {
            None
        };
        (stream_url, sub_url)
    }

    pub fn remux_url(&self, token: &str) -> String {
        format!("http://127.0.0.1:{}/remux/{}/stream.mp4", self.port, token)
    }

    pub fn probe_url(&self, token: &str) -> String {
        format!("http://127.0.0.1:{}/probe/{}.json", self.port, token)
    }

    pub fn sub_track_base_url(&self, token: &str) -> String {
        format!("http://127.0.0.1:{}/sub-track/{}", self.port, token)
    }
}

// Only called from the desktop player path (cfg'd out on Android) —
// gate it so the Android build does not warn about dead code.
#[cfg(not(target_os = "android"))]
pub fn token_from_proxy_url(proxy_url: &str) -> Option<String> {
    let rest = proxy_url.split("/p/").nth(1)?;
    let token = rest.split('/').next()?.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

pub fn is_local_path(target: &str) -> bool {
    let trimmed = target.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("magnet:")
    {
        return false;
    }
    #[cfg(windows)]
    {
        let bytes = trimmed.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            return true;
        }
        if trimmed.starts_with("\\\\") {
            return true;
        }
    }
    trimmed.starts_with('/') || Path::new(trimmed).exists()
}

pub fn filename_from_url(url: &str) -> String {
    if is_local_path(url) {
        if let Some(name) = Path::new(url).file_name().and_then(|s| s.to_str()) {
            let sanitized: String = name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
                .collect();
            if !sanitized.is_empty() {
                return sanitized;
            }
        }
    }
    Url::parse(url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|s| s.last().map(|f| f.to_string()))
        })
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| "video.mp4".to_string())
}

fn infer_mime(url_or_path: &str, upstream_ct: Option<&str>) -> String {
    let clean = url_or_path.split(['?', '#']).next().unwrap_or(url_or_path);
    let lower = clean.to_ascii_lowercase();
    if lower.ends_with(".mpd") {
        return "application/dash+xml".to_string();
    }
    if lower.ends_with(".m3u8") {
        return "application/vnd.apple.mpegurl".to_string();
    }
    if lower.ends_with(".m4s") || lower.ends_with(".mp4") {
        return "video/mp4".to_string();
    }
    if lower.ends_with(".ts") {
        return "video/mp2t".to_string();
    }
    if lower.ends_with(".mkv") {
        return "video/x-matroska".to_string();
    }
    if lower.ends_with(".webm") {
        return "video/webm".to_string();
    }
    if let Some(ct) = upstream_ct {
        if !ct.eq_ignore_ascii_case("application/octet-stream") {
            return ct.to_string();
        }
    }
    "video/mp4".to_string()
}

fn rewrite_proxy_url(raw_uri: &str, base: &Url, base_proxy_prefix: &str) -> String {
    let abs = if raw_uri.starts_with("http://") || raw_uri.starts_with("https://") {
        raw_uri.to_string()
    } else if let Ok(resolved) = base.join(raw_uri) {
        resolved.to_string()
    } else {
        raw_uri.to_string()
    };
    if let Some(rest) = abs.strip_prefix("https://") {
        format!("{base_proxy_prefix}https/{rest}")
    } else if let Some(rest) = abs.strip_prefix("http://") {
        format!("{base_proxy_prefix}http/{rest}")
    } else {
        raw_uri.to_string()
    }
}

fn rewrite_uri_attributes(line: &str, base: &Url, base_proxy_prefix: &str) -> String {
    let mut out = String::with_capacity(line.len() + 32);
    let mut rest = line;
    while let Some(pos) = rest.find("URI=\"") {
        let prefix_end = pos + 5;
        out.push_str(&rest[..prefix_end]);
        let after_quote = &rest[prefix_end..];
        if let Some(end_quote) = after_quote.find('"') {
            let raw_uri = &after_quote[..end_quote];
            out.push_str(&rewrite_proxy_url(raw_uri, base, base_proxy_prefix));
            out.push('"');
            rest = &after_quote[end_quote + 1..];
        } else {
            out.push_str(after_quote);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn rewrite_manifest(body: &str, port: u16, token: &str, upstream_url: &str) -> String {
    let base_proxy_prefix = format!("http://127.0.0.1:{port}/u/{token}/");
    // Rewrite HLS playlists line-by-line (including #EXT-X-KEY / #EXT-X-MAP URI="...");
    // leave MPD XML namespaces untouched because MPD segments resolve relative to /p/<token>/index.mpd.
    let is_hls = upstream_url.to_ascii_lowercase().contains(".m3u8")
        || body
            .trim_start_matches('\u{feff}')
            .trim_start()
            .starts_with("#EXTM3U");
    if is_hls {
        if let Ok(base) = Url::parse(upstream_url) {
            let mut fixed = String::with_capacity(body.len() + 256);
            for line in body.lines() {
                let t = line.trim();
                if !t.is_empty() && !t.starts_with('#') {
                    fixed.push_str(&rewrite_proxy_url(t, &base, &base_proxy_prefix));
                    fixed.push('\n');
                    continue;
                }
                if t.starts_with('#') && t.contains("URI=\"") {
                    fixed.push_str(&rewrite_uri_attributes(line, &base, &base_proxy_prefix));
                    fixed.push('\n');
                    continue;
                }
                fixed.push_str(line);
                fixed.push('\n');
            }
            return fixed;
        }
    }
    body.to_string()
}

fn parse_query(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(k.to_string(), v.to_string());
    }
    map
}

fn parse_byte_range(range_header: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = range_header.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_s.is_empty() {
        total_len - 1
    } else {
        end_s.parse::<u64>().ok()?.min(total_len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn ffmpeg_binary(name: &str) -> String {
    if let Ok(custom) = std::env::var(if name == "ffprobe" {
        "MOVIEBOX_FFPROBE_PATH"
    } else {
        "MOVIEBOX_FFMPEG_PATH"
    }) {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    name.to_string()
}

/// Candidate ffmpeg/ffprobe binaries to try, in order: the bundled
/// one first (MOVIEBOX_FFMPEG_PATH / MOVIEBOX_FFPROBE_PATH), then the
/// plain name so the system copy on PATH is tried. A bundled Ubuntu
/// binary that cannot run on this distro (wrong libs) spawns but
/// never produces output — without the system fallback the player
/// would hang on it forever.
fn ffmpeg_candidates(name: &str) -> Vec<String> {
    let first = ffmpeg_binary(name);
    if first == name {
        vec![first]
    } else {
        vec![first, name.to_string()]
    }
}

/// Library path a bundled ffmpeg/ffprobe needs on Linux: the desktop
/// bundle stages ffmpeg next to mpv (`<resource_dir>/mpv/ffmpeg`) and
/// its shared libs in the sibling `lib/` dir (same staging as mpv).
/// Returns the LD_LIBRARY_PATH value for the child process, or None
/// when the binary is a plain system one (no extra path needed).
/// Windows finds the DLLs beside the exe on its own — no env needed.
#[cfg(not(target_os = "windows"))]
fn ffmpeg_child_lib_path(bin: &str) -> Option<String> {
    let path = Path::new(bin);
    let parent = path.parent()?;
    if parent.file_name().and_then(|n| n.to_str()) != Some("mpv") {
        return None;
    }
    let lib_dir = parent.join("lib");
    if !lib_dir.is_dir() {
        return None;
    }
    let existing = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
    if existing.is_empty() {
        Some(lib_dir.to_string_lossy().into_owned())
    } else {
        Some(format!("{}:{existing}", lib_dir.to_string_lossy()))
    }
}

#[cfg(target_os = "windows")]
fn ffmpeg_child_lib_path(_bin: &str) -> Option<String> {
    None
}

/// Apply the bundled-library path (if any) to an ffmpeg/ffprobe child
/// command, so the bundled binary finds its bundled libav* libs.
fn with_ffmpeg_env(cmd: &mut Command, bin: &str) {
    if let Some(lib_path) = ffmpeg_child_lib_path(bin) {
        cmd.env("LD_LIBRARY_PATH", lib_path);
    }
}

fn format_ffmpeg_headers(headers: &[(String, String)]) -> Option<String> {
    if headers.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (k, v) in headers {
        let clean_k = k.replace(['\r', '\n'], "");
        let clean_v = v.replace(['\r', '\n'], "");
        if !clean_k.is_empty() {
            out.push_str(&format!("{clean_k}: {clean_v}\r\n"));
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

#[derive(Serialize)]
struct ProbedTrack {
    index: usize,
    stream_index: u64,
    lang: Option<String>,
    title: Option<String>,
    codec: Option<String>,
    channels: Option<i64>,
    text_supported: bool,
}

#[derive(Serialize)]
struct ProbeResponse {
    ffmpeg_available: bool,
    duration_seconds: f64,
    video_codec: Option<String>,
    audio_tracks: Vec<ProbedTrack>,
    subtitle_tracks: Vec<ProbedTrack>,
}

fn parse_ffprobe_json(raw: &str) -> Option<ProbeResponse> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let mut duration_seconds = val
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| d.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(0.0);

    let mut video_codec: Option<String> = None;
    let mut audio_tracks: Vec<ProbedTrack> = Vec::new();
    let mut subtitle_tracks: Vec<ProbedTrack> = Vec::new();

    if let Some(streams) = val.get("streams").and_then(|s| s.as_array()) {
        let mut a_idx = 0usize;
        let mut s_idx = 0usize;
        for st in streams {
            let codec_type = st.get("codec_type").and_then(|v| v.as_str()).unwrap_or("");
            let codec = st
                .get("codec_name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let stream_index = st.get("index").and_then(|v| v.as_u64()).unwrap_or(0);
            let tags = st.get("tags");
            let lang = tags
                .and_then(|t| t.get("language").or_else(|| t.get("LANGUAGE")))
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s != "und");
            let title = tags
                .and_then(|t| t.get("title").or_else(|| t.get("TITLE")))
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());

            if duration_seconds <= 0.0 {
                if let Some(d) = st
                    .get("duration")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|d| d.is_finite() && *d > 0.0)
                {
                    duration_seconds = d;
                }
            }

            match codec_type {
                "video" => {
                    if video_codec.is_none() {
                        video_codec = codec;
                    }
                }
                "audio" => {
                    let channels = st.get("channels").and_then(|v| v.as_i64());
                    audio_tracks.push(ProbedTrack {
                        index: a_idx,
                        stream_index,
                        lang,
                        title,
                        codec,
                        channels,
                        text_supported: true,
                    });
                    a_idx += 1;
                }
                "subtitle" => {
                    let is_image_sub = matches!(
                        codec.as_deref(),
                        Some("hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub")
                    );
                    subtitle_tracks.push(ProbedTrack {
                        index: s_idx,
                        stream_index,
                        lang,
                        title,
                        codec,
                        channels: None,
                        text_supported: !is_image_sub,
                    });
                    s_idx += 1;
                }
                _ => {}
            }
        }
    }

    Some(ProbeResponse {
        ffmpeg_available: true,
        duration_seconds,
        video_codec,
        audio_tracks,
        subtitle_tracks,
    })
}

async fn write_http_chunk(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    data: &[u8],
) -> std::io::Result<()> {
    if data.is_empty() {
        return Ok(());
    }
    let header = format!("{:x}\r\n", data.len());
    writer.write_all(header.as_bytes()).await?;
    writer.write_all(data).await?;
    writer.write_all(b"\r\n").await
}

async fn serve_local_file(
    path: &str,
    method: &str,
    req_headers: &[(String, String)],
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let Ok(mut file) = tokio::fs::File::open(path).await else {
        writer
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nAccess-Control-Allow-Origin: *\r\n\r\n")
            .await?;
        return Ok(());
    };
    let meta = file.metadata().await?;
    let total_len = meta.len();
    let content_type = infer_mime(path, None);

    let range_hdr = req_headers
        .iter()
        .find(|(k, _)| k == "range")
        .map(|(_, v)| v.as_str());

    if let Some(rh) = range_hdr {
        let Some((start, end)) = parse_byte_range(rh, total_len) else {
            let resp = format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_len}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n"
            );
            writer.write_all(resp.as_bytes()).await?;
            return Ok(());
        };
        let chunk_len = end - start + 1;
        let header = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total_len}\r\nContent-Length: {chunk_len}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\nConnection: close\r\n\r\n"
        );
        writer.write_all(header.as_bytes()).await?;
        if method == "HEAD" {
            return Ok(());
        }
        file.seek(std::io::SeekFrom::Start(start)).await?;
        let mut remaining = chunk_len;
        let mut buf = vec![0u8; 64 * 1024];
        while remaining > 0 {
            let to_read = buf.len().min(remaining as usize);
            let n = file.read(&mut buf[..to_read]).await?;
            if n == 0 {
                break;
            }
            if writer.write_all(&buf[..n]).await.is_err() {
                break;
            }
            remaining -= n as u64;
        }
        return Ok(());
    }

    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Length: {total_len}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\nConnection: close\r\n\r\n"
    );
    writer.write_all(header.as_bytes()).await?;
    if method == "HEAD" {
        return Ok(());
    }
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        if writer.write_all(&buf[..n]).await.is_err() {
            break;
        }
    }
    Ok(())
}

async fn handle_connection(
    stream: TcpStream,
    entries: Arc<RwLock<ProxyEntries>>,
    client: Client,
    port: u16,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (reader, mut writer) = stream.into_split();
    let mut buf_reader = BufReader::new(reader);

    let mut request_line = String::new();
    if buf_reader.read_line(&mut request_line).await? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return Ok(());
    }
    let method = parts[0];
    let raw_target = parts[1];
    let (path_only, query_str) = raw_target.split_once('?').unwrap_or((raw_target, ""));
    let query = parse_query(query_str);

    let mut req_headers: Vec<(String, String)> = Vec::new();
    loop {
        let mut line = String::new();
        let n = buf_reader.read_line(&mut line).await?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            req_headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }

    if method == "OPTIONS" {
        let resp = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, HEAD, OPTIONS\r\nAccess-Control-Allow-Headers: Range, If-Range\r\nConnection: close\r\n\r\n";
        writer.write_all(resp.as_bytes()).await?;
        return Ok(());
    }

    // 1. Subtitles (.srt/.ass -> WebVTT), remote or local
    if let Some(token) = path_only
        .strip_prefix("/sub/")
        .and_then(|s| s.strip_suffix(".vtt"))
    {
        let entry = entries.write().await.get_and_touch(token);
        let Some(entry) = entry else {
            writer
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                .await?;
            return Ok(());
        };
        let Some(sub_url) = entry.subtitle_url else {
            writer
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                .await?;
            return Ok(());
        };

        let text = if is_local_path(&sub_url) {
            tokio::fs::read_to_string(&sub_url)
                .await
                .unwrap_or_default()
        } else {
            let mut req = client.get(&sub_url);
            for (k, v) in &entry.headers {
                req = req.header(k.as_str(), v.as_str());
            }
            let upstream = req.send().await?;
            upstream.text().await.unwrap_or_default()
        };
        let vtt = convert_to_vtt(&text);
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/vtt; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
            vtt.len()
        );
        writer.write_all(header.as_bytes()).await?;
        writer.write_all(vtt.as_bytes()).await?;
        return Ok(());
    }

    // 2. Media probe (/probe/<token>.json) via ffprobe
    if let Some(token) = path_only
        .strip_prefix("/probe/")
        .and_then(|s| s.strip_suffix(".json"))
    {
        let entry = entries.write().await.get_and_touch(token);
        let Some(entry) = entry else {
            writer
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                .await?;
            return Ok(());
        };

        // Try the bundled ffprobe first, then the system one on PATH:
        // a bundled binary that cannot run on this distro fails (or
        // hangs until the 12 s cap) while the system copy works fine.
        let mut resp_json = ProbeResponse {
            ffmpeg_available: false,
            duration_seconds: 0.0,
            video_codec: None,
            audio_tracks: Vec::new(),
            subtitle_tracks: Vec::new(),
        };
        for ffprobe_bin in ffmpeg_candidates("ffprobe") {
            let mut cmd = Command::new(&ffprobe_bin);
            with_ffmpeg_env(&mut cmd, &ffprobe_bin);
            cmd.args(["-v", "quiet", "-print_format", "json", "-show_format", "-show_streams"]);
            if !is_local_path(&entry.url) {
                if let Some(hdrs) = format_ffmpeg_headers(&entry.headers) {
                    cmd.arg("-headers").arg(hdrs);
                }
            }
            cmd.arg(&entry.url);
            cmd.stdout(Stdio::piped()).stderr(Stdio::null());

            match tokio::time::timeout(
                std::time::Duration::from_secs(12),
                cmd.output(),
            )
            .await
            {
                Ok(Ok(out)) if out.status.success() => {
                    let raw = String::from_utf8_lossy(&out.stdout);
                    resp_json = parse_ffprobe_json(&raw).unwrap_or(ProbeResponse {
                        ffmpeg_available: true,
                        duration_seconds: 0.0,
                        video_codec: None,
                        audio_tracks: Vec::new(),
                        subtitle_tracks: Vec::new(),
                    });
                    break;
                }
                Ok(Ok(_)) => {
                    // Ran but errored on this media: keep the old
                    // "available, no tracks" answer unless the system
                    // copy does better.
                    resp_json = ProbeResponse {
                        ffmpeg_available: true,
                        duration_seconds: 0.0,
                        video_codec: None,
                        audio_tracks: Vec::new(),
                        subtitle_tracks: Vec::new(),
                    };
                }
                _ => {
                    // Spawn failed or timed out (broken bundled
                    // binary): try the next candidate before giving up.
                    resp_json = ProbeResponse {
                        ffmpeg_available: false,
                        duration_seconds: 0.0,
                        video_codec: None,
                        audio_tracks: Vec::new(),
                        subtitle_tracks: Vec::new(),
                    };
                }
            }
        }
        let body = serde_json::to_string(&resp_json)?;
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
            body.len()
        );
        writer.write_all(header.as_bytes()).await?;
        writer.write_all(body.as_bytes()).await?;
        return Ok(());
    }

    // 3. Embedded subtitle track extraction (/sub-track/<token>/<idx>.vtt)
    if let Some(rest) = path_only.strip_prefix("/sub-track/") {
        if let Some((token, sub_file)) = rest.split_once('/') {
            if let Some(idx_str) = sub_file.strip_suffix(".vtt") {
                let sub_idx: usize = idx_str.parse().unwrap_or(0);
                let entry = entries.write().await.get_and_touch(token);
                let Some(entry) = entry else {
                    writer
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                        .await?;
                    return Ok(());
                };
                // Bundled ffmpeg first, system copy on PATH as fallback
                // (same broken-bundled-binary case as probe/remux).
                let mut vtt = String::from("WEBVTT\n\n");
                for ffmpeg_bin in ffmpeg_candidates("ffmpeg") {
                    let mut cmd = Command::new(&ffmpeg_bin);
                    with_ffmpeg_env(&mut cmd, &ffmpeg_bin);
                    cmd.args(["-v", "error"]);
                    if !is_local_path(&entry.url) {
                        if let Some(hdrs) = format_ffmpeg_headers(&entry.headers) {
                            cmd.arg("-headers").arg(hdrs);
                        }
                    }
                    cmd.arg("-i").arg(&entry.url);
                    cmd.args(["-map", &format!("0:s:{sub_idx}"), "-f", "webvtt", "pipe:1"]);
                    cmd.stdout(Stdio::piped()).stderr(Stdio::null());

                    match tokio::time::timeout(
                        std::time::Duration::from_secs(30),
                        cmd.output(),
                    )
                    .await
                    {
                        Ok(Ok(out)) if out.status.success() => {
                            vtt = String::from_utf8_lossy(&out.stdout).into_owned();
                            break;
                        }
                        _ => {}
                    }
                }
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/vtt; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
                    vtt.len()
                );
                writer.write_all(header.as_bytes()).await?;
                writer.write_all(vtt.as_bytes()).await?;
                return Ok(());
            }
        }
    }

    // 4. On-the-fly ffmpeg remux / audio-transcode (/remux/<token>/stream.mp4)
    if let Some(rest) = path_only.strip_prefix("/remux/") {
        if let Some((token, _)) = rest.split_once('/') {
            let entry = entries.write().await.get_and_touch(token);
            let Some(entry) = entry else {
                writer
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                    .await?;
                return Ok(());
            };
            if method == "HEAD" {
                let header = "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n";
                writer.write_all(header.as_bytes()).await?;
                return Ok(());
            }

            let start_secs: f64 = query
                .get("t")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0);
            let audio_idx: usize = query
                .get("a")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            let transcode_video = query.get("v").is_some_and(|v| v == "h264");
            // Audio codec of the selected track, from the player's probe
            // result (e.g. "aac", "ac3", "dts"). AAC is copied as-is —
            // no re-encode, no channel loss, no CPU. Anything else is
            // re-encoded to AAC but keeps the source channel layout
            // (5.1 stays 5.1); the old code forced stereo and never said so.
            let audio_codec = query.get("ac").map(|s| s.as_str()).unwrap_or("");
            let copy_audio = audio_codec.eq_ignore_ascii_case("aac");

            // Build the ffmpeg command for one candidate binary — the
            // same args every time, only the binary path changes.
            let build_cmd = |bin: &str| {
                let mut cmd = Command::new(bin);
                with_ffmpeg_env(&mut cmd, bin);
                cmd.kill_on_drop(true);
                cmd.args(["-v", "error"]);
                if start_secs > 0.05 {
                    cmd.args(["-ss", &format!("{start_secs:.3}")]);
                }
                if !is_local_path(&entry.url) {
                    if let Some(hdrs) = format_ffmpeg_headers(&entry.headers) {
                        cmd.arg("-headers").arg(hdrs);
                    }
                }
                cmd.arg("-i").arg(&entry.url);
                cmd.args([
                    "-map",
                    "0:v:0",
                    "-map",
                    &format!("0:a:{audio_idx}?"),
                    "-sn",
                ]);
                if transcode_video {
                    cmd.args([
                        "-c:v",
                        "libx264",
                        "-preset",
                        "veryfast",
                        "-crf",
                        "22",
                        "-pix_fmt",
                        "yuv420p",
                    ]);
                } else {
                    cmd.args(["-c:v", "copy"]);
                }
                if copy_audio {
                    cmd.args(["-c:a", "copy"]);
                } else {
                    cmd.args(["-c:a", "aac", "-b:a", "192k"]);
                }
                cmd.args([
                    "-movflags",
                    "frag_keyframe+empty_moov+default_base_moof",
                    "-reset_timestamps",
                    "1",
                    "-f",
                    "mp4",
                    "pipe:1",
                ]);
                cmd.stdout(Stdio::piped()).stderr(Stdio::null());
                cmd
            };

            // Spawn a candidate and wait for its first bytes BEFORE
            // answering 200: a bundled ffmpeg that cannot run on this
            // distro spawns but never emits anything, and an open 200
            // response with zero bytes leaves the <video> element
            // holding forever — no error event, buffering forever.
            // Candidates: bundled first, then the system copy on PATH.
            // No output for 15 s means the candidate is unusable.
            let mut ready: Option<(
                tokio::process::Child,
                tokio::process::ChildStdout,
                Vec<u8>,
                usize,
            )> = None;
            for bin in ffmpeg_candidates("ffmpeg") {
                let mut cmd = build_cmd(&bin);
                let Ok(mut child) = cmd.spawn() else {
                    continue;
                };
                let Some(mut stdout) = child.stdout.take() else {
                    let _ = child.kill().await;
                    continue;
                };
                let mut first = vec![0u8; 32 * 1024];
                match tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    stdout.read(&mut first),
                )
                .await
                {
                    Ok(Ok(n)) if n > 0 => {
                        ready = Some((child, stdout, first, n));
                        break;
                    }
                    _ => {
                        let _ = child.kill().await;
                        let _ = tokio::time::timeout(
                            std::time::Duration::from_secs(2),
                            child.wait(),
                        )
                        .await;
                    }
                }
            }
            let Some((mut child, mut stdout, first_buf, first_len)) = ready else {
                // No ffmpeg at all, or every candidate spawned but
                // produced nothing. Never fail silently: the body says
                // so in plain words, and the player shows the same
                // message from the probe result instead of a bare spinner.
                let body = b"{\"error\":\"ffmpeg_missing\",\"message\":\"FFmpeg is not installed on this computer, so this video format cannot be played in the built-in player. Install FFmpeg, or open it in MPV.\"}";
                let header = format!(
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                writer.write_all(header.as_bytes()).await?;
                writer.write_all(body).await?;
                return Ok(());
            };

            let header = "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nTransfer-Encoding: chunked\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n";
            if writer.write_all(header.as_bytes()).await.is_err() {
                let _ = child.kill().await;
                return Ok(());
            }
            // The first chunk is already in hand — send it, then stream
            // the rest. A read that stalls for 15 s mid-stream means
            // ffmpeg is stuck: kill it and close the connection so the
            // player errors (and the 30 s watchdog shows a message)
            // instead of spinning on a dead stream forever.
            if write_http_chunk(&mut writer, &first_buf[..first_len])
                .await
                .is_err()
            {
                let _ = child.kill().await;
                return Ok(());
            }

            let mut buf = vec![0u8; 32 * 1024];
            loop {
                match tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    stdout.read(&mut buf),
                )
                .await
                {
                    Ok(Ok(0)) => {
                        let _ = writer.write_all(b"0\r\n\r\n").await;
                        break;
                    }
                    Ok(Ok(n)) => {
                        if write_http_chunk(&mut writer, &buf[..n]).await.is_err() {
                            let _ = child.kill().await;
                            break;
                        }
                    }
                    Ok(Err(_)) => {
                        let _ = child.kill().await;
                        break;
                    }
                    Err(_) => {
                        let _ = child.kill().await;
                        break;
                    }
                }
            }
            // Bounded wait: a stuck child must not hang the handler.
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await;
            let _ = child.kill().await;
            return Ok(());
        }
    }

    // 5. Resolve /p/<token>/<subpath?query> or /u/<token>/<scheme>/<rest?query>
    let resolved: Option<(String, StreamEntry)> = if let Some(rest) = raw_target.strip_prefix("/p/")
    {
        if let Some((token, rel_path)) = rest.split_once('/') {
            let entry = entries.write().await.get_and_touch(token);
            entry.and_then(|e| {
                if is_local_path(&e.url) {
                    return Some((token.to_string(), e));
                }
                let base = Url::parse(&e.url).ok()?;
                let base_name = base.path_segments().and_then(|s| s.last()).unwrap_or("");
                let target_url = if rel_path.split('?').next().unwrap_or("") == base_name
                    && !rel_path.contains('/')
                {
                    e.url.clone()
                } else {
                    base.join(rel_path).ok()?.to_string()
                };
                Some((
                    token.to_string(),
                    StreamEntry {
                        url: target_url,
                        ..e
                    },
                ))
            })
        } else {
            None
        }
    } else if let Some(rest) = raw_target.strip_prefix("/u/") {
        if let Some((token, after_tok)) = rest.split_once('/') {
            let entry = entries.write().await.get_and_touch(token);
            entry.and_then(|e| {
                let target_url = if let Some(u) = after_tok.strip_prefix("https/") {
                    format!("https://{u}")
                } else if let Some(u) = after_tok.strip_prefix("http/") {
                    format!("http://{u}")
                } else {
                    return None;
                };
                Some((
                    token.to_string(),
                    StreamEntry {
                        url: target_url,
                        ..e
                    },
                ))
            })
        } else {
            None
        }
    } else {
        None
    };

    let Some((token, entry)) = resolved else {
        writer
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
            .await?;
        return Ok(());
    };

    // Local filesystem file: serve directly with full Range support
    if is_local_path(&entry.url) {
        return serve_local_file(&entry.url, method, &req_headers, &mut writer).await;
    }

    let mut req = if method == "HEAD" {
        client.head(&entry.url)
    } else {
        client.get(&entry.url)
    };
    for (k, v) in &entry.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    for (k, v) in &req_headers {
        if k == "range" {
            req = req.header(RANGE, v.as_str());
        } else if k == "if-range" {
            req = req.header(IF_RANGE, v.as_str());
        }
    }

    let upstream = req.send().await?;
    let status = upstream.status();
    let reason = status.canonical_reason().unwrap_or("OK");
    let upstream_ct = upstream
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let content_type = infer_mime(&entry.url, upstream_ct.as_deref());

    let is_manifest = content_type.contains("dash+xml") || content_type.contains("mpegurl");
    if is_manifest && method != "HEAD" {
        let raw_text = upstream.text().await.unwrap_or_default();
        let rewritten = rewrite_manifest(&raw_text, port, &token, &entry.url);
        let header_str = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
            status.as_u16(),
            reason,
            content_type,
            rewritten.len()
        );
        writer.write_all(header_str.as_bytes()).await?;
        writer.write_all(rewritten.as_bytes()).await?;
        return Ok(());
    }

    let content_len = upstream
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let content_range = upstream
        .headers()
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let accept_ranges = upstream
        .headers()
        .get(ACCEPT_RANGES)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("bytes")
        .to_string();

    let mut header_str = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nAccept-Ranges: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\nConnection: close\r\n",
        status.as_u16(),
        reason,
        content_type,
        accept_ranges
    );
    if let Some(len) = content_len {
        header_str.push_str(&format!("Content-Length: {len}\r\n"));
    }
    if let Some(cr) = content_range {
        header_str.push_str(&format!("Content-Range: {cr}\r\n"));
    }
    header_str.push_str("\r\n");

    writer.write_all(header_str.as_bytes()).await?;
    if method == "HEAD" {
        return Ok(());
    }

    let mut stream = upstream.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        if writer.write_all(&bytes).await.is_err() {
            break;
        }
    }
    Ok(())
}

fn ass_time_to_vtt(ts: &str) -> String {
    // ASS timestamps look like H:MM:SS.cc -> 0H:MM:SS.cc0
    let t = ts.trim();
    let mut parts = t.splitn(3, ':');
    let h = parts.next().unwrap_or("0").parse::<u32>().unwrap_or(0);
    let m = parts.next().unwrap_or("00");
    let sec_cs = parts.next().unwrap_or("00.00");
    let (s, cs) = sec_cs.split_once('.').unwrap_or((sec_cs, "00"));
    format!("{h:02}:{m:0>2}:{s:0>2}.{cs:0<3}")
}

fn strip_ass_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            in_tag = true;
            continue;
        }
        if c == '}' && in_tag {
            in_tag = false;
            continue;
        }
        if in_tag {
            continue;
        }
        if c == '\\' {
            match chars.peek().copied() {
                Some('N') | Some('n') => {
                    chars.next();
                    out.push('\n');
                    continue;
                }
                Some('h') => {
                    chars.next();
                    out.push(' ');
                    continue;
                }
                _ => {}
            }
        }
        out.push(c);
    }
    out
}

fn convert_to_vtt(raw: &str) -> String {
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.starts_with("WEBVTT") {
        return trimmed.to_string();
    }
    if trimmed.contains("[Script Info]")
        || trimmed
            .lines()
            .any(|l| l.trim_start().starts_with("Dialogue:"))
    {
        let mut out = String::from("WEBVTT\n\n");
        for line in trimmed.lines() {
            let l = line.trim();
            if let Some(rest) = l.strip_prefix("Dialogue:") {
                let fields: Vec<&str> = rest.splitn(10, ',').collect();
                if fields.len() == 10 {
                    let start = ass_time_to_vtt(fields[1]);
                    let end = ass_time_to_vtt(fields[2]);
                    let body = strip_ass_tags(fields[9]).trim().to_string();
                    if !body.is_empty() {
                        out.push_str(&format!("{start} --> {end}\n{body}\n\n"));
                    }
                }
            }
        }
        return out;
    }
    let mut out = String::from("WEBVTT\n\n");
    for line in trimmed.lines() {
        let l = line.trim_end_matches('\r');
        if l.contains("-->") {
            out.push_str(&l.replace(',', "."));
        } else {
            out.push_str(l);
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_entries_evicts_oldest_without_clearing_active() {
        let mut entries = ProxyEntries::default();
        for i in 0..40 {
            entries.insert(
                format!("tok-{i}"),
                StreamEntry {
                    url: format!("https://example.com/{i}.mp4"),
                    headers: vec![],
                    subtitle_url: None,
                },
            );
        }
        // >24 entries must all survive (previously wiped at 25).
        assert!(entries.get_and_touch("tok-0").is_some());
        assert!(entries.get_and_touch("tok-39").is_some());

        // Touch tok-1 before exceeding MAX_PROXY_ENTRIES so tok-2 is evicted before tok-1.
        assert!(entries.get_and_touch("tok-1").is_some());
        for i in 40..(MAX_PROXY_ENTRIES + 2) {
            entries.insert(
                format!("tok-{i}"),
                StreamEntry {
                    url: format!("https://example.com/{i}.mp4"),
                    headers: vec![],
                    subtitle_url: None,
                },
            );
        }
        assert!(entries.get_and_touch("tok-1").is_some());
        assert!(entries.get_and_touch("tok-2").is_none());
    }

    #[test]
    fn rewrite_manifest_rewrites_keys_maps_and_extensionless_hls() {
        let m3u8 = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"keys/enc.key\"\n#EXT-X-MAP:URI=\"https://cdn.example.com/init.mp4\"\nseg1.ts\n";
        let out = rewrite_manifest(
            m3u8,
            8080,
            "abc",
            "https://origin.example.com/stream/playlist?sig=123",
        );
        assert!(out.contains(
            "URI=\"http://127.0.0.1:8080/u/abc/https/origin.example.com/stream/keys/enc.key\""
        ));
        assert!(out.contains("URI=\"http://127.0.0.1:8080/u/abc/https/cdn.example.com/init.mp4\""));
        assert!(out.contains("http://127.0.0.1:8080/u/abc/https/origin.example.com/stream/seg1.ts"));
    }

    #[test]
    fn convert_to_vtt_handles_ass_dialogue() {
        let ass = "[Script Info]\nTitle: Test\n[Events]\nDialogue: 0,0:00:01.50,0:00:03.25,Default,,0,0,0,,{\\i1}Hello\\Nworld\n";
        let vtt = convert_to_vtt(ass);
        assert!(vtt.starts_with("WEBVTT"));
        assert!(vtt.contains("00:00:01.500 --> 00:00:03.250"));
        assert!(vtt.contains("Hello\nworld"));
        assert!(!vtt.contains("\\i1"));
    }

    #[test]
    fn parse_byte_range_handles_standard_and_suffix() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_byte_range("bytes=-250", 1000), Some((750, 999)));
        assert_eq!(parse_byte_range("bytes=1000-", 1000), None);
    }

    #[test]
    fn parse_ffprobe_json_extracts_tracks_and_duration() {
        let sample = r#"{
            "format": { "duration": "123.45" },
            "streams": [
                { "index": 0, "codec_type": "video", "codec_name": "hevc" },
                { "index": 1, "codec_type": "audio", "codec_name": "ac3", "channels": 6, "tags": { "language": "hin", "title": "Hindi" } },
                { "index": 2, "codec_type": "subtitle", "codec_name": "subrip", "tags": { "language": "eng", "title": "English" } }
            ]
        }"#;
        let probed = parse_ffprobe_json(sample).expect("probe parsed");
        assert!((probed.duration_seconds - 123.45).abs() < 0.01);
        assert_eq!(probed.video_codec.as_deref(), Some("hevc"));
        assert_eq!(probed.audio_tracks.len(), 1);
        assert_eq!(probed.audio_tracks[0].lang.as_deref(), Some("hin"));
        assert_eq!(probed.subtitle_tracks.len(), 1);
        assert!(probed.subtitle_tracks[0].text_supported);
    }

    #[test]
    fn parse_ffprobe_json_flags_image_subtitles() {
        let sample = r#"{
            "format": { "duration": "60" },
            "streams": [
                { "index": 0, "codec_type": "video", "codec_name": "h264" },
                { "index": 2, "codec_type": "subtitle", "codec_name": "hdmv_pgs_subtitle", "tags": { "language": "eng" } }
            ]
        }"#;
        let probed = parse_ffprobe_json(sample).expect("probe parsed");
        assert_eq!(probed.subtitle_tracks.len(), 1);
        assert!(!probed.subtitle_tracks[0].text_supported);
    }
}
