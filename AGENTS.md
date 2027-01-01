# Playora — agent rules (core-rebuild)

Written from real failures on this branch. Every rule below broke a build or
the app at least once. Follow them exactly; do not re-derive them.

## Branch and release discipline

- Work on `core-rebuild`. Never merge or push to `main` without the owner's
  explicit ship order, and never without bumping the version first (an
  unbumped merge overwrites the live release tag).
- Collect fixes into one batch, then trigger ONE build. Intermediate commits
  carry `[skip ci]`. Previews are signed APK workflow artifacts only — never
  put a preview in Releases.
- Preview installs beside stable: change ONLY the Gradle `applicationId`.
  Never change the Tauri `identifier` in `tauri.conf.json` or the Kotlin
  namespace (both stay `com.moviebox.gui`); Tauri derives the native project
  path from the identifier and the build dies looking for a missing folder.
- Before any build: list what the user will SEE different, verify each item
  is in the diff, and name promised items that are not in it. An invisible
  speed-only build must be labelled speed-only, never new UI.
- A green build is not a working app. The owner's phone test is the verdict;
  never claim a fix works on device from CI, tests, or probes.

## Cross-branch and upload integrity

- A fix on one branch does not exist on another. Before pushing, diff against
  `main` and the target branch; check build-gating files exist on the target
  (e.g. `src-tauri/capabilities/default.json`, workflow files, version files).
- Files moved between branches with different bases: resolve every relative
  import recursively against the TARGET branch tree (`git ls-tree <target>`)
  plus the pushed set; check named exports, Tauri invoke handlers, and
  `package.json` before pushing.
- Verify every file a workflow references exists on the branch before pushing
  the workflow. Verify the workflow file on the target branch matches local
  before triggering a release — a local-only workflow edit never reaches CI.
- GitHub web upload drops directory paths and duplicate basenames collide.
  Upload per-directory, sequentially, with exact repo paths. Before dispatch,
  verify uploaded blob SHA == local git blob SHA for every changed file;
  matching byte size proves nothing.
- Never fix from a paraphrased CI error report. Read the verbatim job log,
  confirm the cited lines exist in the local file, and confirm blob identity
  before patching or rebuilding. A byte-identical re-upload cannot fix a
  compile error.
- Release asset trim and build matrix must match: if a platform is dropped
  from the release page, drop it from the matrix too.
- Every workflow download gets retries with backoff AND a same-hash fallback
  source on a reliable CDN. Retries alone do not survive a host that 503s
  runner IPs. actions/cache is branch-scoped; only default-branch caches are
  shared. Poll unauthenticated GitHub API at most every 2–3 minutes.

## Rust / Tauri compile traps (CI is the only gate for src-tauri + Kotlin)

- Editions differ per crate: `playora-core` is edition 2024, `src-tauri` is
  edition 2021. Let chains (`if cond && let ...`) are legal in core, rejected
  in src-tauri — use nested `if let` there. Grep `&& let` in `src-tauri/src`
  before pushing. Always check THAT crate's `Cargo.toml` edition and deps,
  not the workspace's.
- A dependency of a dependency is not in scope. Grep every new external crate
  prefix (`log::`, `serde_json::`, …) against that crate's own `Cargo.toml`.
  In src-tauri use `eprintln!` unless the dep is added deliberately.
- Every new async Tauri command returns `Result<T, String>`.
- Tauri invoke argument keys are camelCase in JS (`subjectId`); struct fields
  inside a payload stay snake_case. Grep new invoke calls for snake_case keys.
- Trait methods need the trait imported in the same file (`use tauri::Manager;`
  in the file calling `get_webview_window`, etc.).
- Never hold non-Send values (`scraper::Html`, `Rc`, `RefCell`, lock guards)
  across an `.await` in a future a Tauri command or `tokio::spawn` requires
  Send. Extract owned data in a sync scope, drop before awaiting. Keep the
  compile-time Send assertion for provider futures.
- New struct field: grep EVERY initializer of that struct (including cfg-
  inactive, desktop, and `Err(_)` fallbacks) and update all — the compiler
  only reports cfg-active ones.
- Annotate collections filled only under `#[cfg]` (`Vec<T>`, not `Vec::new()`),
  annotate inferred collections (`HashSet<String>`), and write String-key map
  access / `contains` with explicit `.as_str()` in src-tauri. Dereference
  closure params handed by reference (`&mut V`) before arithmetic.
- Bind or annotate discarded return values (never-type fallback fails).
  Destructure tuples once; clone or borrow when a value is needed after a move.
- Verify every new platform/library/crate method against the exact pinned
  version and receiver type (local registry / build.gradle.kts), never from
  memory of a newer API. Past inventions: `Window.setFrameRate`, zip
  `name() -> &str`, Media3 `setPreferredAudioLabels`.
- Feature-flagged TLS/DNS deps: verify roots in dependency source/lockfile
  (hickory https-ring without webpki-roots = empty CA store = every lookup
  fails on Android). Add a real lookup test through the new path.
- Kotlin: `when` entries take NO trailing comma. After deleting imports,
  grep the whole file for every deleted name. Icons: every PNG under
  `src-tauri/icons/` (and preview icons) must be RGBA — verify
  programmatically, RGB and RGBA look identical.
- Serde: `Option<Vec<T>>` with only `#[serde(default)]` does not tolerate a
  present-but-wrong-type value. PHP-style APIs send `"cast":false` for empty
  lists; list fields from such APIs need a `deserialize_with` treating
  `false` as empty. Parse lists per item; one bad item must not fail the page.
- Run every local check the machine can run (core cargo tests, tsc) before
  calling a step unverifiable; check `~/.cargo/bin` off PATH. State plainly
  what only CI can verify.

## Source-engine truth rules (the core product contract)

- Three states, never collapsed: **answered** / **none** (only on explicit
  fresh zero from every enabled provider) / **couldn't-check** (timeout,
  block, captcha, parked page, region 403, circuit-open). Couldn't-check is
  never none, never negative-cached, never dead-marks a title. Partial or
  empty results must not negative-cache, dead-mark, or trip breakers.
- Dead-title hiding only on fresh all-provider answers with no full copy;
  only movie/first-episode verdicts mark a whole title dead.
- One title, merged sources: any prefix/suffix/regional name variant is the
  same title; seasons never mix; remakes never merge; Part 1 ≠ Part 2;
  fuzzy matches never auto-play.
- Best = efficient size-per-hour copy in the selected language, not the
  biggest file. Direct >4 GB/h loses to a healthy torrent (≥20 seeders).
  Unknown seeders ≠ dead; 0-seeder torrents sink. Junk (samples, trailers,
  packs, <50 MB episode / <100 MB movie, >30 GB) never becomes Best.
- Torrentio later: near-equal direct beats torrent; torrent wins only when
  clearly better (≥2 quality ranks above best direct same language, ≥30
  seeders, sane size/hour) or the only option. Manual pick is never
  overridden by Best, instant-start upgrade, or late providers.
- Audio truth: no "multi/dual" labels anywhere. Show selected language;
  default order Hindi > English > Original; both Hindi and English shown,
  selected prioritised. Never invent a language a source does not have —
  subtitle flags (🇮🇳, ENG SUB) are not audio. Filename is authoritative
  for quality/language/episode over page-wide labels.
- Quality truth: no fake 2160p from `4K`/`DS4K` tokens; year parser must not
  read `1080`/`2160` in quality tokens as a year. MovieBox: one stream = one
  release, manifest `Auto <ceiling>p`, no cloned rows or fabricated sizes.
  CAM never beats WEB-DL at same tier.
- Wrong-episode guards everywhere: exact SxxExx token boundaries (`s01e1`
  must not match S01E10–19), no largest-file guess, no positional episode
  fallback, opaque folder for episode >1 fails instead of serving E01.
- Resolve honesty: a mirror that is a search page, captcha page, archive
  (`.zip/.tar/.rar/.7z`), or wrong-title hit fails fast — never returned as
  an unverified fallback once proven dead/HTML. Playback resolve has a total
  deadline (~12 s; downloads 60 s); fallback switch is visible to the user,
  never a long silent load. Loading UI covers the whole wait with real
  numbers; a refused action needs a working path or a plain reason.
- Race for the best real playable result, not decoration: cache paints
  instantly (fresh 10 min / stale 7 days), couldn't-check keeps the cached
  slice, late refresh merges per provider, stale UI rows are pruned, no-URL
  rows are never Best. Captions load off the critical path; Play never waits
  for subtitles.
- Network classes: Wi-Fi and 5G are unmetered (5G toggle default ON); 4G is
  metered/capped, no auto-upgrade. Start lower, climb gradually by measured
  speed; efficient copy (~700 MB 1080p episode) preferred over bloated
  same-quality copies.
- Provider toggles for all providers; per-addon cooldown on 429/502/timeout
  with Retry-After; addon config writes are locked (a race once deleted
  Torrentio/Meteor/TorrentsDB). UHDMovies/TorrentsDB stay default ON until
  Indian-SIM phone proof says otherwise. No captcha/Cloudflare bypass —
  honest couldn't-check.
- Update flow: check on every app open (stable→stable release,
  preview→preview build, never cross-offered); big Home popup with
  Install/Later; Allow-install button goes directly to this app's
  unknown-sources settings; on return, install resumes. Later is
  session-only. GitHub token for preview artifacts lives on-device only,
  never hardcoded.

## Settled UI behaviour (do not regress)

- Bottom pill Home · Library · Settings, search circle bottom-right, heart
  (Saved) top-right of Home. No Browse tab, no tab-swipe, no row-swipe tab
  navigation. Library = History + Downloads only.
- Toasts are a top banner, never bottom, never eating taps. Green is out;
  white is selection/success; red brand accent stays. Bare back icon, no
  plate. Fake glass only on floating surfaces (translucent fill + thin
  border + highlight, no live blur), never on list items.
- Detail: blended full-screen backdrop, no plate, no three-dot menu; poster →
  title → chips → folded description → compact Play → Sources pill;
  Download + Favourite floating top-right. Mobile column `items-stretch` +
  `w-full min-w-0` (items-center clips many-episode series).
- Source rows: quality · size · audio only (seeders Torrentio-only), approved
  row height — leave rows alone. Simple quality surface (when built):
  480p/720p/1080p rows each with size and language, efficient copy is the
  simple row, provider detail/larger copies in a dropdown for advanced
  users, page not named Sources.
- Download never starts on tap: options sheet first (episode ticks inside),
  slide-to-download, entry appears instantly as Preparing, max 2 active,
  duplicates merged. Only completed downloads bunch by series; active ones
  stay visible. No whole file paths. Notification one action at a time.
- History: long-press delete, NO Clear all anywhere, centred confirmation,
  deleted entries actually clear. Search: one ✕, chips All default, searched
  source never carries into detail/Best.
- Explore brick wall: staggered posters, name small inside poster bottom, no
  tags, nothing outside the card.
- Player: previous look kept, glass only on settings panel; fit/speed carry
  over; back minimises; Next/previous/auto-next stay landscape and prefetch
  during playback; dead link auto-falls back, only all-fail shows a clean
  error with one button. Torrent plays inbuilt on Wi-Fi and mobile data,
  never handed to an external app; stale torrent speed/peers strip clears on
  close/switch. Cancel resets UI launch state immediately and late async
  results are ignored via generation token.
- Preview-only titles hidden; unavailable titles must not show, available
  ones must actually work. No skip intro/outro. PC default player is
  external (MPV/VLC); mobile inbuilt.

## Working agreements

- Verify in code before claiming something is missing or fixed. The owner's
  screen outranks reports; investigate before correcting him.
- Every new mistake gets added to this file with its reason, in the same
  batch as its fix. Progress means the same mistake never repeats.
- Held/declined work stays held until the owner says fix: auto-play toggle,
  silent-torrent decoder fix, slide-to-delete in confirms, year-title bug,
  PC default flip, Hindi audio merge (research only), Blood rewrite, exact
  device-ID counting. Do not re-litigate deferred trade-offs unasked.
