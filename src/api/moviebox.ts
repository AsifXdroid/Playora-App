import { invoke } from '@tauri-apps/api/core'

export type ProviderKind =
  | 'moviebox'
  | 'fourkhdhub'
  | 'dramachi'
  | 'moviesdrive'
  | 'hdhub4u'
  | 'uhdmovies'
  | 'bollyflix'
  | 'addons'
  | 'bdix_circleftp'
  | 'bdix_dhakaflix'

export interface ProviderMediaId {
  provider: ProviderKind
  value: string
}

export interface CanonicalIds {
  imdb?: string
  tmdb?: string
  tvdb?: string
  anilist?: string
  mal?: string
  kitsu?: string
  anidb?: string
}

export interface CatalogItem {
  id: ProviderMediaId
  title: string
  media_type: 'movie' | 'series' | 'anime'
  year: string | null
  poster_url: string | null
  season_count: number | null
  /** Alternate names (AniList synonyms/romaji) for provider matching. */
  alt_titles?: string[]
  ids?: CanonicalIds
}

export interface Episode {
  season: number
  number: number
  title: string | null
  overview: string | null
}

export interface Season {
  number: number
  episodes: Episode[]
}

export interface AudioTrackOption {
  subject_id: string
  language: string
  label: string
}

export interface MediaDetails {
  id: ProviderMediaId
  title: string
  media_type: 'movie' | 'series' | 'anime'
  year: string | null
  description: string | null
  tagline: string | null
  imdb_rating: string | null
  director: string | null
  stars: string | null
  prints: string | null
  audios: string | null
  poster_url: string | null
  duration: string | null
  genres: string[]
  seasons: Season[]
  dubs: AudioTrackOption[]
  alt_titles?: string[]
  ids?: CanonicalIds
}

export interface SourceMirror {
  label: string
  resolver_url: string
  headers: [string, string][]
  direct_file: boolean
}

export interface Release {
  provider: ProviderKind
  filename: string
  quality: string | null
  codec: string | null
  language: string | null
  size_bytes: number | null
  season: number | null
  episode: number | null
  mirrors: SourceMirror[]
  resource_id?: string | null
  /** File index inside a multi-file torrent (Torrentio fileIdx). */
  file_idx?: number | null
  seeders?: number | null
}

export interface SubtitleOption {
  name: string
  url: string
}

export interface AlternativesResult {
  candidates: SwitchCandidate[]
  checked: ProviderKind[]
  /** Providers that errored/timed out — "couldn't check", not "none". */
  unreachable: ProviderKind[]
  /** Verbatim error reasons keyed by provider cache key. */
  provider_errors?: Record<string, string>
  /** Partial errors from individual Stremio addons when another addon answered. */
  addon_errors?: string[]
}

export interface SwitchCandidate {
  provider: ProviderKind
  details: MediaDetails
  releases: Release[]
  confidence: number
}

export interface NoProviderInfo {
  checked: ProviderKind[]
  preview_only: boolean
  unreachable: ProviderKind[]
  unchecked?: ProviderKind[]
}

export interface StreamsResponse {
  releases: Release[]
  subtitles: SubtitleOption[]
  /** Provider actually serving these releases — may differ from the requested one after a switch. */
  served_by: ProviderKind
  /** Provider-scoped subject id on served_by; play_media must use this id. */
  served_id?: string | null
  /** Provider the switch moved away from, when a switch happened. */
  switched_from?: ProviderKind | null
  /** "preview_only" | "no_streams" | "preferred_unreachable", when switched. */
  switch_reason?: string | null
  /** Other providers where a match was found during the switch. */
  alternatives: SwitchCandidate[]
  /** Best match scored 0.70–0.89: never auto-played; ask once inline. */
  pending_candidate?: SwitchCandidate | null
  /** Set when no provider has a playable full-length copy (§6 states). */
  no_provider?: NoProviderInfo | null
}

export interface UiHistoryItem {
  provider: string
  subject_id: string
  title: string
  cover_url: string | null
  stype: number
  release_year: string
  season: number
  episode: number
  timestamp: number
  duration_seconds: number | null
  progress_seconds: number
  percent: number
  formatted_progress: string
  completed: boolean
}

export interface FavoriteItem {
  provider: string
  subject_id: string
  title: string
  cover_url: string | null
  stype: number
  release_year: string
  added_at: number
}

export interface UiDownloadItem {
  id: string
  title: string
  subtitle: string
  downloaded: number
  total: number | null
  percent: number
  bytes_per_second: number
  /** "Preparing" | "Waiting" | "Downloading" | "Paused" | "Completed" | "Failed: …" */
  status: string
  path: string
  cover_url: string | null
  season: number
  episode: number
  is_series: boolean
}

export interface LocalMediaFile {
  title: string
  category: string
  group: string
  path: string
  size_bytes: number
  modified: number
}

export interface UiSettings {
  default_player: string
  active_provider: string
  download_dir: string
  detected_players: string[]
  tv_playlists: string[]
  /** Persisted in config.json; defaults to true when the backend omits it. */
  auto_update: boolean
  /** Epoch seconds of the last update check (0 = never). */
  last_update_check: number
  /** Automatic provider switching (design Part 3 §5). Defaults to true. */
  auto_switch: boolean
  provider_toggles?: Record<string, boolean>
  treat_5g_as_unlimited?: boolean
}

// --- In-app updates (Android first) -------------------------------------
// Source of truth is the GitHub Release of AsifXdroid/Playora-App.
// Android cannot install silently: download only fetches the APK, the
// system installer does the install, and the APK must be signed with the
// same key as the installed app.

export interface AppUpdateInfo {
  current_version: string
  latest_version: string
  tag: string
  notes: string
  apk_url: string | null
  apk_size: number | null
  sha256_url?: string | null
  asset_name?: string | null
  release_url?: string | null
  install_mode?: string
  update_available: boolean
  /** True when the 6h throttle skipped the network check. */
  throttled: boolean
  checked_at: number
}

export interface DownloadedUpdate {
  path: string
  bytes: number
  filename: string
}

export interface InstallUpdateResult {
  /** "launched" | "needs_permission" */
  status: string
  message: string
}

export interface UpdateSettings {
  auto_update: boolean
  last_update_check: number
}

export interface AppUpdateProgress {
  downloaded: number
  total: number
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

export async function searchMedia(query: string, provider?: string): Promise<CatalogItem[]> {
  return invoke<CatalogItem[]>('search_media', { query, provider: provider ?? null })
}

/** Merged Browse feed: all enabled providers together, balanced
 *  round-robin, duplicates merged. `anime` = each provider's real
 *  anime source. */
export async function getMergedBrowseCatalog(
  page = 1,
  anime = false,
): Promise<CatalogItem[]> {
  return invoke<CatalogItem[]>('get_merged_browse_catalog', { page, anime })
}

export async function getMediaDetails(provider: string, id: string): Promise<MediaDetails> {
  return invoke<MediaDetails>('get_media_details', { provider, id })
}

export async function getEpisodeStreams(
  provider: string,
  id: string,
  season: number,
  episode: number,
  siblingIds: string[] = [],
  opts: {
    title?: string | null
    year?: string | null
    mediaType?: string | null
    autoSwitch?: boolean | null
    altTitles?: string[] | null
  } = {},
): Promise<StreamsResponse> {
  return invoke<StreamsResponse>('get_episode_streams', {
    provider,
    id,
    season,
    episode,
    siblingIds,
    title: opts.title ?? null,
    altTitles: opts.altTitles ?? null,
    year: opts.year ?? null,
    mediaType: opts.mediaType ?? null,
    autoSwitch: opts.autoSwitch ?? null,
  })
}

export async function fetchSubtitles(
  provider: string, id: string, season: number, episode: number,
  siblingIds: string[] = [],
  opts: { title?: string | null; year?: string | null; mediaType?: string | null } = {},
): Promise<SubtitleOption[]> {
  return invoke<SubtitleOption[]>('fetch_subtitles', {
    provider, id, season, episode, siblingIds,
    title: opts.title ?? null, year: opts.year ?? null, mediaType: opts.mediaType ?? null,
  })
}

/** All matches for a title across the fallback providers — no auto-play. */
export async function findAlternatives(
  title: string,
  year: string | null,
  mediaType: string,
  season: number,
  episode: number,
  altTitles: string[] = [],
  onlyProviders?: string[],
): Promise<AlternativesResult> {
  return invoke<AlternativesResult>('find_alternatives', {
    title,
    altTitles,
    year: year ?? null,
    mediaType,
    season,
    episode,
    onlyProviders: onlyProviders ?? null,
  })
}

/** Per-title provider pin ("Always use X for this title"). */
export async function setProviderPin(
  title: string,
  year: string | null,
  mediaType: string,
  provider: string,
): Promise<void> {
  return invoke<void>('set_provider_pin', {
    title,
    year: year ?? null,
    mediaType,
    provider,
  })
}

export async function clearProviderPin(
  title: string,
  year: string | null,
  mediaType: string,
): Promise<void> {
  return invoke<void>('clear_provider_pin', {
    title,
    year: year ?? null,
    mediaType,
  })
}

export async function getProviderPin(
  title: string,
  year: string | null,
  mediaType: string,
): Promise<string | null> {
  return invoke<string | null>('get_provider_pin', {
    title,
    year: year ?? null,
    mediaType,
  })
}

export interface PlayerPrefs {
  quality: string
  captions_enabled: boolean
  caption_theme: string
  caption_size: number
  /** Preferred subtitle language as a normalised code ("hi", "en", …).
   * Empty = no preference yet, first subtitle wins. */
  caption_language: string
  brightness: number
  volume: number
  speed: number
  /** Aspect/fit preference: fit | zoom | fill. */
  aspect: string
  auto_next: boolean
  /** Desktop built-in player volume boost, 100 = off, up to 200. */
  volume_boost_pct: number
  /** Desktop built-in player customisation (accent, surface, seek step,
   * filters, caption style…) as JSON. Empty string = defaults. */
  builtin_player_custom: string
}

export async function getPlayerPrefs(): Promise<PlayerPrefs> {
  return invoke<PlayerPrefs>('get_player_prefs')
}

export async function savePlayerPrefs(prefs: PlayerPrefs): Promise<void> {
  return invoke<void>('save_player_prefs', { prefs })
}

export interface PlayerState {
  position_seconds: number
  /** Real media length from the player (0 = unknown yet). */
  duration_seconds: number
  next_requested: boolean
  prev_requested: boolean
  ended: boolean
  /** Android player closed (user closed it; next/prev swaps inside
   * the player). Desktop: false. */
  closed: boolean
  /** "Up next" countdown running — keep polling for next_requested. */
  auto_next_pending: boolean
  /** Android: current source failed (e.g. http_403, network,
   * unsupported). Player stays open on "Trying another source…" —
   * auto-fall back to another source, or call episodeLoadFailed
   * when every source failed. Not consumed on read: dedupe by
   * playback_error_seq. Desktop: false/null/0. */
  playback_failed: boolean
  playback_error_code: string | null
  playback_error_seq: number
  /** In-player prefs as the native Android player last reported them
   * (speed, captions, quality, brightness). Desktop returns the
   * defaults — only apply these on Android. */
  speed: number
  captions_enabled: boolean
  caption_theme: string
  quality: string
  brightness: number
  aspect: string
}

export async function getPlayerState(): Promise<PlayerState> {
  return invoke<PlayerState>('get_player_state')
}

/** Report that the requested next/prev episode (or every fallback
 * source for the current episode) could not load. The Android
 * player stays open and shows a plain-words card with Retry /
 * Stay here. Message must be plain words — never raw error codes. */
export async function episodeLoadFailed(message: string): Promise<void> {
  return invoke<void>('episode_load_failed', { message })
}

export async function saveWatchProgress(
  provider: string,
  subjectId: string,
  season: number,
  episode: number,
  positionSeconds: number,
  durationSeconds: number,
  title?: string,
): Promise<void> {
  return invoke<void>('save_watch_progress', {
    provider,
    subjectId,
    season,
    episode,
    positionSeconds,
    durationSeconds,
    title: title ?? null,
  })
}

export async function playMedia(req: {
  player: string
  provider: string
  subject_id: string
  title: string
  cover_url: string | null
  media_type: string
  year: string | null
  season: number
  episode: number
  release: Release | null
  direct_url: string | null
  subtitle_url: string | null
  resume_seconds?: number | null
  next_season?: number | null
  next_episode?: number | null
  prev_season?: number | null
  prev_episode?: number | null
  auto_next?: boolean
  captions_enabled?: boolean
  caption_theme?: string
  caption_size?: number
  brightness?: number
  volume?: number
  speed?: number
  quality?: string
  aspect?: string
  all_releases?: Release[] | null
  /** Transient in-player chip, e.g. "Upgraded · 1080p". */
  notice?: string | null
}): Promise<string> {
  return invoke<string>('play_media', { req })
}

// --- Chunk 3: Stremio addon presets, magnet intents ---------
export interface UiAddon {
  manifest_url: string
  name: string
  version: string | null
  description: string | null
  enabled: boolean
  provides_stream: boolean
  provides_catalog: boolean
  provides_meta: boolean
  is_core: boolean
}

export async function getAddons(): Promise<UiAddon[]> {
  return invoke<UiAddon[]>('get_addons')
}

export async function installAddonPreset(preset: string): Promise<UiAddon[]> {
  return invoke<UiAddon[]>('install_addon_preset', { preset })
}

export async function removeAddon(manifestUrl: string): Promise<UiAddon[]> {
  return invoke<UiAddon[]>('remove_addon', { manifestUrl })
}

export async function openMagnet(magnetUri: string): Promise<string> {
  return invoke<string>('open_magnet', { magnetUri })
}

// Bug 4: open an https link outside the app (e.g. a Play Store page).
export async function openExternalUrl(url: string): Promise<void> {
  return invoke<void>('open_external_url', { url })
}

export async function startDownload(req: {
  provider: string
  title: string
  is_series: boolean
  season: number
  episode: number
  release: Release
  cover_url?: string | null
  subject_id?: string | null
  year?: string | null
  media_type?: string | null
  /** Ranked downloadable alternatives the backend may fall back to. */
  fallbacks?: Release[]
}): Promise<UiDownloadItem> {
  return invoke<UiDownloadItem>('start_download', { req })
}

export async function getDownloads(): Promise<UiDownloadItem[]> {
  return invoke<UiDownloadItem[]>('get_downloads')
}

export async function pauseDownload(id: string): Promise<void> {
  return invoke<void>('pause_download', { id })
}

export async function retryDownload(id: string): Promise<void> {
  return invoke<void>('retry_download', { id })
}

export async function deleteDownload(id: string, deleteFile = true): Promise<void> {
  return invoke<void>('delete_download', { id, deleteFile })
}

export async function getDownloadedLibrary(): Promise<LocalMediaFile[]> {
  return invoke<LocalMediaFile[]>('get_downloaded_library')
}

export async function deleteLocalFile(path: string): Promise<void> {
  return invoke<void>('delete_local_file', { path })
}

export async function openInFolder(path: string): Promise<void> {
  return invoke<void>('open_in_folder', { path })
}

export async function getHistory(): Promise<UiHistoryItem[]> {
  return invoke<UiHistoryItem[]>('get_history')
}

export async function removeHistoryItem(
  provider: string,
  subjectId: string,
  season: number,
  episode: number,
): Promise<void> {
  // Tauri v2 command args are camelCase on the JS side by default —
  // `subject_id` here made every delete reject (missing `subjectId`),
  // so the entry came straight back. Keep this camelCase.
  return invoke<void>('remove_history_item', {
    provider,
    subjectId,
    season,
    episode,
  })
}

export async function getFavorites(): Promise<FavoriteItem[]> {
  return invoke<FavoriteItem[]>('get_favorites')
}

export async function toggleFavorite(provider: string, details: MediaDetails): Promise<boolean> {
  return invoke<boolean>('toggle_favorite', { provider, details })
}

export async function getSettings(): Promise<UiSettings> {
  return invoke<UiSettings>('get_settings')
}

export async function saveSettings(
  defaultPlayer: string,
  activeProvider: string,
  downloadDir?: string,
  autoSwitch?: boolean,
  providerToggles?: Record<string, boolean>,
  treat5gAsUnlimited?: boolean,
): Promise<void> {
  return invoke<void>('save_settings', {
    defaultPlayer,
    activeProvider,
    downloadDir,
    autoSwitch: autoSwitch ?? null,
    providerToggles: providerToggles ?? null,
    treat5gAsUnlimited: treat5gAsUnlimited ?? null,
  })
}

export async function checkAppUpdate(forced = false): Promise<AppUpdateInfo> {
  return invoke<AppUpdateInfo>('check_app_update', { forced })
}

export async function downloadAppUpdate(
  apkUrl: string,
  expectedSize?: number | null,
  sha256Url?: string | null,
): Promise<DownloadedUpdate> {
  return invoke<DownloadedUpdate>('download_app_update', {
    apkUrl,
    expectedSize: expectedSize ?? null,
    sha256Url: sha256Url ?? null,
  })
}

export async function installAppUpdate(path: string): Promise<InstallUpdateResult> {
  return invoke<InstallUpdateResult>('install_app_update', { path })
}

export async function openInstallSettings(): Promise<void> {
  return invoke<void>('open_install_settings')
}

export async function saveUpdateSettings(autoUpdate: boolean): Promise<UpdateSettings> {
  return invoke<UpdateSettings>('save_update_settings', { autoUpdate })
}

export function formatBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return 'Unknown size'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let val = bytes
  let idx = 0
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024
    idx++
  }
  return `${val.toFixed(idx >= 2 ? 2 : 0)} ${units[idx]}`
}

// --- Tester-only preview channel (core-rebuild branch) -------------------
// Build-time gate: true only in preview builds, where the preview
// workflow sets VITE_MOVIEBOX_PREVIEW=1 before `npm run build`. The
// release workflow never sets it, so release installs never see the
// tester section. Do not gate on version strings.
const previewEnv = (
  import.meta as unknown as { env?: Record<string, string | undefined> }
).env
export const IS_PREVIEW_BUILD: boolean = previewEnv?.VITE_MOVIEBOX_PREVIEW === '1'
/** This preview's build number (GitHub run number), baked in by the
 * preview workflow. 0 in stable/dev builds. */
export const PREVIEW_BUILD_NUMBER: number =
  Number.parseInt(previewEnv?.VITE_PREVIEW_BUILD_NUMBER ?? '', 10) || 0
export const PREVIEW_BUILD_SHA: string = (previewEnv?.VITE_PREVIEW_BUILD_SHA ?? '').slice(0, 7)

export interface PreviewBuildInfo {
  run_number: number
  run_id: number
  head_sha: string
  created_at: string
  artifact_id: number | null
  artifact_name: string | null
  artifact_size_bytes: number | null
  needs_token: boolean
  run_url: string | null
}

/** Latest successful core-rebuild preview build. Token is optional for the check
 * (the run list is public) but required to download the artifact. */
export async function checkPreviewBuild(token?: string | null): Promise<PreviewBuildInfo> {
  return invoke<PreviewBuildInfo>('check_preview_build', { token: token ?? null })
}

/** Download a preview artifact zip and extract the APK inside. Returns the
 * APK path — install it with installAppUpdate. Emits
 * `preview-download-progress` events while downloading. */
export async function downloadPreviewBuild(
  token: string,
  artifactId: number,
): Promise<DownloadedUpdate> {
  return invoke<DownloadedUpdate>('download_preview_build', {
    token,
    artifactId,
  })
}

export async function getPreviewToken(): Promise<string | null> {
  return invoke<string | null>('get_preview_token')
}

export async function savePreviewToken(token: string): Promise<void> {
  return invoke<void>('save_preview_token', { token })
}

export async function clearPreviewToken(): Promise<void> {
  return invoke<void>('clear_preview_token')
}

// --- In-app torrent streaming (librqbit engine, Spike A) -----------------
export interface TorrentStreamInfo {
  stream_url: string
  file_name: string
  file_size_bytes: number
  info_hash: string
  subtitle_url: string | null
}

export interface TorrentStreamStatus {
  active: boolean
  file_name: string | null
  file_size_bytes: number | null
  downloaded_bytes: number
  download_speed_bps: number
  upload_speed_bps: number
  peers_connected: number
  peers_seen: number
  /** "initializing" | "live" | "paused" | "error" | "idle" */
  state: string
}

/** Start streaming a magnet in-app. One stream at a time; starting a new
 * one stops (and deletes) any active stream. Works on Wi-Fi and mobile
 * data — never hand the magnet to an external torrent app. */
export async function startTorrentStream(
  magnet: string,
  choice?: {
    fileIdx?: number | null
    season?: number | null
    episode?: number | null
    durationSeconds?: number | null
    resumeSeconds?: number | null
  },
): Promise<TorrentStreamInfo> {
  return invoke<TorrentStreamInfo>('start_torrent_stream', {
    magnet,
    fileIdx: choice?.fileIdx ?? null,
    season: choice?.season ?? null,
    episode: choice?.episode ?? null,
    durationSeconds: choice?.durationSeconds ?? null,
    resumeSeconds: choice?.resumeSeconds ?? null,
  })
}

/** Stop the active in-app stream and delete everything it downloaded. */
export async function stopTorrentStream(): Promise<void> {
  return invoke<void>('stop_torrent_stream')
}

export async function getTorrentStreamStatus(): Promise<TorrentStreamStatus> {
  return invoke<TorrentStreamStatus>('get_torrent_stream_status')
}

/** True when the device is on Wi-Fi (Android, via the PlayerPlugin).
 * Desktop always returns true. */
export async function isWifiConnected(): Promise<boolean> {
  return invoke<boolean>('is_wifi_connected')
}

export type NetworkType = 'wifi' | '5g' | 'cellular' | 'unknown'

/** "wifi"/"5g" (unmetered — 5G is unlimited, user 2026-12-31),
 * "cellular" (4G mobile data, metered), or "unknown". Unknown
 * must never block playback/downloads. Desktop: "wifi". */
export async function getNetworkType(): Promise<NetworkType> {
  try {
    const t = await invoke<string>('get_network_type')
    return t === 'wifi' || t === '5g' || t === 'cellular' ? t : 'unknown'
  } catch {
    return 'unknown'
  }
}

// --- Desktop embedded player (bundled mpv + JSON IPC) -------------------
// Desktop only: Android's built-in player has its own track picker and
// the backend returns an idle snapshot there.

export interface DesktopTrack {
  id: number
  /** Real language tag from the file; null when untagged (never invented). */
  lang: string | null
  title: string | null
  codec: string | null
  channels: number | null
  selected: boolean
  external: boolean
}

export interface DesktopPlayerTracks {
  running: boolean
  /** True when the mpv bundled in the AppImage/exe is playing. */
  bundled: boolean
  audio: DesktopTrack[]
  subtitles: DesktopTrack[]
  position_seconds: number
  duration_seconds: number
  paused: boolean
  volume: number
  /** True while mpv is stalled filling its cache or seeking. */
  buffering: boolean
}

export async function getDesktopTracks(): Promise<DesktopPlayerTracks> {
  return invoke<DesktopPlayerTracks>('get_desktop_tracks')
}

// --- In-window desktop video (Linux/X11) -----------------------
// The video viewport's rectangle in physical pixels (CSS px *
// devicePixelRatio), plus the full webview size for the backend's
// geometry self-check. Any failure means embedding is unavailable
// (Wayland, geometry mismatch, no X11) and playback falls back to a
// separate mpv window.
export interface VideoViewportRect {
  x: number
  y: number
  width: number
  height: number
  inner_width: number
  inner_height: number
}

/** Create (or reuse) the X11 child window mpv draws into; returns its XID. */
export async function prepareVideoEmbed(rect: VideoViewportRect): Promise<number> {
  return invoke<number>('prepare_video_embed', { rect })
}

/** Move/resize the embedded video window; hide it when scrolled out of view. */
export async function setVideoViewport(
  rect: VideoViewportRect,
  visible: boolean,
): Promise<void> {
  return invoke<void>('set_video_viewport', { rect, visible })
}

/** Destroy the embedded video window. */
export async function destroyVideoEmbed(): Promise<void> {
  return invoke<void>('destroy_video_embed')
}

export async function desktopPlayerControl(
  action: string,
  value?: number,
): Promise<void> {
  return invoke<void>('desktop_player_control', { action, value: value ?? null })
}

// --- Built-in WebView video player (Desktop: HTML5 + hls.js + dashjs + ffmpeg) ---

export interface BuiltinQualityOption {
  label: string
  streamUrl: string
  remuxUrl: string | null
  probeUrl: string | null
  subTrackBase: string | null
  streamKind: 'hls' | 'dash' | 'video' | 'remux'
  isPreview?: boolean
}

export interface BuiltinPlayPayload {
  session_id: number
  backend?: 'libmpv' | 'html5'
  provider: string
  subject_id: string
  title: string
  display_title: string
  cover_url: string | null
  media_type: string
  year: string | null
  season: number
  episode: number
  stream_url: string
  remux_url: string | null
  probe_url: string | null
  sub_track_base: string | null
  subtitle_url: string | null
  stream_kind: 'hls' | 'dash' | 'video' | 'remux'
  is_local: boolean
  is_live: boolean
  resume_seconds: number
  next_season: number | null
  next_episode: number | null
  prev_season: number | null
  prev_episode: number | null
  auto_next: boolean
  quality_options: BuiltinQualityOption[]
}

export interface MpvTrackItem {
  id: number
  kind: string
  title: string
  lang: string
  selected: boolean
}

export interface BuiltinMpvState {
  available: boolean
  active: boolean
  paused: boolean
  buffering: boolean
  eof: boolean
  position: number
  duration: number
  volume: number
  muted: boolean
  speed: number
  sub_visible: boolean
  current_aid: number | null
  current_sid: number | null
  audio_tracks: MpvTrackItem[]
  subtitle_tracks: MpvTrackItem[]
  error: string | null
}

export async function builtinMpvState(): Promise<BuiltinMpvState> {
  return invoke<BuiltinMpvState>('builtin_mpv_state')
}

export async function builtinMpvCommand(action: string, value?: unknown): Promise<void> {
  await invoke('builtin_mpv_command', { action, value: value ?? null })
}

export async function builtinMpvStop(): Promise<void> {
  await invoke('builtin_mpv_stop')
}

export interface SourceHealthSnapshot {
  provider: string
  label: string
  state: 'closed' | 'open' | 'half_open'
  ewma_latency_ms: number
  success_count: number
  failure_count: number
  consecutive_failures: number
  cooldown_remaining_secs: number
  last_error: string | null
}

export async function getSourceHealth(): Promise<SourceHealthSnapshot[]> {
  return invoke<SourceHealthSnapshot[]>('get_source_health')
}

export async function clearHistory(): Promise<void> {
  return invoke<void>('clear_history')
}
