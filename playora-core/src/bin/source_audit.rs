//! Core-only, real-adapter source audit. Never starts an Android/Tauri build.
//! cargo run --manifest-path playora-core/Cargo.toml --bin source_audit -- run output.json
//! A/B comparisons use scripts/source-audit-diff.py.
use futures::{stream, StreamExt};
use playora_core::{providers::models::{MediaType, ProviderKind, Release}, service::PlayoraService};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::{Instant, SystemTime, UNIX_EPOCH}};

const FIXTURE: &str = include_str!("../../fixtures/source_titles_v1.json");
const PROVIDERS: [ProviderKind; 8] = [
    ProviderKind::MovieBox, ProviderKind::FourKHdHub, ProviderKind::Dramachi,
    ProviderKind::MoviesDrive, ProviderKind::HdHub4u, ProviderKind::BollyFlix,
    ProviderKind::UhdMovies, ProviderKind::Addons,
];

#[derive(Deserialize)] struct Fixture { version: String, titles: Vec<Title> }
#[derive(Deserialize, Serialize, Clone)] struct Title {
    id: String, title: String, year: i32, media_type: MediaType,
    season: usize, episode: usize, expectation: String,
}
#[derive(Serialize)] struct ProviderRow {
    provider: String, status: String, count: usize, qualities: Vec<String>,
    languages: Vec<String>, sizes_bytes: Vec<u64>, direct: usize, torrent: usize,
    latency_ms: u128, error: Option<String>, releases: Vec<serde_json::Value>,
}
#[derive(Serialize)] struct TitleRow {
    title: Title, providers: Vec<ProviderRow>, time_to_first_source_upper_ms: Option<u128>,
}
fn scrub(release: &Release) -> serde_json::Value {
    // No token, tracker, key, URL, header, or complete filename enters a run artifact.
    // Keep metadata and transport *shape* so the real TS ranker can score this result.
    serde_json::json!({
        "provider":release.provider,"filename":release.filename.chars().take(180).collect::<String>(),
        "quality":release.quality,"codec":release.codec,"language":release.language,
        "size_bytes":release.size_bytes,"season":release.season,"episode":release.episode,
        "seeders":release.seeders,"file_idx":release.file_idx,
        "mirrors":release.mirrors.iter().enumerate().map(|(i,m)| serde_json::json!({
            "label": if release.is_torrent() {"[Torrent]"} else {"Direct"},
            "resolver_url": if release.is_torrent() { format!("magnet:?xt=redacted-{i}") } else { format!("https://redacted.invalid/release/{i}") },
            "headers":[],"direct_file":m.direct_file,
        })).collect::<Vec<_>>()
    })
}
async fn probe(svc: PlayoraService, title: Title, provider: ProviderKind) -> ProviderRow {
    let start = Instant::now();
    let result = svc.find_alternatives(
        &title.title, &[], Some(title.year), title.media_type,
        title.season, title.episode, &[provider], false,
    ).await;
    let latency_ms = start.elapsed().as_millis();
    let releases: Vec<Release> = result.candidates.iter()
        .filter(|c| c.provider == provider)
        .flat_map(|c| c.releases.iter().cloned()).collect();
    let status = if !releases.is_empty() { "answered" }
        else if result.unreachable.contains(&provider) { "couldn't-check" }
        else if result.checked.contains(&provider) { "none" }
        else { "skipped" };
    // Older core does not expose the exact attempt error. Never fabricate one.
    // The optional field is deliberately read from the serialized result so this
    // unchanged harness can audit a later backwards-compatible diagnostics field.
    let result_json = serde_json::to_value(&result).unwrap_or_default();
    let error = result_json.get("provider_errors")
        .and_then(|f| f.get(provider.cache_key())).and_then(|s| s.as_str())
        .map(str::to_owned);
    let mut qualities: Vec<String> = releases.iter().filter_map(|r| r.quality.clone()).collect();
    qualities.sort(); qualities.dedup();
    let mut languages: Vec<String> = releases.iter().map(|r| {
        let raw = r.language.as_deref().unwrap_or("");
        let label = playora_core::providers::language::normalize_language_field(raw)
            .or_else(|| playora_core::providers::language::detect_language_excluding_title(&r.filename, &title.title));
        let v = label.unwrap_or_default().to_lowercase();
        if v.contains("hindi") { "Hindi" } else if v.contains("english") { "English" } else { "Original" }.to_string()
    }).collect();
    languages.sort(); languages.dedup();
    let sizes_bytes = releases.iter().filter_map(|r| r.size_bytes).collect();
    let torrent = releases.iter().filter(|r| r.is_torrent()).count();
    eprintln!("{} {} {:>14} {:>5} {:>3} {:>5}ms {}", title.id, title.title, provider.cache_key(), status, releases.len(), latency_ms, error.as_deref().unwrap_or(""));
    ProviderRow { provider:provider.cache_key().to_string(), status:status.to_string(),
        count:releases.len(), qualities, languages, sizes_bytes, direct:releases.len()-torrent,
        torrent, latency_ms, error, releases:releases.iter().map(scrub).collect() }
}
#[tokio::main] async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 || args[1] != "run" { eprintln!("usage: source_audit run FILE.json"); std::process::exit(2); }
    let fixture: Fixture = serde_json::from_str(FIXTURE)?;
    // Deliberately a fresh service per run: empty in-memory caches and breaker ledger.
    // XDG_DATA_HOME / XDG_CACHE_HOME should point to a fresh isolated directory
    // for each A/B run; see scripts/run-source-audit.sh.
    let svc = PlayoraService::new();
    let mut out = Vec::new();
    for title in fixture.titles {
        let tasks = PROVIDERS.into_iter().map(|p| probe(svc.clone(), title.clone(), p));
        // Bounded per-title fan-out: actual adapter calls, not a synthetic payload.
        let mut rows: Vec<ProviderRow> = stream::iter(tasks).buffer_unordered(4).collect().await;
        rows.sort_by_key(|r| PROVIDERS.iter().position(|p| p.cache_key()==r.provider).unwrap_or(99));
        let first = rows.iter().filter(|r| r.count > 0).map(|r| r.latency_ms).min();
        out.push(TitleRow { title, providers:rows, time_to_first_source_upper_ms:first });
    }
    let epoch = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let doc = serde_json::json!({"schema":"source-audit-v1","fixture":fixture.version,
        "epoch_s":epoch,"note":"host-side core-only probes; per-provider calls (not same as all-provider scheduler). 'none' on old core may include Unknown; first-source time is upper bound. URLs/headers redacted; no play validation.",
        "titles":out});
    let path = Path::new(&args[2]);
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    std::fs::write(path, serde_json::to_vec_pretty(&doc)?)?;
    println!("{}", path.display());
    Ok(())
}
