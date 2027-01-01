use crate::providers::moviebox::crypto::build_signed_headers;
use crate::providers::moviebox::session::{
    MovieBoxSession, clear_persisted_session, load_persisted_session, save_session,
};
use reqwest::Response;
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

const HOST_POOL: &[&str] = &[
    "https://api6.aoneroom.com",
    "https://api5.aoneroom.com",
    "https://api4.aoneroom.com",
    "https://api4sg.aoneroom.com",
    "https://api3.aoneroom.com",
    // api6sg.aoneroom.com pruned 2026-12-31: DNS NXDOMAIN, it
    // ate 1 of only 3 host tries per round.
    "https://api.inmoviebox.com",
];

const RETRY_STATUS_CODES: &[u16] = &[403, 406, 407, 429, 500, 502, 503, 504];
/// Storm cap (phase 5): at most 3 hosts per request round inside
/// a 10 s budget, each attempt capped at 4 s. Was all 7 hosts
/// sequentially at 12 s each, and a 401/403/exhaustion invalidated
/// the session and repeated the whole walk — up to ~28 requests
/// for one call on mobile data.
const MAX_HOSTS_PER_ROUND: usize = 3;
/// Timeouts must exceed FallbackResolver's 1.5s + 2.5s = 4.0s DNS
/// budget, otherwise DoH fallback can never finish on Indian 4G.
const ROUND_BUDGET: std::time::Duration = std::time::Duration::from_secs(10);
const ATTEMPT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(thiserror::Error, Debug)]
pub enum ScraperError {
    #[error("Reqwest error: {0}")]
    Reqwest(#[from] reqwest::Error),
    #[error("API error status: {0}")]
    ApiStatus(u16),
    #[error("All hosts exhausted")]
    HostsExhausted,
    #[error("All hosts failed: {0}")]
    HostError(String),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Missing expected token")]
    MissingToken,
    #[error("Rate limited")]
    RateLimited(Option<u64>),
    /// Explicit geo-block body: every host will say the same, so
    /// fail fast instead of walking hosts. Still couldn't-check
    /// (Unavailable), never none.
    #[error("Service not available in current region")]
    RegionBlocked,
}

#[derive(Clone)]
pub struct MovieBoxClient {
    client: reqwest::Client,
    session: Arc<RwLock<Option<MovieBoxSession>>>,
    init_lock: Arc<tokio::sync::Mutex<()>>,
    active_base_idx: Arc<AtomicUsize>,
    user_agent: String,
    client_info: String,
    spoofed_ip: String,
}

fn is_region_block_body(body: &str) -> bool {
    body.to_ascii_lowercase()
        .contains("service not available in current region")
}

impl Default for MovieBoxClient {
    fn default() -> Self {
        Self::new()
    }
}

impl MovieBoxClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .timeout(std::time::Duration::from_secs(12))
            .connect_timeout(std::time::Duration::from_secs(5))
            .tcp_keepalive(std::time::Duration::from_secs(30))
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .pool_max_idle_per_host(4)
            .build()
            .unwrap_or_default();

        let (user_agent, client_info) =
            crate::providers::moviebox::crypto::generate_client_info_and_ua();
        let spoofed_ip = crate::providers::moviebox::crypto::random_spoofed_ip();

        Self {
            client,
            session: Arc::new(RwLock::new(None)),
            init_lock: Arc::new(tokio::sync::Mutex::new(())),
            active_base_idx: Arc::new(AtomicUsize::new(0)),
            user_agent,
            client_info,
            spoofed_ip,
        }
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.client
    }

    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    pub async fn init(&self) -> Result<(), ScraperError> {
        self.ensure_session().await.map(|_| ())
    }

    pub async fn ensure_session(&self) -> Result<String, ScraperError> {
        if let Some(session) = self
            .session
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if session.is_valid() {
                return Ok(session.token.clone());
            }
        }

        if let Some(persisted) = load_persisted_session() {
            if persisted.is_valid() {
                let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
                *write_guard = Some(persisted.clone());
                return Ok(persisted.token);
            }
        }

        let _guard = self.init_lock.lock().await;

        if let Some(session) = self
            .session
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if session.is_valid() {
                return Ok(session.token.clone());
            }
        }

        let session = self.fetch_fresh_session().await?;
        let token = session.token.clone();

        let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
        *write_guard = Some(session.clone());
        save_session(&session);

        Ok(token)
    }

    async fn fetch_fresh_session(&self) -> Result<MovieBoxSession, ScraperError> {
        let path = "/wefeed-mobile-bff/user-api/visitor-login";
        let body_str = "{}";
        let val = self
            .request_hosts("POST", path, Some(body_str), None)
            .await?;

        let token = val
            .get("token")
            .and_then(|t| t.as_str())
            .filter(|t| !t.trim().is_empty())
            .ok_or(ScraperError::MissingToken)?;

        let explicit_uid = val.get("uid").or_else(|| val.get("userId")).and_then(|v| {
            v.as_str()
                .map(|s| s.to_string())
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        });

        Ok(MovieBoxSession::from_token_and_payload(
            token.to_string(),
            explicit_uid,
        ))
    }

    pub fn invalidate_session(&self) {
        let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
        *write_guard = None;
        clear_persisted_session();
    }

    async fn absorb_x_user(&self, headers: &reqwest::header::HeaderMap) {
        let Some(x_user_val) = headers.get("x-user") else {
            return;
        };
        let Ok(x_user_str) = x_user_val.to_str() else {
            return;
        };
        let Ok(json): Result<Value, _> = serde_json::from_str(x_user_str) else {
            return;
        };
        let Some(token) = json.get("token").and_then(|t| t.as_str()) else {
            return;
        };
        if !token.is_empty() {
            let uid = json
                .get("uid")
                .or_else(|| json.get("userId"))
                .and_then(|v| {
                    v.as_str()
                        .map(|s| s.to_string())
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                });
            let session = MovieBoxSession::from_token_and_payload(token.to_string(), uid);
            let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
            *write_guard = Some(session.clone());
            save_session(&session);
        }
    }

    pub async fn get(&self, path_and_query: &str) -> Result<Value, ScraperError> {
        self.request("GET", path_and_query, None).await
    }

    pub async fn post(&self, path_and_query: &str, body: &Value) -> Result<Value, ScraperError> {
        let body_str = serde_json::to_string(body)?;
        self.request("POST", path_and_query, Some(&body_str)).await
    }

    async fn request(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
    ) -> Result<Value, ScraperError> {
        let token = self.ensure_session().await?;

        match self
            .request_hosts(method, path_and_query, body, Some(&token))
            .await
        {
            // Session invalidate ONLY on 401 (phase 5): 403 is a
            // host block and exhaustion is a network/host problem —
            // neither proves the token dead, and re-login + a
            // second full host walk was the request storm.
            Err(ScraperError::ApiStatus(401)) => {
                self.invalidate_session();
                let fresh_token = self.ensure_session().await?;
                self.request_hosts(method, path_and_query, body, Some(&fresh_token))
                    .await
            }
            result => result,
        }
    }

    async fn request_hosts(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
    ) -> Result<Value, ScraperError> {
        let start_idx = self.active_base_idx.load(Ordering::Relaxed);
        let deadline = std::time::Instant::now() + ROUND_BUDGET;
        let mut backoff_ms: u64 = 50;
        let mut last_status: Option<u16> = None;
        let mut last_retry_after: Option<u64> = None;
        let mut last_error: Option<String> = None;

        for i in 0..MAX_HOSTS_PER_ROUND.min(HOST_POOL.len()) {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            if i > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                backoff_ms = 50;
            }
            let idx = (start_idx + i) % HOST_POOL.len();
            let base = HOST_POOL[idx];
            let url = format!("{}{}", base, path_and_query);

            let headers = build_signed_headers(
                method,
                &url,
                body,
                auth_token,
                &self.user_agent,
                &self.client_info,
                &self.spoofed_ip,
            );

            let mut builder = match method {
                "POST" => self.client.post(&url),
                _ => self.client.get(&url),
            };

            builder = builder
                .headers(headers)
                .timeout(ATTEMPT_TIMEOUT.min(remaining));
            if let Some(b) = body {
                builder = builder.body(b.to_string());
            }

            match builder.send().await {
                Ok(resp) => {
                    self.absorb_x_user(resp.headers()).await;
                    let status = resp.status().as_u16();
                    // 401 = token dead on every host; stop at once
                    // so the caller re-logins once instead of
                    // walking all hosts with a dead token.
                    if status == 401 {
                        return Err(ScraperError::ApiStatus(401));
                    }
                    if RETRY_STATUS_CODES.contains(&status) {
                        log::warn!(
                            "moviebox host {idx} returned retryable status {status}: {}",
                            crate::util::sanitize_url(&url)
                        );
                        last_status = Some(status);
                        self.active_base_idx
                            .store((idx + 1) % HOST_POOL.len(), Ordering::Relaxed);
                        if status == 403 {
                            // Geo-block is identical on every host;
                            // read the small body and stop the walk.
                            let body = resp.text().await.unwrap_or_default();
                            if is_region_block_body(&body) {
                                return Err(ScraperError::RegionBlocked);
                            }
                            continue;
                        }
                        if status == 429 {
                            last_retry_after = resp
                                .headers()
                                .get(reqwest::header::RETRY_AFTER)
                                .and_then(|v| v.to_str().ok())
                                .and_then(|v| v.parse::<u64>().ok());
                            // Next host is a different host; do not
                            // sleep out a long Retry-After here.
                            backoff_ms = last_retry_after
                                .map(|secs| secs.saturating_mul(1000).min(400))
                                .unwrap_or(400);
                        }
                        continue;
                    }

                    self.active_base_idx.store(idx, Ordering::Relaxed);

                    match self.parse_response(resp).await {
                        Ok(val) => return Ok(val),
                        Err(ScraperError::ApiStatus(401)) => {
                            return Err(ScraperError::ApiStatus(401));
                        }
                        Err(error) => {
                            log::warn!(
                                "moviebox host {idx} parse failed: {error} [{}]",
                                crate::util::sanitize_url(&url)
                            );
                            last_error = Some(format!("host {idx} parse: {error}"));
                            continue;
                        }
                    }
                }
                Err(error) => {
                    log::warn!(
                        "moviebox host {idx} request failed: {error} [{}]",
                        crate::util::sanitize_url(&url)
                    );
                    last_error = Some(format!("host {idx}: {error}"));
                    self.active_base_idx
                        .store((idx + 1) % HOST_POOL.len(), Ordering::Relaxed);
                    continue;
                }
            }
        }

        log::error!("moviebox: host round exhausted for [redacted]");
        // Surface the real class: all-429 is rate-limited (with
        // Retry-After), all-403 is blocked — neither is a generic
        // exhaustion, and neither invalidates the session.
        match last_status {
            Some(429) => Err(ScraperError::RateLimited(last_retry_after)),
            Some(status) => Err(ScraperError::ApiStatus(status)),
            None => match last_error {
                Some(msg) => Err(ScraperError::HostError(msg)),
                None => Err(ScraperError::HostsExhausted),
            },
        }
    }

    async fn parse_response(&self, resp: Response) -> Result<Value, ScraperError> {
        let status = resp.status();
        if !status.is_success() {
            return Err(ScraperError::ApiStatus(status.as_u16()));
        }

        let raw_text = match resp.text().await {
            Ok(t) => t,
            Err(e) => return Err(ScraperError::Reqwest(e)),
        };

        let body_val: Value =
            match tokio::task::spawn_blocking(move || serde_json::from_str(&raw_text)).await {
                Ok(Ok(v)) => v,
                Ok(Err(e)) => return Err(ScraperError::Json(e)),
                Err(_) => {
                    return Err(ScraperError::HostsExhausted);
                }
            };

        if let Some(data) = body_val.get("data") {
            Ok(data.clone())
        } else {
            Ok(body_val)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_block_body_detected() {
        assert!(is_region_block_body(
            r#"{"code":403,"reason":"FORBIDDEN","message":"Service not available in current region"}"#
        ));
        assert!(!is_region_block_body("403 Forbidden"));
    }

    #[tokio::test]
    async fn test_client_in_memory_session_reuse() {
        let client = MovieBoxClient::new();
        let session = MovieBoxSession::new(
            "token_123".to_string(),
            Some("u1".to_string()),
            Some(u64::MAX),
        );
        {
            let mut write_guard = client.session.write().unwrap();
            *write_guard = Some(session.clone());
        }

        let token1 = client.ensure_session().await.expect("ensure session 1");
        assert_eq!(token1, "token_123");

        let token2 = client.ensure_session().await.expect("ensure session 2");
        assert_eq!(token2, "token_123");
    }

    #[tokio::test]
    async fn test_client_invalidation_clears_session() {
        let client = MovieBoxClient::new();
        let session = MovieBoxSession::new("token_abc".to_string(), None, Some(u64::MAX));
        {
            let mut write_guard = client.session.write().unwrap();
            *write_guard = Some(session);
        }

        assert!(client.session.read().unwrap().is_some());
        client.invalidate_session();
        assert!(client.session.read().unwrap().is_none());
    }

    #[test]
    fn storm_cap_constants_bound_one_round() {
        assert_eq!(MAX_HOSTS_PER_ROUND, 3);
        assert!(ROUND_BUDGET <= std::time::Duration::from_secs(10));
        assert!(ATTEMPT_TIMEOUT * MAX_HOSTS_PER_ROUND as u32 <= ROUND_BUDGET + ATTEMPT_TIMEOUT);
    }

    #[tokio::test]
    async fn test_client_concurrent_session_reuse() {
        let client = MovieBoxClient::new();
        let session = MovieBoxSession::new("concurrent_token".to_string(), None, Some(u64::MAX));
        {
            let mut write_guard = client.session.write().unwrap();
            *write_guard = Some(session);
        }

        let mut handles = Vec::new();
        for _ in 0..10 {
            let c = client.clone();
            handles.push(tokio::spawn(async move { c.ensure_session().await }));
        }

        for h in handles {
            let res = h.await.expect("task join").expect("token result");
            assert_eq!(res, "concurrent_token");
        }
    }
}
