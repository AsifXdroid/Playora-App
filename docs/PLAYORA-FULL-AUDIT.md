# PLAYORA — COMPLETE CORE AUDIT AND LOCAL TRIAL RECORD

**Read this document alone.** It combines the pre-edit architecture challenge, the full final results, the chronological run record, preserved strengths, mistakes, kept and reverted fixes, evidence limits, and next gates. Starting SHA: `14ad8e08d2b2826cc2ac01442063f6ab1ce7d62c`. Local branch: `audit/source-core-trials`. Nothing pushed or released; no Android app built. The experimental core-only CLI is not an Android build.

## Chronological run timeline (31 Dec 2026, IST UTC+05:30)
| Local time | Work/result |
|---|---|
| Before 17:48 | Cloned branch, recorded SHA, read Rust core, provider adapters, frontend Best/Next/cache/network code; wrote Phase 1 BEFORE touching core behavior. Installed Rust 1.92 to run core-only CLI in host sandbox. |
| 17:48:40 | Baseline eight frozen titles / 64 provider-title probes: 17 answered, 23 inferred-none, 24 couldn't-check; 3,537 raw release records, 0 exact failures surfaced. |
| 17:50:24 | Trial 1: fix 4KHDHub quality parsing: seven 1080p filenames wrongly marked 2160p → zero; kept. |
| 17:51:54 | Trial 2: partial search-error propagation did not show a targeted status win; reverted, left as documented risk. |
| 17:59:16 | Trial 3: retain per-provider exact terminal reasons: 0/24 → 24/24 couldn't-check rows with redacted-verbatim errors; kept. |
| 18:00:58 | Trial 4: remove page-wide Hindi claim from an untagged 4KHDHub file: one unsupported Hindi label → zero; kept, but exposed 6.6 GB Best issue. |
| 18:02:53 | Trial 5: validate separate addon file/title S/E markers: eight wrong-episode filenames → zero; kept. Trials 6 and 7 then replayed this exact captured real-adapter pool for TS ranking and ladder A/B tests (not new network runs): 39,845 language-order inversions → zero; unknown-seeder ladder rungs 0 → 90. |
| 18:17:53 | First intended final cold run exposed a new critical race: saved addon config contained Cinemeta only; eight addon rows skipped, 39 records. Did NOT call this a successful final. |
| 18:21:16 | Trial 8, after guarding addon config read/seed/write: cold final2 saved all four presets and eight addon rows returned; 17 answered, 23 inferred-none, 24 couldn't-check; 3,525 raw records. |
| After 18:21 | Core tests: 301 passed / 4 ignored; TS no-emit type-check passed; generated patch and reports. No playback or Android build. |

**Important:** These timestamps are JSON completion times (or stage time recorded around that completion), not precise start times. The trial 6/7 replay file inherited trial 5's capture timestamp. Host timing differences across independent provider runs are **not** proof of faster phone starts.

---

# Phase 1 — pre-edit core challenge (starting SHA 14ad8e08d2b2826cc2ac01442063f6ab1ce7d62c)

**Five-line verdict**
1. Provider adapters and identity checks are valuable; do not replace them wholesale.
2. The control layer is stiff: scheduling, outcomes, health, caches and presentation are split across Rust and TS.
3. The *shape* of the provider result is wrong for honest diagnostics: a candidate/none/error cannot represent mixed addon outcomes or preserve per-attempt errors.
4. Best is not one decision: Detail has hysteresis while Play recomputes an independent rank; neither knows measured speed.
5. Existing 20-second walks and 6-second deferred alternatives are not proof of fast phone playback; prove improvements in a core-only harness first.

## Actual map and budget (code, not claims)
| Stage | Implementation | Cap / fan-out / payload risk |
|---|---|---|
| Browse/search/details | `service.rs:1286-1441,1592-1626,1865-2000`, `matcher.rs`, crosswalk | search variants and cached metadata; search 9 s, details 5 s; freshness rules differ by surface |
| Preferred streams/switch | `service.rs:2001-2104,3073-3397` | streams 10 s; overall 12 s; fallback at most 2 in-flight, hedged 1.5 s |
| Alternative pool | `service.rs:3415-3850` | 20 s full, 14 s <=3 providers; up to 8 non-BDIX providers, 3 priority immediately, rest 2.5 s later, alias wait 3.5 s, potentially retry misses |
| Name matching | `service.rs:2677-2920`, `matcher.rs` | <=8 normalized variants + <=4 season variants, 2 batches; alias enrichment 7 s ceiling; type/year/season validation |
| Addon aggregate | `service.rs:2028-2072,3882-4115`, `addons/aggregator.rs:58-198` | 3 installed stream addons seeded by config; up to 5 ID namespace requests per addon; 4 concurrent payloads, each 8 s, often hundreds of records (size empirical unknown); ID lookup can repeat across 2 namespaces |
| Captions | `src-tauri/src/lib.rs:718-937`, `service.rs:4145-4267` | external captions and Wyzie can be awaited while constructing streams response; not per-release |
| Best/manual/Next/download | `smartPick.ts:1-583`, `DetailScreen.tsx:191-224`, `App.tsx:1601-1700,2425-2470,2852`, `qualityLadder.ts` | ranking in TS, Detail adds local Best hysteresis; Next and download calculate separately; manual preference stored in TS |
| Cache/health/network | `cache.rs:236-474`, `service.rs:575-610,1166-1202`, `router.rs:7-211`, `sourcePoolCache.ts:21-178`, `qualityLadder.ts:162-189`, `src-tauri/src/lib.rs:4281-4324` | 15 min negative match, 7 day persisted dead title, 10 min source pool freshness/7 day stale; Android network classification exposed separately |

## Ranked loopholes (PROVEN by code; live impact UNVERIFIED until trials)
1. `src/redesign/screens/DetailScreen.tsx:191-224` pins previous candidate unless +15 score, while `src/App.tsx:2448-2457` selects fresh `bestRelease`. Displayed Best can differ from Play Best even with identical pool. **Proven structural divergence**.
2. `playora-core/src/service.rs:2068-2072`: if *any* addon returned releases, errors from other addons are discarded. `models.rs:469-474` exposes only aggregate Addons and loses exact errors and individual addon identities. **Proven loss of outcome information**, not evidence that titles are absent.
3. `service.rs:2098-2102`: successful empty response does not record health; `router.rs:135-151` otherwise resets breaker only on nonempty success. A healthy zero-result probe cannot close its breaker. **Proven**.
4. `service.rs:3415-3850` + `addons/aggregator.rs:125-198`: 8 provider walks with variant rounds plus <=15 addon ID requests, 4 simultaneous large bodies; 20 s budget does not imply completion on 45–132 KB/s. **Proven upper bound on fan-out, phone failure unverified**.
5. `src-tauri/src/lib.rs:718-937`: subtitles are awaited in source-response construction despite being secondary; captions are globally attached, while `providers/models.rs:293-316` lacks per-release captions/audio confidence. **Proven coupling/global shape; latency impact unverified**.
6. `service.rs:297-305,3710-3850` + `models.rs:469-474`: `Unknown` and mixed none/error are only projected into checked/unreachable lists; no per-attempt status, timestamp, reason or payload. Sheet cannot display verbatim provider errors. **Proven**.
7. `service.rs:29-76,2009-2097,2111-2160,3499-3540` has separate provider fields, switch dispatch, static priority, config flags and TS settings: adding one adapter requires editing multiple lists. **Proven stiffness**.
8. `smartPick.ts:258-583` has strict Hindi default but selection is not evidently passed a user language preference in `App.tsx:2448` / Detail; `languageTier` penalizes unknown-seeder torrents as dead (`??0`). **Proven assumptions; user-impact needs test**.

## Root causes vs symptoms
`Couldn't check` is an outcome with a lost reason, not a provider absence. Slow-first-source combines multi-hop search/details/streams, addon fan-out and subtitle wait; a larger timeout alone increases waiting. False absence risk arises when partial results are treated as complete or stale cached slices remain. Wrong Best arises from two stateful selectors, not a missing scoring bonus. The code already handles many older failures (typed errors, preview filter, season identity, merge-on-partial); do not re-fix these blindly.

## Preserve / redesign
Preserve: provider parsers, per-season verification (`matcher.rs`, `service.rs:213-265`), crosswalk IDs, mirrored releases, file index, dead-title safeguards (`service.rs:3367-3396`), rate-limit cooldown (`router.rs:155-183`), partial source-pool merge (`sourcePoolCache.ts:128-179`), 4G upgrade prohibition (`qualityLadder.ts:162-189`).
Over-engineered: repeated title search/switch/alternatives paths and frontend retry orchestration. Under-engineered: per-addon outcomes, confidence-bearing audio tracks, per-release subtitles, exact errors, measured byte/time budgets, unified Best. Duplicated: provider registry/config/order/dispatch; ranking stateful vs stateless; subtitle and source fallbacks.

Proposed strangler control layer: `ProviderOutcome { Answered(releases), None, CouldntCheck{kind, verbatim}, Skipped{why} }` per provider AND addon-ID job, retaining partial releases; health ledger distinguishes completed empty from failure and uses a half-open probe; one registry describes capabilities/enablement/budget/concurrency; progressive scheduler has per-title deadline + per-host byte/concurrency budget, emits first playable then enrichment, never says none before every eligible terminal outcome; cache stores provider slices + freshness + coverage, no negatives on partial/error; unified release includes audio evidence, per-release caption tracks, mirrors, torrent file index, measured availability; one deterministic Best scorer with explicit language preference and network budget, one shared selected release identity for display/play/Next/download; captions in independent enrichment stage. This is a migration target, NOT a claim that replacing everything now improves output.

## Revertible gates
1. Create core-only CLI with frozen titles, per-provider outcomes/latencies, exact errors; baseline without changing core. Gate: reproducible JSON/diff and actual adapter calls.
2. One small contract fix at a time, A/B exact same titles; keep only if correctness/coverage or error honesty improves without losing valid output.
3. Isolate addon sub-outcomes and health, preserve all working parsers; gate: no error suppressed by a partial result.
4. Later unify Best in TS only after fixture tests prove display/play equality, language preference, efficient copy; gate: no choice regression.
5. Phone measurements on slow 4G before tuning network budget/scheduler; host-IP success is not phone proof.

**What NOT to do:** big-bang provider rewrite, infer dub from subtitles, flat zero on timeout, auto-upgrade metered 4G, dead-mark partial walks, invent downloadable URLs, increase all timeouts without byte/latency measurements, call this an Android test.

Owner decisions (not blockers to harness): (1) Is original audio acceptable when no Hindi/English is verified? (2) Should a manual pick persist across seasons? (3) Do addons without seed counts remain eligible Best if sole option? (4) What user-visible warning threshold for torrent size on 4G? (5) Can we persist raw per-provider error strings locally with URL/token redaction?

Research: Azure circuit breaker and transient-fault guidance supports separate terminal outcomes, half-open probing, retry-after and process-wide retry budgets rather than unlimited per-request retries: [1](https://learn.microsoft.com/en-us/azure/architecture/patterns/circuit-breaker), [3](https://learn.microsoft.com/en-us/azure/architecture/best-practices/transient-faults). These are design inputs, not measured Playora improvements.

---

# Playora source-core audit and host-only A/B trials

**Starting commit:** `14ad8e08d2b2826cc2ac01442063f6ab1ce7d62c` (`core-rebuild`). Working checkout: local branch `audit/source-core-trials`. No push, release or Android build. Phase-1 verdict/system map and pre-edit risk ranking: [core-audit-phase1.md](core-audit-phase1.md).

**Verdict, bluntly:** The provider parsers are worth keeping; the source-control layer is stiff and its outcomes are under-specified. A real first-run race can delete all three stream addons from the saved config. The code also mislabeled seven 1080p files as 2160p, attributed page-wide Hindi to a file without Hindi evidence, and accepted eight wrong-episode addon filenames. We fixed these observed defects locally. This is **not** a near-perfect or play-verified source engine: three providers never answered here; a future film still has a suspicious torrent; Best can favor a 6.6 GB 1080p episode; Detail and Play still have distinct stateful selection paths.

## Environment and method
Linux 6.1.190+ x86_64 sandbox, Rust 1.92.0, Node 20; host network reached github.com over HTTPS in 122 ms (single probe). It is **not** a phone or Indian cellular connection. Each live run used isolated XDG config/data/cache, one service instance, the **same versioned eight titles** (`playora-core/fixtures/source_titles_v1.json`), per-provider calls into `PlayoraService::find_alternatives`, maximum four concurrent provider probes. Calls intentionally did not mark dead titles. A provider row's elapsed time includes match/search/details/streams and alias work; minimum answered elapsed time is only an **upper bound** on first source, not player startup. Addon rows aggregate Torrentio/Meteor/TorrentsDB; source counts include untested torrents and are **not playable-source counts**. Raw URLs, headers, magnet hashes and tokens are not stored in JSON. The TS Best scorer is imported from shipping `smartPick.ts`, not recreated in Python. The harness's `none` is inferred from old `checked`/`unreachable`; `ProviderAttempt::Unknown` remains indistinguishable from true none. No playback, phone throughput, caption latency, torrent peer test, or Android build was run.

### Reproduce
```bash
# Prereqs: Rust >=1.90, Python 3, Node 20; npm ci if esbuild is not installed.
# Uses a new run name/state. Builds only playora-core's CLI (not Android).
scripts/run-source-audit.sh repeat1
python3 scripts/source-audit-diff.py audit-results/baseline.json audit-results/repeat1.json
# In memory-limited sandboxes: CARGO_TARGET_DIR=/tmp/playora-target scripts/run-source-audit.sh repeat2
```
CLI: `playora-core/src/bin/source_audit.rs`; renderer `scripts/print-source-audit.py`; TS rank bridge `scripts/rank-source-audit.mjs`; JSON comparator `scripts/source-audit-diff.py`. Files: `audit-results/baseline.json`, `audit-results/final2.json`, corresponding `.table.txt` (per-provider quality/language/size/direct/torrent/error/latency/Best), `audit-results/final2.diff.txt`, `audit-results/core-tests-final.log`. The `.json` is a measurement artifact, not a playback URL list.

## Baseline before core edits and final after kept changes
Legend: `A#` answered with # releases, `N` inferred none, `C` couldn't-check (see exact reasons below). Columns use fixed provider order MB=MovieBox, 4K=4KHDHub, Dr=Dramachi, MD=MoviesDrive, HD=HDHub4U, BF=BollyFlix, UHD=UHDMovies, Add=addon aggregate. BDIX is explicitly excluded (India host, BDIX-only network). Each run had 64 provider rows.

| Frozen title (S/E) | Baseline: MB / 4K / Dr / MD / HD / BF / UHD / Add | Final2: same order | First source upper bound ms, old→new | Best old→new |
|---|---|---|---:|---|
| Dangal (2016) | C / N / N / A5 / C / N / C / A376 | C / N / N / A5 / C / N / C / A376 | 1299→831 | Hindi direct 1080p → same |
| Avengers: Endgame (2019) | C / N / A1 / A9 / C / N / C / A1760 | C / N / A1 / A9 / C / N / C / A1759 | 1077→472 | Hindi direct 1080p → same |
| The Last of Us S1E1 | C / A6 / A1 / N / C / N / C / A662 | C / A6 / A1 / N / C / N / C / A659 | 3329→3241 | Hindi direct **false 2160p** → 1080p |
| Death Note S1E1 | C / A5 / A3 / N / C / N / C / A302 | C / A5 / A3 / N / C / N / C / A297 | 1703→1655 | Hindi direct **false 2160p** → 1080p |
| Solo Leveling S1E1 | C / A2 / A2 / N / C / N / C / A308 | C / A2 / A2 / N / C / N / C / A305 | 1292→1274 | Hindi direct **false 2160p** → 1080p (6.6 GB) |
| The Batman Part II (2027, unreleased) | C / N / N / N / C / N / C / A1 | C / N / N / N / C / N / C / A1 | 3690→3002 | **Suspicious `Part I and Part II.mkv` torrent remains: fail** |
| Don (1978 remake risk) | C / N / N / N / C / N / C / N | same | none→none | no Best; cannot establish whole-title absence |
| Don (2006 remake risk) | C / N / N / A5 / C / N / C / A89 | same | 352→275 | Hindi direct 1080p → same; MD filename says 2007 |

Summary: baseline `17 answered / 23 inferred none / 24 couldn't-check`, 3537 source records, 13 Hindi-bearing provider rows, **0 exact failures exposed**. Final2 `17 / 23 / 24`, 3525 records, 13 Hindi-bearing rows, **24 exact failures exposed**. The 12-source net decrease combines eight verified wrong-episode rows and nondeterministic addon feed counts; **not** a claim of a 12-source improvement. Timing differences on independent live runs are network variance, not proved speed gains. The three 4K Best label corrections and invalid-result removal are the causal improvements. The unreleased title is a failure, not a success; no flat 'all none' claim is justified while three providers couldn't check.

## Trial log, one hypothesis per behavioral edit
| Trial | Hypothesis / test | Before → after (same eight titles or explicitly stated replay) | Decision |
|---|---|---|---|
| 1 live | `4kHDHub.Com` watermark and `UHD BluRay` cause incorrect 2160 label (`parser.rs:457`). | 7 `1080p`-in-filename files mislabeled `2160p` → 0. Best labels corrected on 3 titles. Source records 3537→2858 because the live addon feed/config varied. | **Keep** parsing change; do not attribute source-count variance. |
| 2 live | Mixed empty+error variant searches should return could-not-check, not ProvenNone (`service.rs:~2860`). | Trial1 24 C / 24 N → trial2 24 C / 23 N; no observable targeted false-none transition; addon inventory changed independently. | **Revert** unproven behavioral change. This is still a code risk, not a measured win. |
| 3 live | Exact terminal errors must survive projection onto `unreachable` (`models.rs:470`, `service.rs:3748`). | 0/24 couldn't-check rows had reasons → **24/24** redacted-verbatim reasons; release rows/statuses otherwise same as trial2. | **Keep** optional `failures` map; frontend not yet wired to show it. |
| 4 live | Page-wide audio metadata invents a Hindi track on file without tag (`parser.rs:163,256`). | 4KHDHub Hindi-labeled filenames without Hindi evidence 1→0. Solo Leveling Best now chooses an explicitly Hindi-tagged file, but at **6.6 GB** versus smaller unidentified-audio direct file. | **Keep** audio-truth fix; Best efficiency unresolved. |
| 5 live | Combined addon metadata hides contradictory S/E in `behaviorHints.filename` (`adapter.rs:526`). | Wrong S/E filenames **8→0** on same episodic titles (including `S00E01` opening and `Solo Leveling S02E01` in S1E1). Source counts 3535→2841 had addon-inventory variation. | **Keep** season/episode guard and `S02EP01` parsing. |
| 6 deterministic A/B replay of trial5 *real adapter releases* | Unknown seeder count is not explicit zero (`smartPick.ts:266`). | Hindi unknown-seeder torrent placed behind English seeded torrent **39,845 pairwise inversions → 0**, across 5 fixed titles; no live network replay needed to isolate the selector. Best identity on these titles unchanged. | **Keep**; peer availability remains unknown. |
| 7 deterministic A/B replay of same real adapter releases | Quality ladder also drops unknown-seeder torrents (`qualityLadder.ts:~62`). | Eligible unknown-seeder ladder rungs **0→90** across fixed titles; explicit zero-seeder still excluded. | **Keep** as visibility/ladder completeness, not proof of playback or auto-upgrade. |
| 8 live cold-state regression + fix | Concurrent `load_addons()` first-run writes lose enabled stream addons (`config.rs:436-564`). | First cold final run saved **only Cinemeta**, 8 addon rows skipped, 39 records; after serializing addon read/seed/write, final2 saved **Cinemeta+Torrentio+Meteor+TorrentsDB**, 8 addon rows restored, 3525 records. Baseline had four; earlier trials sometimes three. | **Keep** lock. Actual count depends on live feed; the recovered addon inventory and eight status transitions are the proof. |

Live runs are not independent performance replicates; the replay trials reuse exact real releases to isolate selector logic. No trial claims more playable URLs. Code changes are small and reversible. The complete final patch is `audit-results/kept.patch`; failed trial 2 is absent from it.

## Ranked remaining loopholes (proven code/host facts vs unverified phone)
1. **False availability on unreleased title:** addon returns `Part I and Part II.mkv` for The Batman Part II in baseline, trial2/3/4 and final2; release contains neither title nor quality (`audit-results/final2.json`). Film is not out as of this date. No generic movie-title filter was added: it would discard legitimate foreign-language filenames (20 Dangal and 117 Endgame filenames in this fixture lacked English-title token overlap). Need release provenance/evidence and optional probe before a trustworthy fix. **Proven host false-positive; exact torrent payload/playability unverified.**
2. **Config race was real:** `config.rs:436-564` previously unguarded seed read/modify/write; `audit-results/state-final/config/playora/addons_config.json` had Cinemeta only, final2 has all four. **Fixed in this branch, re-test on phone/startup.**
3. **24/64 provider-title probes still couldn't check:** `service.rs:2001-2104` and WP domain rotation; exact errors below. **Proven in this sandbox, unverified on Indian mobile.**
4. **Mixed addon errors remain hidden on partial success:** `service.rs:2058-2072` discards `errs` if any releases exist; `addons/aggregator.rs:125-198` runs up to 15 ID jobs at concurrency four. New `failures` is per provider, not per addon job. **Proven code shape; job-level loss unmeasured.**
5. **Best is still split:** Detail hysteresis `DetailScreen.tsx:191-224`; Play recomputes `App.tsx:2448-2457`, without same `title` option. On 30 simulated arrival permutations from final fixed-title feed we saw **0 mismatches**, so changing it without a failing fixture would violate the test-first gate; structural risk remains. **Unverified on real phone/UI.**
6. **No user language preference through all paths / gross-size Best:** `smartPick.ts:317-470` accepts `preferredLanguage` as a small score bonus, but `rankReleases` uses fixed `languageTier` before it; App Next and Detail often do not pass a language preference. Solo Leveling Best after truthful audio labeling is 6.6 GB 1080p direct, versus 1.7 GB 1080p Hindi torrent with 80 reported seeds. Torrent wins only at >=2 resolution-rank improvement, not huge efficiency improvement. A network-aware tradeoff is needed; do not silently overrule Hindi or start a big torrent on 4G. **Proven ranking behavior, no playback test.**
7. **Health and absence still conflated:** `service.rs:2098-2102` does not record successful empty streams in router; `service.rs:~2855` can return ProvenNone after some variant errored, though trial 2 did not hit a visible false-none on this fixture. `AlternativesResult.checked` cannot separate successful none from `Unknown` (`service.rs:3737-3746`). Negative/dead TTLs at `service.rs:575-610` and cache slices at `sourcePoolCache.ts:21-178`. **Proven code risk; phone frequency unknown.**
8. **Caption critical path:** `src-tauri/src/lib.rs:884-937` can await caption lookup before stream response. Release model `providers/models.rs:293-316` has no per-release caption or audio-evidence provenance. **Proven path/model; latency unmeasured.**

### Exact remaining couldn't-check reasons (verbatim except URL/credential redaction)
- MovieBox, all eight titles: `Provider is temporarily unavailable: HTTP status 403`.
- HDHub4U, all eight titles: `Provider is temporarily unavailable: Blocked (HDHub4U parked (all domains blocked/dead recently))`.
- UHDMovies, all eight titles: `Provider is temporarily unavailable: Blocked (UHDMovies parked (all domains blocked/dead recently))`.

These are not `none` and cannot justify a dead-title verdict. No guessed replacement domains were added. **Do not interpret host-IP success as phone success.** The remaining responder count is four independent direct providers plus the aggregate addon path, not 'all listed providers working'. Dramachi and 4KHDHub often answer zero for a movie; this is not automatically an adapter failure.

## Better control layer and next evidence gate
Preserve working provider parsers and identity/crosswalk logic. Strangle orchestration behind a registry of capabilities/enablement/cost; record terminal per-provider **and per-addon-ID** outcomes (`answered`, verified `none`, `couldn't-check{kind,redacted-verbatim}`, skipped) with byte counts and per-stage latency; breaker health must close on clean empty and never on partial errors. Schedule direct paths first under measured network byte/time budgets; return first playable immediately and enrich aliases/torrents/captions asynchronously. Cache provider slices with coverage and freshness; never negative/dead-cache partial errors. Attach audio evidence/captions/mirrors to individual releases; use one deterministic Best identity for display, Play, Next and download with explicit language and 4G/5G policy inputs. Migration gate: **prove** the 2027 false hit is rejected without losing translated legitimate movie files, prove per-addon error visibility and subtitle delay reduction, test Best/display and efficient copy on actual captured releases, then validate over measured 45–132 KB/s Indian 4G on a real phone. No broad timeout increase or big-bang rewrite is warranted from this host run.

**Tests:** `cargo test --manifest-path playora-core/Cargo.toml --lib` → 301 passed, 4 ignored; TS `tsc --noEmit` passed; `git diff --check` passed. Neither is an Android or playback test.
