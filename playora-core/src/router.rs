use crate::providers::models::{MediaType, ProviderError, ProviderKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Breaker tuning (phase 5): threshold 2 tripped on one bad
/// network moment (two variant failures in a walk); 3 with a
/// shorter jittered cooldown (30 s base, 5 min cap) recovers
/// faster without hammering. Retry-After is honoured directly.
const FAILURE_TRIP_THRESHOLD: u32 = 3;
const BASE_COOLDOWN_SECS: u64 = 30;
const MAX_COOLDOWN_SECS: u64 = 300;
/// Half-open admits ONE probe; a claim older than this is stale
/// (probe caller dropped/timed out without recording).
const PROBE_CLAIM_SECS: u64 = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CircuitState {
    Closed,
    Open,
    HalfOpen,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceHealthSnapshot {
    pub provider: String,
    pub label: String,
    pub state: CircuitState,
    pub ewma_latency_ms: u64,
    pub success_count: u64,
    pub failure_count: u64,
    pub consecutive_failures: u32,
    pub cooldown_remaining_secs: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
struct ProviderStats {
    ewma_latency_ms: f64,
    success_count: u64,
    failure_count: u64,
    consecutive_failures: u32,
    open_until: Option<Instant>,
    open_until_epoch_ms: u64,
    probe_claimed_until: Option<Instant>,
    last_error: Option<String>,
}

impl Default for ProviderStats {
    fn default() -> Self {
        Self {
            ewma_latency_ms: 850.0,
            success_count: 0,
            failure_count: 0,
            consecutive_failures: 0,
            open_until: None,
            open_until_epoch_ms: 0,
            probe_claimed_until: None,
            last_error: None,
        }
    }
}

impl ProviderStats {
    fn circuit_state(&self, now: Instant) -> CircuitState {
        match self.open_until {
            Some(until) if now < until => CircuitState::Open,
            Some(_) => CircuitState::HalfOpen,
            None => CircuitState::Closed,
        }
    }
}

/// Adaptive per-provider router: tracks EWMA latency + 3-state circuit breakers
/// (`Closed` -> `Open` -> `HalfOpen`) and ranks fallback providers by live health.
#[derive(Clone, Default)]
pub struct SourceRouter {
    stats: Arc<Mutex<HashMap<ProviderKind, ProviderStats>>>,
}

impl SourceRouter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_callable(&self, provider: ProviderKind) -> bool {
        let Ok(guard) = self.stats.lock() else {
            return true;
        };
        let Some(st) = guard.get(&provider) else {
            return true;
        };
        st.circuit_state(Instant::now()) != CircuitState::Open
    }

    /// Breaker admission for a walk that is about to call the
    /// provider (phase 5): open = refused; half-open = exactly
    /// one probe admitted, concurrent callers refused until the
    /// probe records success/failure or its claim goes stale.
    /// `is_callable` remains the non-claiming peek for ranking.
    pub fn try_admit(&self, provider: ProviderKind) -> bool {
        let Ok(mut guard) = self.stats.lock() else {
            return true;
        };
        let now = Instant::now();
        let st = guard.entry(provider).or_default();
        match st.circuit_state(now) {
            CircuitState::Closed => true,
            CircuitState::Open => false,
            CircuitState::HalfOpen => {
                if st.probe_claimed_until.is_some_and(|until| now < until) {
                    false
                } else {
                    st.probe_claimed_until = Some(now + Duration::from_secs(PROBE_CLAIM_SECS));
                    true
                }
            }
        }
    }

    /// Release a half-open probe claim without recording an
    /// outcome: the claiming walk settled (proven-none, preview,
    /// or an outcome recorded elsewhere). A leaked claim refused
    /// later walks as unreachable for PROBE_CLAIM_SECS.
    pub fn release_probe(&self, provider: ProviderKind) {
        if let Ok(mut guard) = self.stats.lock()
            && let Some(st) = guard.get_mut(&provider)
        {
            st.probe_claimed_until = None;
        }
    }

    pub fn record_success(&self, provider: ProviderKind, elapsed: Duration) {
        let ms = (elapsed.as_millis() as f64).clamp(25.0, 20_000.0);
        if let Ok(mut guard) = self.stats.lock() {
            let st = guard.entry(provider).or_default();
            st.ewma_latency_ms = if st.success_count == 0 {
                ms
            } else {
                0.30 * ms + 0.70 * st.ewma_latency_ms
            };
            st.success_count += 1;
            st.consecutive_failures = 0;
            st.open_until = None;
            st.open_until_epoch_ms = 0;
            st.probe_claimed_until = None;
            st.last_error = None;
        }
    }

    /// Record a provider failure. `ProviderError::NotFound` means the title simply
    /// isn't indexed on that source and NEVER trips the circuit breaker.
    pub fn record_failure(&self, provider: ProviderKind, err: &ProviderError) {
        if matches!(err, ProviderError::NotFound) {
            return;
        }
        // Retry-After honoured (phase 5): a rate-limited provider
        // cools down for the server's own duration immediately,
        // whatever the failure count — re-hitting it inside the
        // window only extends the limit.
        if let ProviderError::RateLimited(secs) = err {
            let cooldown = secs.unwrap_or(60).clamp(5, 900);
            if let Ok(mut guard) = self.stats.lock() {
                let st = guard.entry(provider).or_default();
                st.failure_count += 1;
                st.consecutive_failures += 1;
                st.probe_claimed_until = None;
                st.last_error = Some(err.user_message(provider));
                let now_inst = Instant::now();
                let until = now_inst + Duration::from_secs(cooldown);
                if st.open_until.is_none_or(|existing| existing < until) {
                    st.open_until = Some(until);
                    let now_ms = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64;
                    st.open_until_epoch_ms = now_ms + cooldown * 1000;
                }
            }
            return;
        }
        self.record_infra_failure(provider, err.user_message(provider));
    }

    pub fn record_timeout(&self, provider: ProviderKind) {
        self.record_infra_failure(provider, "Timed out".to_string());
    }

    fn record_infra_failure(&self, provider: ProviderKind, reason: String) {
        if let Ok(mut guard) = self.stats.lock() {
            let st = guard.entry(provider).or_default();
            st.failure_count += 1;
            st.consecutive_failures += 1;
            st.probe_claimed_until = None;
            st.ewma_latency_ms = (st.ewma_latency_ms * 1.35 + 1500.0).min(20_000.0);
            st.last_error = Some(reason);
            if st.consecutive_failures >= FAILURE_TRIP_THRESHOLD {
                let shift = (st.consecutive_failures - FAILURE_TRIP_THRESHOLD).min(4);
                let base = (BASE_COOLDOWN_SECS << shift).min(MAX_COOLDOWN_SECS);
                // Jitter up to +25% so providers that tripped
                // together do not all half-open in the same second.
                let jitter = (SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .subsec_nanos() as u64)
                    % (base / 4 + 1);
                let secs = base + jitter;
                let now_inst = Instant::now();
                st.open_until = Some(now_inst + Duration::from_secs(secs));
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                st.open_until_epoch_ms = now_ms + secs * 1000;
            }
        }
    }

    /// Return fallback providers ordered by live health + EWMA latency.
    /// Open circuits are skipped (unless cooldown expired -> HalfOpen probe).
    pub fn rank_candidates(
        &self,
        media_type: MediaType,
        preferred: ProviderKind,
        enabled: &[ProviderKind],
        has_stream_addon: bool,
    ) -> Vec<ProviderKind> {
        let base_priority = |p: ProviderKind| -> usize {
            match media_type {
                MediaType::Series | MediaType::Anime => match p {
                    ProviderKind::Addons => 0,
                    ProviderKind::MoviesDrive => 1,
                    ProviderKind::HdHub4u => 2,
                    ProviderKind::Dramachi => 3,
                    ProviderKind::FourKHdHub => 3,
                    ProviderKind::MovieBox => 4,
                    _ => 5,
                },
                MediaType::Movie => match p {
                    ProviderKind::FourKHdHub => 0,
                    ProviderKind::HdHub4u => 1,
                    ProviderKind::MoviesDrive => 2,
                    ProviderKind::Addons => 3,
                    ProviderKind::MovieBox => 3,
                    ProviderKind::Dramachi => 4,
                    _ => 5,
                },
            }
        };

        let now = Instant::now();
        let guard = self.stats.lock().ok();
        let mut candidates: Vec<(usize, u64, ProviderKind)> = [
            ProviderKind::Addons,
            ProviderKind::Dramachi,
            ProviderKind::FourKHdHub,
            ProviderKind::MoviesDrive,
            ProviderKind::HdHub4u,
            ProviderKind::BollyFlix,
            ProviderKind::UhdMovies,
            ProviderKind::MovieBox,
        ]
        .into_iter()
        .filter(|p| {
            *p != preferred
                && !p.is_bdix()
                && enabled.contains(p)
                && (*p != ProviderKind::Addons || has_stream_addon)
        })
        .filter_map(|p| {
            let st = guard.as_ref().and_then(|g| g.get(&p));
            if let Some(s) = st {
                if s.circuit_state(now) == CircuitState::Open {
                    return None;
                }
                let penalty = if s.consecutive_failures > 0 { 1 } else { 0 };
                let score = s.ewma_latency_ms as u64 + (base_priority(p) as u64) * 250;
                Some((penalty, score, p))
            } else {
                Some((0, (base_priority(p) as u64) * 250, p))
            }
        })
        .collect();

        candidates.sort_by_key(|(penalty, score, _)| (*penalty, *score));
        candidates.into_iter().map(|(_, _, p)| p).collect()
    }

    /// Current health metrics for all known providers (for UI diagnostics).
    pub fn snapshots(&self) -> Vec<SourceHealthSnapshot> {
        let now = Instant::now();
        let guard = self.stats.lock().ok();
        let all = [
            ProviderKind::MovieBox,
            ProviderKind::FourKHdHub,
            ProviderKind::Dramachi,
            ProviderKind::Addons,
            ProviderKind::BdixCircleFtp,
            ProviderKind::BdixDhakaFlix,
            ProviderKind::MoviesDrive,
            ProviderKind::HdHub4u,
            ProviderKind::BollyFlix,
            ProviderKind::UhdMovies,
        ];
        all.into_iter()
            .map(|p| {
                let st = guard
                    .as_ref()
                    .and_then(|g| g.get(&p))
                    .cloned()
                    .unwrap_or_default();
                let state = st.circuit_state(now);
                let cooldown = st
                    .open_until
                    .and_then(|u| u.checked_duration_since(now))
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                SourceHealthSnapshot {
                    provider: p.cache_key().to_string(),
                    label: p.label().to_string(),
                    state,
                    ewma_latency_ms: st.ewma_latency_ms.round() as u64,
                    success_count: st.success_count,
                    failure_count: st.failure_count,
                    consecutive_failures: st.consecutive_failures,
                    cooldown_remaining_secs: cooldown,
                    last_error: st.last_error,
                }
            })
            .collect()
    }
}

/// Fast preflight sanity check on a resolved HTTP media URL before launching playback.
/// Rejects obvious dead links or HTML/403 challenge pages without buffering the file.
pub async fn preflight_stream_url(
    client: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
) -> bool {
    if url.starts_with("magnet:") || url.starts_with("http://127.0.0.1") {
        return true;
    }
    let build_headers = |mut req: reqwest::RequestBuilder| -> reqwest::RequestBuilder {
        for (k, v) in headers {
            req = req.header(k, v);
        }
        req
    };

    if let Ok(Ok(resp)) = tokio::time::timeout(
        Duration::from_millis(2500),
        build_headers(client.head(url)).send(),
    )
    .await
    {
        let status = resp.status();
        if status.is_success() {
            let ct = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_ascii_lowercase();
            return !ct.contains("text/html");
        }
        if matches!(status.as_u16(), 403 | 404 | 410 | 500..=599) {
            return false;
        }
    }

    // Fallback for servers that reject HEAD (405 / 501): probe 1 byte via Range.
    match tokio::time::timeout(
        Duration::from_millis(2500),
        build_headers(client.get(url).header(reqwest::header::RANGE, "bytes=0-1")).send(),
    )
    .await
    {
        Ok(Ok(resp)) => {
            let status = resp.status();
            let ct = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_ascii_lowercase();
            status.is_success() && !ct.contains("text/html")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_circuit_breaker_ignores_not_found_and_trips_on_network() {
        let router = SourceRouter::new();
        router.record_failure(ProviderKind::Dramachi, &ProviderError::NotFound);
        router.record_failure(ProviderKind::Dramachi, &ProviderError::NotFound);
        assert!(router.is_callable(ProviderKind::Dramachi));

        // Threshold 3 (phase 5): two failures do not trip.
        for _ in 0..2 {
            router.record_failure(
                ProviderKind::FourKHdHub,
                &ProviderError::Network("timeout".into()),
            );
            assert!(router.is_callable(ProviderKind::FourKHdHub));
        }
        router.record_failure(
            ProviderKind::FourKHdHub,
            &ProviderError::Network("timeout".into()),
        );
        assert!(!router.is_callable(ProviderKind::FourKHdHub));
        assert!(!router.try_admit(ProviderKind::FourKHdHub));
        // Cooldown is the shorter tuned base (+jitter), not 60 s+.
        let snap = router
            .snapshots()
            .into_iter()
            .find(|s| s.provider == ProviderKind::FourKHdHub.cache_key())
            .unwrap();
        assert!(snap.cooldown_remaining_secs <= BASE_COOLDOWN_SECS + BASE_COOLDOWN_SECS / 4);
    }

    #[test]
    fn retry_after_opens_immediately_and_half_open_admits_one_probe() {
        let router = SourceRouter::new();
        router.record_failure(
            ProviderKind::MoviesDrive,
            &ProviderError::RateLimited(Some(120)),
        );
        assert!(!router.is_callable(ProviderKind::MoviesDrive));
        let snap = router
            .snapshots()
            .into_iter()
            .find(|s| s.provider == ProviderKind::MoviesDrive.cache_key())
            .unwrap();
        assert!(snap.cooldown_remaining_secs > 60 && snap.cooldown_remaining_secs <= 120);

        // Half-open: expire the cooldown, first probe admitted,
        // second refused until the probe records an outcome.
        {
            let mut guard = router.stats.lock().unwrap();
            let st = guard.get_mut(&ProviderKind::MoviesDrive).unwrap();
            st.open_until = Some(Instant::now() - Duration::from_secs(1));
        }
        assert!(router.try_admit(ProviderKind::MoviesDrive));
        assert!(!router.try_admit(ProviderKind::MoviesDrive));
        router.record_success(ProviderKind::MoviesDrive, Duration::from_millis(200));
        assert!(router.try_admit(ProviderKind::MoviesDrive));
    }

    #[test]
    fn release_probe_frees_half_open_claim() {
        let router = SourceRouter::new();
        router.record_failure(
            ProviderKind::BollyFlix,
            &ProviderError::RateLimited(Some(60)),
        );
        {
            let mut guard = router.stats.lock().unwrap();
            guard.get_mut(&ProviderKind::BollyFlix).unwrap().open_until =
                Some(Instant::now() - Duration::from_secs(1));
        }
        assert!(router.try_admit(ProviderKind::BollyFlix));
        assert!(!router.try_admit(ProviderKind::BollyFlix));
        router.release_probe(ProviderKind::BollyFlix);
        assert!(router.try_admit(ProviderKind::BollyFlix));
    }
}
