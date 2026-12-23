import {
  torrentProgressStore,
  TorrentActiveSummary,
  TorrentModalProgress,
  TorrentPillProgress,
} from './components/TorrentStatusWidgets'
import React, { Suspense, lazy, useEffect, useMemo, useRef, useState } from 'react'
import { AnimatePresence, MotionConfig, animate, motion, useMotionValue } from 'framer-motion'
import { listen } from '@tauri-apps/api/event'
import {
  AlertTriangle,
  Bell,
  Clock,
  Compass,
  Download,
  Film,
  FolderOpen,
  HardDrive,
  Heart,
  Home,
  Info,
  Layers,
  MoreHorizontal,
  Pause,
  Play,
  RotateCw,
  Search,
  Settings,
  Sliders,
  Subtitles,
  Trash2,
  Tv,
  X,
  Check,
  ArrowUpRight,
  ChevronDown,
} from 'lucide-react'
import {
  AppUpdateInfo,
  AppUpdateProgress,
  builtinMpvStop,
  BuiltinPlayPayload,
  CatalogItem,
  checkAppUpdate,
  checkPreviewBuild,
  clearPreviewToken,
  clearProviderPin,
  deleteDownload,
  deleteLocalFile,
  downloadAppUpdate,
  downloadPreviewBuild,
  FavoriteItem,
  findAlternatives,
  formatBytes,
  getAddons,
  getDownloadedLibrary,
  getDownloads,
  getEpisodeStreams,
  getFavorites,
  getHistory,
  getMergedBrowseCatalog,
  getMediaDetails,
  getPlayerPrefs,
  getPlayerState,
  getDesktopTracks,
  desktopPlayerControl,
  prepareVideoEmbed,
  setVideoViewport,
  destroyVideoEmbed,
  VideoViewportRect,
  DesktopPlayerTracks,
  DesktopTrack,
  getPreviewToken,
  getProviderPin,
  getSettings,
  getTorrentStreamStatus,
  installAddonPreset,
  installAppUpdate,
  IS_PREVIEW_BUILD,
  isTauriRuntime,
  getNetworkType,
  isWifiConnected,
  LocalMediaFile,
  MediaDetails,
  NoProviderInfo,
  openExternalUrl,
  openInFolder,
  openInstallSettings,
  openMagnet,
  pauseDownload,
  playMedia,
  PlayerPrefs,
  PreviewBuildInfo,
  ProviderKind,
  Release,
  removeAddon,
  removeHistoryItem,
  retryDownload,
  savePlayerPrefs,
  savePreviewToken,
  saveSettings,
  saveUpdateSettings,
  saveWatchProgress,
  searchMedia,
  setProviderPin,
  startDownload,
  startTorrentStream,
  stopTorrentStream,
  SubtitleOption,
  SwitchCandidate,
  toggleFavorite,
  TorrentStreamStatus,
  UiAddon,
  UiDownloadItem,
  UiHistoryItem,
} from './api/moviebox'
import apacheLicenseText from './assets/apache-2.0.txt?raw'
import { getMaxRefreshRate, setRefreshRate, type RefreshRateMode } from './api/refreshRate'
import { MOCK_MEDIA } from './data/mockMedia'
import { PosterArt } from './components/PosterArt'
import { GlassCard } from './components/liquid-glass/glass-card'
import { GlassButton } from './components/liquid-glass/glass-button'
import {
  GlassButtonGroup,
  GlassButtonGroupItem,
} from './components/liquid-glass/glass-button-group'
import { GlassTabs } from './components/liquid-glass/glass-tabs'
import {
  GlassDialog,
  GlassDialogClose,
  GlassDialogContent,
  GlassDialogDescription,
  GlassDialogFooter,
  GlassDialogTitle,
} from './components/liquid-glass/glass-dialog'
import {
  GlassDropdownMenu,
  GlassDropdownMenuContent,
  GlassDropdownMenuItem,
  GlassDropdownMenuTrigger,
} from './components/liquid-glass/glass-dropdown-menu'
import { SileoToaster, toast } from './components/sileo-toast'
import { MagneticButton } from './components/beui/magnetic-button'
import { SlideConfirm } from './components/bencho/SlideConfirm'
import { PopInNumber } from './components/PopInNumber'

const BuiltinVideoPlayer = lazy(() =>
  import('./components/BuiltinVideoPlayer').then((m) => ({ default: m.BuiltinVideoPlayer })),
)
import { AppUpdateCard, UpdateNotificationPopup, isNewerVersion } from './components/AppUpdate'
import {
  ProminentBackButton,
  SettingsNote,
  SettingsOptionRow,
  SettingsRow,
  SettingsSection,
  SettingsSubHeader,
  SettingsSwitch,
} from './components/SettingsList'

type Page = 'home' | 'browse' | 'history' | 'downloads' | 'settings'
type BrowseFilter = 'all' | 'movie' | 'series' | 'anime' | 'favorites'

const SPRING_SOFT = { type: 'spring' as const, stiffness: 360, damping: 32, mass: 0.85 }
const SPRING_SNAPPY = { type: 'spring' as const, stiffness: 460, damping: 34, mass: 0.75 }
// transitions.dev 08 page side-by-side tokens (src/index.css): the list ↔
// detail navigation slides + fades over 250ms, same ease. No cross-blur:
// a whole-page filter blur re-rasterizes every frame and hangs phones.
// Direction-aware (item 8): forward slides in from the right and out to
// the left; back slides in from the left and out to the right.
// AnimatePresence passes `custom` (navDir) to the exiting view too, so
// the exit direction follows the navigation, not the direction the view
// entered with.
// GPU-composited page transition (transform + opacity only — no CSS filter
// blur, which forced WebKitGTK & Android WebView to re-rasterize whole
// pages on every animation frame and caused visible snaps/stutter).
const PAGE_VARIANTS = {
  enter: (dir: number) => ({ opacity: 0, x: 24 * dir, scale: 0.992 }),
  center: { opacity: 1, x: 0, scale: 1 },
  exit: (dir: number) => ({ opacity: 0, x: -24 * dir, scale: 0.992 }),
}
const PAGE_VARIANT_TRANSITION = {
  duration: 0.18,
  ease: [0.22, 1, 0.36, 1] as const,
}
// transitions.dev 06 modal tokens (src/index.css): modals scale up from
// 0.96 over 250ms and close faster (150ms) back to 0.96, same ease.
// Used by the confirm dialog and the download options sheet.
const MODAL_TRANSITION = {
  initial: { opacity: 0, scale: 0.96 },
  animate: { opacity: 1, scale: 1 },
  exit: {
    opacity: 0,
    scale: 0.96,
    transition: { duration: 0.15, ease: [0.22, 1, 0.36, 1] as const },
  },
  transition: { duration: 0.25, ease: [0.22, 1, 0.36, 1] as const },
}

const PROVIDERS: { id: ProviderKind; label: string }[] = [
  { id: 'moviebox', label: 'MovieBox' },
  { id: 'fourkhdhub', label: '4KHDHub' },
  { id: 'dramachi', label: 'Dramachi' },
  { id: 'addons', label: 'Stremio' },
]

const providerLabel = (id: string): string =>
  PROVIDERS.find((p) => p.id === id)?.label ?? id

// Real language name for a track tag ("hin" -> "Hindi"); falls back to
// the raw tag. Never invents a language the file does not carry.
const trackLanguageLabel = (track: DesktopTrack): string => {
  if (track.lang) {
    try {
      const name = new Intl.DisplayNames(['en'], { type: 'language' }).of(
        track.lang,
      )
      if (name && name !== track.lang) return name
    } catch {}
    return track.lang.toUpperCase()
  }
  return track.title ?? `Track ${track.id}`
}

const formatClock = (seconds: number): string => {
  const total = Math.max(0, Math.floor(seconds))
  const h = Math.floor(total / 3600)
  const m = Math.floor((total % 3600) / 60)
  const sec = total % 60
  const mm = h > 0 ? String(m).padStart(2, '0') : String(m)
  return `${h > 0 ? `${h}:` : ''}${mm}:${String(sec).padStart(2, '0')}`
}

function mockToCatalog(): CatalogItem[] {
  return MOCK_MEDIA.map((m) => ({
    id: { provider: 'moviebox', value: m.id },
    title: m.title,
    media_type: m.type === 'movie' ? 'movie' : 'series',
    year: String(m.year),
    poster_url: m.posterUrl,
    season_count: m.type === 'movie' ? null : 1,
  }))
}

// True when a release's stream is a MovieBox 15-minute preview: its mirror
// URL carries a /preview/ segment (same signal the backend sort uses), or the
// backend tagged "[Preview]" onto the filename / mirror label. Mirrors
// Release::is_preview() in moviebox-core/src/providers/models.rs — keep the
// two in sync.
const isPreviewRelease = (r: Release): boolean =>
  r.mirrors.some((m) => m.resolver_url.toLowerCase().includes('/preview/')) ||
  r.filename.includes('[Preview]') ||
  r.mirrors.some((m) => m.label.includes('[Preview]'))

// True when a release's stream is a torrent (magnet) — never send it to the
// built-in player. Mirrors Release::is_torrent() in
// moviebox-core/src/providers/models.rs — keep the two in sync.
const isTorrentRelease = (r: Release): boolean =>
  r.mirrors.some((m) => m.resolver_url.startsWith('magnet:')) ||
  r.mirrors.some((m) => m.label.includes('[Torrent]'))

// Why a source cannot be downloaded, in plain words — null when it
// can. Mirrors the backend download worker (spawn_download_worker):
// it uses mirrors[0] only, torrents go through the in-app engine
// (archive files refused), 4KHDHub links are resolved server-side,
// and HLS/DASH has no Android download path (desktop uses ffmpeg).
// Preview copies are never offered as downloads: 15 minutes is not
// the movie. The sheet shows blocked sources disabled with this
// reason instead of starting a download that is doomed to fail.
const ARCHIVE_EXTS = ['rar', 'zip', '7z', 'iso', 'tar', 'gz']
const downloadBlockReason = (r: Release, android: boolean): string | null => {
  if (isPreviewRelease(r)) return 'Only a 15-minute preview, not the full video'
  const mirror = r.mirrors[0]
  const url = mirror?.resolver_url?.trim() ?? ''
  if (!url) return 'No download link for this source'
  const cleanName = r.filename.replace(/\[.*?\]/g, '').trim().toLowerCase()
  if (ARCHIVE_EXTS.some((ext) => cleanName.endsWith(`.${ext}`))) {
    return 'Archive file — it cannot be downloaded as a video'
  }
  if (url.toLowerCase().startsWith('magnet:')) {
    return /xt=urn:(btih|btmh):/i.test(url)
      ? null
      : 'Broken torrent link'
  }
  if (!/^https?:\/\//i.test(url)) return 'No direct download link for this source'
  // 4KHDHub resolver URLs are pages the backend resolves to a direct
  // file, so their shape says nothing about the final stream type.
  if (r.provider !== 'fourkhdhub' && android) {
    const clean = url.split(/[?#]/)[0].toLowerCase()
    if (clean.endsWith('.mpd') || clean.includes('/dash/') || url.toLowerCase().includes('.m3u8')) {
      return 'Streaming-only source — it cannot be downloaded on Android'
    }
  }
  return null
}

// Mobile-friendly file size: most people watch on a phone and prefer
// 2 GB, max 4–5 GB. Torrent/source files are often 50–80 GB — those stay
// reachable but never lead the list, and they never stream over mobile
// data. Unknown size counts as friendly: HTTP streams often report no
// size and are the normal playable copies.
const MOBILE_FRIENDLY_MAX_BYTES = 5 * 1024 * 1024 * 1024
// "142m" / "2h 22m" -> seconds, for bitrate-aware torrent buffering.
const parseDurationSeconds = (d: string | null | undefined): number | null => {
  if (!d) return null
  const h = d.match(/(\d+)\s*h/)
  const m = d.match(/(\d+)\s*m/)
  const total = (h ? Number(h[1]) * 3600 : 0) + (m ? Number(m[1]) * 60 : 0)
  return total > 0 ? total : null
}
// Odometer digit for the torrent countdown: one digit column.
// Unchanged digits keep the same key, so they stay perfectly
// still; a changed digit rolls down out (old) while the new one
// rolls in from above. 14 -> 13: the '1' never moves, only the
// units roll. 10 -> 9: the tens column collapses as its '1' rolls
// away and the units '0' rolls to '9'.
function RollingDigit({
  digit,
  collapseWhenBlank = false,
}: {
  digit: string | null
  collapseWhenBlank?: boolean
}) {
  return (
    <span
      className="relative inline-block h-[1em] overflow-hidden leading-none"
      style={{
        width: collapseWhenBlank && digit === null ? '0em' : '0.62em',
        transition: 'width 0.3s ease-in-out',
      }}
    >
      <AnimatePresence mode="popLayout" initial={false}>
        {digit !== null && (
          <motion.span
            key={digit}
            initial={{ y: '-100%' }}
            animate={{ y: 0 }}
            exit={{ y: '100%' }}
            transition={{ duration: 0.3, ease: 'easeInOut' }}
            className="absolute inset-0 flex items-center justify-center"
          >
            {digit}
          </motion.span>
        )}
      </AnimatePresence>
    </span>
  )
}

// Odometer-style countdown: tens and units are separate rolling
// columns, so only the digit that actually changes moves.
function CountdownOdometer({ value }: { value: number }) {
  const v = Math.max(0, value)
  const tens = v >= 10 ? String(Math.floor(v / 10)) : null
  const units = String(v % 10)
  return (
    <span className="mt-0.5 flex justify-center font-mono text-5xl font-semibold text-white tabular-nums leading-none">
      <RollingDigit digit={tens} collapseWhenBlank />
      <RollingDigit digit={units} />
    </span>
  )
}

// The one loading indicator in the app — the pill loader the user
// chose, always kept SMALL and minimal (compact ~32×15, never the
// big 65×30) everywhere it appears. `inline` puts the label beside
// the pill (rows); otherwise the label sits under it (block loading
// areas). Short label only; the animation does the talking.
function PillLoader({
  label,
  inline = false,
}: {
  label?: string
  inline?: boolean
}) {
  const loader = (
    <span
      aria-hidden="true"
      className="loader loader--sm shrink-0"
    />
  )
  if (label == null) return loader
  if (inline) {
    return (
      <span
        role="status"
        aria-live="polite"
        className="inline-flex items-center gap-2 min-w-0 max-w-full"
      >
        {loader}
        <span className="truncate">{label}</span>
      </span>
    )
  }
  return (
    <div
      role="status"
      aria-live="polite"
      className="flex flex-col items-center justify-center gap-2 py-6 min-w-0"
    >
      {loader}
      <p className="text-xs text-[#8A8F98] text-center max-w-full truncate px-2">
        {label}
      </p>
    </div>
  )
}

// Watch History card — same poster-grid card as Browse/Favorites
// (aspect-[2/3], poster-specular-frame, PosterArt, top badges, hover
// play) plus resume progress and a per-item remove. Real stored
// cover_url only; PosterArt placeholder art when none. No clear-all.
function historyRemainingLabel(item: UiHistoryItem): string | null {
  if (item.completed) return 'Finished'
  if (item.duration_seconds == null || item.duration_seconds <= item.progress_seconds)
    return null
  const remaining = item.duration_seconds - item.progress_seconds
  if (remaining < 60) return '< 1m left'
  if (remaining < 3600) return `${Math.floor(remaining / 60)}m left`
  const h = Math.floor(remaining / 3600)
  const m = Math.floor((remaining % 3600) / 60)
  return m === 0 ? `${h}h left` : `${h}h ${m}m left`
}

function historyWatchedLabel(item: UiHistoryItem): string | null {
  if (!item.timestamp) return null
  const d = new Date(item.timestamp * 1000)
  if (Number.isNaN(d.getTime())) return null
  const today = new Date()
  const sameDay = d.toDateString() === today.toDateString()
  const yesterday = new Date(today)
  yesterday.setDate(today.getDate() - 1)
  if (sameDay) return 'Today'
  if (d.toDateString() === yesterday.toDateString()) return 'Yesterday'
  return d.toLocaleDateString(undefined, {
    day: 'numeric',
    month: 'short',
    year: d.getFullYear() === today.getFullYear() ? undefined : 'numeric',
  })
}

// Downloads page: raw file stems carry pack numbers, quality/codec
// tags and bracketed audio ("18. Black Panther (2018) 1080p BluRay
// [Hindi-English]") — show the clean title with its year, and pull
// the audio out for the second line instead of printing the junk.
function cleanDownloadTitle(raw: string): {
  title: string
  year: string | null
  audio: string | null
} {
  let s = raw.replace(/_/g, ' ')
  // Leading pack number ("18. Black Panther", "18 - Black Panther").
  // The separator must be punctuation, so a real title like "1917"
  // (digits followed by a bare space) is never stripped.
  s = s.replace(/^\s*\d{1,3}[.)-]+/, '')
  const yearMatch = s.match(/\b((?:19|20)\d{2})\b/)
  const year = yearMatch ? yearMatch[1] : null
  // Audio lives in brackets: [Hindi-English], [Hindi DD 5.1].
  let audio: string | null = null
  const audioWords =
    /\b(hindi|english|tamil|telugu|malayalam|kannada|punjabi|dual audio|multi audio|hindi-english|eng-hindi)\b/i
  for (const m of s.matchAll(/\[([^\]]+)\]|\(([^)]+)\)/g)) {
    const inner = (m[1] ?? m[2] ?? '').trim()
    if (inner && audioWords.test(inner)) {
      audio = inner
        .replace(/\s*(DD|DTS|AAC|5\.1|2\.0)\s*/gi, ' ')
        .replace(/\s+/g, ' ')
        .trim()
      break
    }
  }
  // Strip bracketed groups (except a bare year), then quality/codec
  // tags, then tidy up. The year comes out of the title itself — the
  // page shows it as "Title (2018)".
  s = s.replace(/\[[^\]]*\]/g, ' ')
  s = s.replace(/\((?!(?:19|20)\d{2}\b)[^)]*\)/g, ' ')
  // Release group after "~": "Movie 10bit MSubs ~ TombDoc (2018)".
  s = s.replace(/\s*~\s*\S+/g, ' ')
  s = s.replace(
    /\b(2160p|1080p|720p|480p|360p|4k|8k|bluray|blu-ray|brrip|web-dl|webdl|webrip|hdrip|hdcam|dvdrip|hdr|dolby|vision|x264|x265|h\.264|h\.265|hevc|avc|aac|ac3|dts|truehd|dd\+?\s?5\.1|5\.1|2\.0|\d{1,2}bit|esub|subs|[emh]subs|subbed|dubbed|uncut|proper|repack|multi|dual audio|hindi|english|tamil|telugu)\b/gi,
    ' ',
  )
  if (year) {
    s = s.replace(new RegExp(`\\(${year}\\)`), '').replace(new RegExp(`\\b${year}\\b`), '')
  }
  // Trailing release group after "-": "Thor - Ragnarok - TombDoc".
  // Only a group-shaped token (CamelCase hump, or 3+ all-caps/digits) —
  // a plain title word like "War" in "Avengers - Infinity War" must stay.
  s = s.replace(/\s+-\s+([A-Z][a-z]+[A-Z]\w*|[A-Z0-9]{3,})$/, '')
  s = s.replace(/\s{2,}/g, ' ').replace(/\s*[-–—]\s*$/, '').trim()
  return { title: s || raw, year, audio }
}

// Old builds stored raw Rust/OS errors as the download status
// ("Failed: Could not save the downloaded file: No such file or
// directory (os error 2)"); the backend normalises at restore, but a
// live entry can still carry a raw string. Never show "(os error N)".
function displayDownloadStatus(status: string): string {
  if (!status.startsWith('Failed')) return status
  const raw = status.slice('Failed:'.length).trim()
  const low = raw.toLowerCase()
  if (
    low.includes('could not save') ||
    low.includes("couldn't save") ||
    low.includes('no space') ||
    low.includes('storage full') ||
    low.includes('storagefull') ||
    low.includes('os error 28')
  ) {
    return low.includes('no space') ||
      low.includes('storage full') ||
      low.includes('storagefull') ||
      low.includes('os error 28')
      ? "Failed: Couldn't save — your storage may be full"
      : "Failed: Couldn't save the finished file"
  }
  const cleaned = raw.replace(/\s*\(os error \d+\)\s*$/i, '').trim()
  return cleaned ? `Failed: ${cleaned}` : 'Failed'
}

// Queue rows show the status in tight spots (the size line, the
// progress header) — a sentence wraps one word per line there on phone
// width. One-word label for the tight spots; the reason goes on a
// full-width line underneath, shown once.
function shortDownloadStatus(status: string): string {
  if (status === 'Completed') return 'Completed'
  if (status === 'Downloading') return 'Downloading'
  if (status === 'Paused') return 'Paused'
  if (status.startsWith('Failed')) return 'Failed'
  return status
}

function downloadFailureReason(status: string): string | null {
  if (!status.startsWith('Failed')) return null
  const reason = status.slice('Failed:'.length).trim()
  return reason || 'Download failed'
}

// Poster for a download when it carries one; otherwise a quiet
// neutral tile — never a coloured initial tile.
function DownloadTile({ coverUrl, title }: { coverUrl?: string | null; title: string }) {
  if (coverUrl) {
    return (
      <div className="w-11 h-14 rounded-[12px] overflow-hidden poster-specular-frame shrink-0">
        <PosterArt title={title} posterUrl={coverUrl} showOverlayText={false} />
      </div>
    )
  }
  return (
    <div className="w-11 h-14 rounded-[12px] shrink-0 bg-white/5 border border-white/6 flex items-center justify-center">
      <Film className="w-4 h-4 text-[#8A8F98]" />
    </div>
  )
}

// Per-card ••• menu with lazy glass. Idle cards mount NO glass host —
// just a plain solid pill — because dozens of idle glass hosts/canvases
// inside scrolling lists is what hung phones. Tapping the pill mounts
// the real glass menu (the GlassButtonGroup anchor brings the colour,
// so the menu grows out of the button exactly as before) and opens it;
// once the close animation completes it unmounts back to the pill.
// Same size as the group it replaces (sm group: p-0.5 + h-7 item = 32px).
function CardGlassMenu({ label, children }: { label: string; children: React.ReactNode }) {
  const [mounted, setMounted] = useState(false)
  const [open, setOpen] = useState(false)
  const pillRef = useRef<HTMLButtonElement>(null)
  if (!mounted) {
    return (
      <button
        ref={pillRef}
        type="button"
        aria-label={label}
        aria-haspopup="menu"
        aria-expanded={false}
        className="liquid-glass-pill flex h-8 w-8 cursor-pointer items-center justify-center rounded-full text-white outline-none focus-visible:ring-2 focus-visible:ring-white/70"
        onClick={() => {
          setMounted(true)
          // One frame for the anchor to mount and register before the
          // menu morphs out of it.
          requestAnimationFrame(() => setOpen(true))
        }}
      >
        <MoreHorizontal className="w-4 h-4" />
      </button>
    )
  }
  return (
    <GlassDropdownMenu
      over="center"
      tempo="quick"
      open={open}
      onOpenChange={setOpen}
      onOpenChangeComplete={(o) => {
        if (o) return
        setMounted(false)
        // The trigger unmounted with the menu; put focus back on the
        // pill unless the user already moved it somewhere else.
        requestAnimationFrame(() => {
          if (document.activeElement === document.body) {
            pillRef.current?.focus({ preventScroll: true })
          }
        })
      }}
    >
      <GlassButtonGroup size="sm" className="bg-neutral-900 text-white">
        <GlassDropdownMenuTrigger asChild>
          <GlassButtonGroupItem aria-label={label} className="px-0">
            <MoreHorizontal className="w-4 h-4" />
          </GlassButtonGroupItem>
        </GlassDropdownMenuTrigger>
      </GlassButtonGroup>
      <GlassDropdownMenuContent>{children}</GlassDropdownMenuContent>
    </GlassDropdownMenu>
  )
}

function HistoryCard({
  item,
  index,
  selectionMode,
  selected,
  onOpen,
  onPlay,
  onLongPress,
  onToggleSelect,
  onSwipeDelete,
}: {
  item: UiHistoryItem
  index: number
  selectionMode: boolean
  selected: boolean
  onOpen: () => void
  onPlay: () => void
  onLongPress: () => void
  onToggleSelect: () => void
  onSwipeDelete: () => void
}) {
  const timerRef = useRef<number | null>(null)
  const longPressedRef = useRef(false)
  const startPosRef = useRef<{ x: number; y: number } | null>(null)
  // Slide-to-delete (item 12): a horizontal swipe past the threshold
  // slides the card off and deletes it. draggedRef swallows the click
  // that would otherwise fire after the drag ends (and open the title).
  const draggedRef = useRef(false)
  const [exitDir, setExitDir] = useState(0)
  // Rubber-band slide-to-delete: the card's own measured width decides
  // the delete threshold (70% of the width — a nearly full slide).
  // Anything shorter springs back to x:0 on release instead of deleting.
  // x is a MotionValue driven by exactly one animation at a time (the
  // drag while the finger is down, one spring on release) — see the
  // motion.div below.
  const cardRef = useRef<HTMLDivElement | null>(null)
  const [cardWidth, setCardWidth] = useState(200)
  const x = useMotionValue(0)
  useEffect(() => {
    const el = cardRef.current
    if (!el) return
    const measure = () => setCardWidth(el.offsetWidth || 200)
    measure()
    const ro = new ResizeObserver(measure)
    ro.observe(el)
    return () => ro.disconnect()
  }, [])
  const clearTimer = () => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current)
      timerRef.current = null
    }
  }
  const remaining = historyRemainingLabel(item)
  const watched = historyWatchedLabel(item)
  const pct = Math.max(0, Math.min(100, item.percent))
  // Red delete field revealed under the card while it is swiped
  // sideways — no per-card X, just the swipe affordance.
  return (
    <div className="relative rounded-[22px] min-w-0">
      <div className="absolute inset-0 rounded-[22px] bg-rose-500/85 flex items-center justify-between px-4">
        <span className="text-xs font-semibold text-white">Delete</span>
        <span className="text-xs font-semibold text-white">Delete</span>
      </div>
    <motion.div
      ref={cardRef}
      // Only the first screenful animates in (see Browse grid): a long
      // history animating every card at once froze the desktop webview.
      initial={index < 12 ? { opacity: 0, y: 14, scale: 0.96 } : false}
      // x is NOT in the resting animate target on purpose: after a drag
      // ends, framer-motion's animation state would re-assert x:0 through
      // the shared transition (soft spring + up to 0.3s entrance delay)
      // while the drag's own release inertia (velocity-carrying, 750ms
      // decay, bounce at the constraints) also drove x — two springs
      // fighting over one value is what made a partial swipe wobble
      // instead of settling. x is driven only by the drag itself, by the
      // single spring in onDragEnd below, and by the exit here.
      animate={
        exitDir !== 0
          ? { x: exitDir * 420, opacity: 0 }
          : { opacity: 1, y: 0, scale: 1 }
      }
      style={{ x }}
      transition={{ ...SPRING_SOFT, delay: exitDir !== 0 ? 0 : Math.min(index, 10) * 0.03 }}
      whileHover={{ y: -5, scale: 1.02 }}
      whileTap={{ scale: 0.98 }}
      // Slide-to-delete: horizontal drag only (touch-action stays
      // pan-y, so vertical scroll still works). Disabled in select
      // mode, where taps toggle selection.
      // Rubber band: the card follows the finger up to its full width,
      // stretching a little past it (dragElastic), and on release below
      // the delete threshold one critically-damped spring (stiffness
      // 550, damping 45 — damping ratio ~0.96, no overshoot) carries it
      // home with no delay. dragMomentum is off so no flick velocity
      // is carried into the return.
      drag={selectionMode ? false : 'x'}
      dragConstraints={{ left: -cardWidth, right: cardWidth }}
      dragElastic={0.08}
      dragMomentum={false}
      onDragEnd={(_, info) => {
        // Delete ONLY on a nearly full slide: the finger must travel
        // 70% of the card's width. Anything shorter springs back.
        if (Math.abs(info.offset.x) >= cardWidth * 0.7) {
          draggedRef.current = true
          setExitDir(info.offset.x < 0 ? -1 : 1)
          window.setTimeout(onSwipeDelete, 180)
        } else {
          // One spring, no delay, no overshoot — the card settles
          // exactly where it started.
          animate(x, 0, { type: 'spring', stiffness: 550, damping: 45 })
          if (Math.abs(info.offset.x) > 10) {
            draggedRef.current = true
            window.setTimeout(() => {
              draggedRef.current = false
            }, 200)
          }
        }
      }}
      role="button"
      tabIndex={0}
      aria-label={`${item.title}${selectionMode ? (selected ? ', selected' : ', not selected') : ''}`}
      onPointerDown={(e) => {
        if (e.button !== 0 && e.pointerType === 'mouse') return
        longPressedRef.current = false
        startPosRef.current = { x: e.clientX, y: e.clientY }
        clearTimer()
        timerRef.current = window.setTimeout(() => {
          longPressedRef.current = true
          onLongPress()
        }, 420)
      }}
      onPointerMove={(e) => {
        const start = startPosRef.current
        if (start && (Math.abs(e.clientX - start.x) > 10 || Math.abs(e.clientY - start.y) > 10))
          clearTimer()
      }}
      onPointerUp={clearTimer}
      onPointerCancel={clearTimer}
      onContextMenu={(e) => {
        e.preventDefault()
        if (!selectionMode) onLongPress()
      }}
      onClick={() => {
        // A swipe just ended — swallow the click so the title
        // doesn't open after a slide-to-delete drag.
        if (draggedRef.current) {
          draggedRef.current = false
          return
        }
        if (longPressedRef.current) {
          longPressedRef.current = false
          return
        }
        if (selectionMode) onToggleSelect()
        else onOpen()
      }}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault()
          if (selectionMode) onToggleSelect()
          else onOpen()
        }
      }}
      className={`group row-card poster-specular-frame relative aspect-2/3 rounded-[22px] overflow-hidden text-left shadow-2xl cursor-pointer select-none min-w-0 ${
        selected ? 'ring-2 ring-white' : ''
      }`}
    >
      <PosterArt
        title={item.title}
        subtitle={item.stype === 2 ? 'series' : 'movie'}
        year={item.release_year || null}
        posterUrl={item.cover_url}
        showOverlayText={false}
      />
      <div className="absolute top-2.5 inset-x-2.5 flex items-start justify-between gap-2">
        <span className="font-mono text-[10px] uppercase px-2 py-0.5 rounded-full bg-black/70 text-zinc-200 border border-white/10 truncate max-w-[60%]">
          {item.stype === 2 && item.season > 0
            ? `S${String(item.season).padStart(2, '0')}E${String(item.episode).padStart(2, '0')}`
            : item.stype === 2
              ? 'Series'
              : 'Movie'}
        </span>
        {/* No permanent per-card X in normal mode: delete is only via
            long-press to enter select mode (circle/check + header trash).
            The select circle appears only while selectionMode is on;
            otherwise the corner holds the ••• menu. */}
        {selectionMode ? (
          <span
            className={`w-6 h-6 rounded-full border flex items-center justify-center shrink-0 ${
              selected
                ? 'bg-white border-white text-[#0B0E14]'
                : 'border-white/40 bg-black/60 text-transparent'
            }`}
          >
            <Check className="w-3.5 h-3.5" strokeWidth={2.6} />
          </span>
        ) : (
          <div
            className="shrink-0"
            onClick={(e) => e.stopPropagation()}
            onPointerDown={(e) => e.stopPropagation()}
            onContextMenu={(e) => e.stopPropagation()}
          >
            <CardGlassMenu label={`More options for ${item.title}`}>
              <GlassDropdownMenuItem onSelect={onPlay}>
                <Play className="w-4 h-4" />
                Play
              </GlassDropdownMenuItem>
              <GlassDropdownMenuItem destructive onSelect={onSwipeDelete}>
                <Trash2 className="w-4 h-4" />
                Remove from history
              </GlassDropdownMenuItem>
            </CardGlassMenu>
          </div>
        )}
      </div>
      <div className="absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 opacity-0 group-hover:opacity-100 scale-75 group-hover:scale-100 transition-[transform,opacity] duration-300 w-11 h-11 rounded-full bg-white text-[#08090A] flex items-center justify-center shadow-2xl pointer-events-none">
        <Play className="w-4 h-4 fill-current ml-0.5" />
      </div>
      <div className="absolute inset-x-0 bottom-0 bg-linear-to-t from-black/95 via-black/70 to-transparent px-3 pt-8 pb-3 min-w-0">
        <p className="text-sm font-medium text-white leading-snug line-clamp-2 wrap-break-word">
          {item.title}
        </p>
        <p className="font-mono text-[10px] text-zinc-300 truncate mt-1">
          {providerLabel(item.provider)}
          {watched ? ` · ${watched}` : ''}
        </p>
        {item.completed ? (
          <p className="font-mono text-[10px] text-zinc-400">Finished</p>
        ) : remaining ? (
          /* Two short lines, never truncated: the single-line
             "1h 16m left · resume 26:xx" was ~25 mono chars and clipped
             mid-time ("resume 26...") at 2-col card width. Each line
             here is <= 13 chars, so the full resume time always shows. */
          <p className="font-mono text-[10px] leading-relaxed text-zinc-400">
            <span className="block">{remaining}</span>
            <span className="block">resume {formatClock(item.progress_seconds)}</span>
          </p>
        ) : (
          <p className="font-mono text-[10px] text-zinc-400 truncate">{item.formatted_progress}</p>
        )}
        <div className="h-1 rounded-full bg-white/20 overflow-hidden mt-2">
          <div
            className="h-full rounded-full bg-white"
            style={{ width: `${item.completed ? 100 : pct}%` }}
          />
        </div>
      </div>
    </motion.div>
    </div>
  )
}

const isMobileFriendlySize = (r: Release): boolean =>
  r.size_bytes === null || r.size_bytes <= MOBILE_FRIENDLY_MAX_BYTES

// Display order for a release list: mobile-friendly sizes first (best
// quality first, then smallest), huge files after (smallest of the huge
// ones first — closest to usable). Preview copies sink within their
// size group so a full-length copy always leads.
const sortReleasesForDisplay = (rels: Release[]): Release[] =>
  [...rels].sort((a, b) => {
    const aBig = isMobileFriendlySize(a) ? 0 : 1
    const bBig = isMobileFriendlySize(b) ? 0 : 1
    if (aBig !== bBig) return aBig - bBig
    const aPreview = isPreviewRelease(a) ? 1 : 0
    const bPreview = isPreviewRelease(b) ? 1 : 0
    if (aPreview !== bPreview) return aPreview - bPreview
    if (aBig === 0) {
      const score = sourceScore(b) - sourceScore(a)
      if (score !== 0) return score
    }
    const aSize = a.size_bytes ?? Number.MAX_SAFE_INTEGER
    const bSize = b.size_bytes ?? Number.MAX_SAFE_INTEGER
    if (aSize !== bSize) return aSize - bSize
    return qualityRank(b.quality) - qualityRank(a.quality)
  })

// Auto-pick order for a fresh stream list: a full-length HTTP stream first,
// then any non-torrent stream, then whatever is left (a magnet is better
// than nothing — handlePlay routes it to a torrent app instead of the
// player). Never auto-pick a preview or a magnet while a playable stream
// exists. Within a tier, the display order decides, so a mobile-friendly
// size is the default pick instead of an 80 GB file.
const pickRelease = (rels: Release[]): Release | null => {
  const sorted = sortReleasesForDisplay(rels)
  return (
    sorted.find((r) => !isPreviewRelease(r) && !isTorrentRelease(r)) ??
    sorted.find((r) => !isTorrentRelease(r)) ??
    sorted[0] ??
    null
  )
}

// Rank a quality label ("1080p", "720p", "4K", "480p") so a source row can
// show its best picture quality. Unknown labels rank 0, missing ranks -1.
const qualityRank = (q: string | null | undefined): number => {
  if (!q) return -1
  const s = q.toLowerCase()
  if (s.includes('2160') || s.includes('4k') || s.includes('uhd')) return 2160
  const m = s.match(/(\d{3,4})\s*p/)
  return m ? parseInt(m[1], 10) : 0
}

// Settings quality caps playback quality: "Data saver" (480p) must win
// over a 1080p release, otherwise the setting does nothing. "auto" (or an
// unknown label) leaves the release quality as picked.
const cappedQuality = (
  releaseQuality: string | null | undefined,
  pref: string,
): string => {
  if (!pref || pref === 'auto') return releaseQuality ?? 'auto'
  if (!releaseQuality) return pref
  return qualityRank(pref) < qualityRank(releaseQuality) ? pref : releaseQuality
}

// Subtitle language, normalised to a short code ("hi", "en", "ta", …)
// from a subtitle's display name ("Hindi", "English [SDH]", "hin").
// Unknown names pass through cleaned and lowercased, so an exact-name
// match still works when both sides use the same wording.
const normalizeSubtitleLang = (name: string): string => {
  const clean = name
    .toLowerCase()
    .replace(/\[[^\]]*\]/g, '')
    .replace(/\([^)]*\)/g, '')
    .replace(/[^a-z]/g, '')
  const known: Record<string, string> = {
    hindi: 'hi', hin: 'hi', hi: 'hi',
    english: 'en', eng: 'en', en: 'en',
    tamil: 'ta', tam: 'ta', ta: 'ta',
    telugu: 'te', tel: 'te', te: 'te',
    malayalam: 'ml', mal: 'ml', ml: 'ml',
    kannada: 'kn', kan: 'kn', kn: 'kn',
    punjabi: 'pa', pan: 'pa', pa: 'pa',
    bengali: 'bn', ben: 'bn', bn: 'bn',
    marathi: 'mr', mar: 'mr', mr: 'mr',
    urdu: 'ur', urd: 'ur', ur: 'ur',
    gujarati: 'gu', guj: 'gu', gu: 'gu',
    spanish: 'es', spa: 'es', es: 'es',
    french: 'fr', fre: 'fr', fra: 'fr', fr: 'fr',
    german: 'de', ger: 'de', deu: 'de', de: 'de',
    portuguese: 'pt', por: 'pt', pt: 'pt',
    arabic: 'ar', ara: 'ar', ar: 'ar',
    japanese: 'ja', jpn: 'ja', ja: 'ja',
    korean: 'ko', kor: 'ko', ko: 'ko',
    chinese: 'zh', chi: 'zh', zho: 'zh', zh: 'zh',
    russian: 'ru', rus: 'ru', ru: 'ru',
  }
  return known[clean] ?? clean
}

// Pick the subtitle for a new title/episode: the remembered language
// first (the one he picked last time), else the first subtitle in the
// list, exactly as before. Never invents a subtitle — null when the
// list is empty. The remembered language is kept even when it has no
// match here, so the next title that has it still gets it.
const pickSubtitleForPrefs = (
  subs: SubtitleOption[],
  captionLanguage: string,
): SubtitleOption | null => {
  if (subs.length === 0) return null
  const want = captionLanguage.trim().toLowerCase()
  if (want) {
    const match = subs.find((s) => normalizeSubtitleLang(s.name) === want)
    if (match) return match
  }
  return subs[0]
}

// Best release of a source for display: the highest-quality full-length
// one, else the highest-quality release overall.
const bestRelease = (rels: Release[]): Release | null => {
  let best: Release | null = null
  for (const r of rels) {
    if (!best) {
      best = r
      continue
    }
    const full = isPreviewRelease(r) ? 0 : 1
    const bestFull = isPreviewRelease(best) ? 0 : 1
    if (
      full > bestFull ||
      (full === bestFull && qualityRank(r.quality) > qualityRank(best.quality))
    ) {
      best = r
    }
  }
  return best
}

// Audio languages a source actually offers, in order of trust: the
// releases' own language tags, then the title's dub options on that
// provider, then the provider's free-form "Audios:" metadata (short
// lists only). Never invented — empty when nothing is known.
const sourceAudios = (rels: Release[], d: MediaDetails | null): string[] => {
  const langs: string[] = []
  for (const r of rels) {
    if (r.language && !langs.includes(r.language)) langs.push(r.language)
  }
  if (langs.length === 0 && d) {
    for (const dub of d.dubs) {
      if (dub.language && !langs.includes(dub.language)) langs.push(dub.language)
    }
  }
  if (langs.length === 0 && d?.audios && d.audios.length <= 40) {
    for (const part of d.audios.split(',')) {
      const t = part.trim()
      if (t && t.length <= 20 && !langs.includes(t)) langs.push(t)
    }
  }
  return langs
}

// One grey meta line for a source row: "1080p · Hindi, English".
// Empty when the source has no streams at all.
// Best-source score for the all-sources compare view: full-length
// first, then picture quality, then a phone-friendly size (2–5 GB is
// the sweet spot; huge files sink, unknown size is neutral — HTTP
// streams often report none). Direct streams edge out torrents at
// equal quality/size because they start instantly.
const sourceScore = (r: Release): number => {
  let score = isPreviewRelease(r) ? 0 : 100000
  // Phone-first: 1080p is the sweet spot. Above 1080p earns nothing
  // extra — a 2160p copy must never beat a good 1080p on resolution
  // alone (it costs more data/decode on a phone for no visible gain),
  // so it carries a small penalty instead of a bonus. It can still
  // win on language, seeders, or a much better size.
  score += Math.min(qualityRank(r.quality), 1080) * 10
  if (qualityRank(r.quality) > 1080) score -= 250
  if (!isTorrentRelease(r)) score += 500
  // Seeders: a dead swarm (0 seeds) sinks below everything playable;
  // healthy swarms edge ahead. Unknown seeders stay neutral.
  if (r.seeders !== null && r.seeders !== undefined) {
    if (r.seeders === 0) score -= 50000
    else score += Math.min(900, Math.log10(r.seeders + 1) * 300)
  }
  if (r.language?.toLowerCase().includes('hindi')) score += 700
  const size = r.size_bytes
  if (size !== null && size > 0) {
    const gb = size / (1024 * 1024 * 1024)
    // Within the sweet spot, smaller is mildly better (less data,
    // faster start): a 2 GB 1080p edges a 3.84 GB 2160p.
    if (gb >= 1.5 && gb <= 5) score += 1400 - (gb - 1.5) * 60
    else if (gb < 1.5) score += 500
    else score -= Math.min(6000, (gb - 5) * 300)
  }
  return score
}

const bestOverallRelease = (groups: Release[][]): Release | null => {
  let best: Release | null = null
  for (const rels of groups) {
    for (const r of rels) {
      if (!best || sourceScore(r) > sourceScore(best)) best = r
    }
  }
  return best
}

// Release choices in display order (mobile-friendly sizes first), with
// huge files folded behind a "Show larger files" toggle so an 80 GB
// copy never leads the list but stays one tap away. When EVERY release
// is huge (e.g. 4KHDHub 10–82 GB) only the smallest few lead and the
// rest fold behind the same toggle — never a wall of huge rows.
// Module-level on purpose (see SettingsList) — no remount/focus theft.
function ReleaseOptions({
  releases,
  selectedRelease,
  onPick,
  bestReleaseRef = null,
}: {
  releases: Release[]
  selectedRelease: Release | null
  onPick: (rel: Release) => void
  /** The single best source across ALL providers — badged "Best". */
  bestReleaseRef?: Release | null
}) {
  const [showBig, setShowBig] = useState(false)
  const [showAll, setShowAll] = useState(false)
  const sorted = sortReleasesForDisplay(releases)
  const friendlyAll = sorted.filter(isMobileFriendlySize)
  // Fold long lists (Torrentio can return 100+): first rows are the
  // best-sorted ones; the rest stay one tap away so the page is fast
  // and never a wall of rows. The selected/best row is always shown.
  const FOLD_AT = 6
  const mustShow = friendlyAll.filter(
    (r) => r === selectedRelease || r === bestReleaseRef,
  )
  const friendly =
    showAll || friendlyAll.length <= FOLD_AT
      ? friendlyAll
      : [...friendlyAll.slice(0, FOLD_AT), ...mustShow.filter((r) => !friendlyAll.slice(0, FOLD_AT).includes(r))]
  const big = sorted.filter((r) => !isMobileFriendlySize(r))
  // No friendly sizes at all: lead with the smallest few big files,
  // fold the rest. Selected/best big rows always stay visible.
  const BIG_LEAD = 3
  const bigLead =
    friendlyAll.length === 0
      ? [
          ...big.slice(0, BIG_LEAD),
          ...big
            .slice(BIG_LEAD)
            .filter((r) => r === selectedRelease || r === bestReleaseRef),
        ]
      : []
  const bigFolded = big.filter((r) => !bigLead.includes(r))
  const row = (rel: Release, idx: number) => {
    const active = selectedRelease === rel
    const label = rel.mirrors[0]?.label ?? rel.provider
    return (
      <button
        key={`${rel.filename}-${idx}`}
        onClick={() => onPick(rel)}
        className={`w-full text-left p-2.5 rounded-[14px] border transition-colors flex items-center justify-between ${
          active
            ? 'bg-white/12 border-white/50 text-white shadow-[0_0_0_1px_rgba(255,255,255,0.35),0_0_18px_rgba(255,255,255,0.15)]'
            : 'bg-white/2 border-white/6 text-zinc-300 hover:bg-white/6'
        }`}
      >
        <div className="min-w-0 pr-2">
          <div className="flex items-center gap-2">
            <span className="font-mono text-xs font-semibold">{rel.quality ?? 'Auto'}</span>
            {isPreviewRelease(rel) && (
              <span className="text-[10px] text-amber-300 shrink-0">Preview</span>
            )}
            {isTorrentRelease(rel) && (
              <span className="text-[10px] text-[#8A8F98] shrink-0">Torrent</span>
            )}
            {rel === bestReleaseRef && (
              <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-white/15 text-white shrink-0">
                Best
              </span>
            )}
            {active && (
              <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-white text-black font-semibold shrink-0">
                Playing
              </span>
            )}
            <span className="text-[11px] text-[#8A8F98] truncate min-w-0">{label}</span>
          </div>
          <p className="font-mono text-[10px] text-[#8A8F98] mt-0.5 truncate">
            {rel.codec ?? 'Stream'} · {formatBytes(rel.size_bytes)}
            {rel.language ? ` · ${rel.language}` : ''}
            {rel.seeders !== null && rel.seeders !== undefined
              ? ` · ${rel.seeders} seeds`
              : ''}
          </p>
        </div>
        {active && (
          <span className="w-5 h-5 rounded-full bg-white flex items-center justify-center shrink-0">
            <Check className="w-3.5 h-3.5 text-black" />
          </span>
        )}
      </button>
    )
  }
  return (
    <div className="space-y-1.5">
      {friendly.map(row)}
      {friendlyAll.length > FOLD_AT && (
        <button
          onClick={() => setShowAll((v) => !v)}
          className="w-full text-left px-2.5 py-2 rounded-[14px] text-[11px] text-[#8A8F98] hover:text-white hover:bg-white/4 transition-colors flex items-center justify-between"
        >
          <span>
            {showAll ? 'Show fewer' : `Show all ${friendlyAll.length} options`}
          </span>
          <ChevronDown
            className={`w-3.5 h-3.5 shrink-0 transition-transform ${showAll ? 'rotate-180' : ''}`}
          />
        </button>
      )}
      {bigLead.map((rel, idx) => row(rel, friendly.length + idx))}
      {bigFolded.length > 0 && (
        <button
          onClick={() => setShowBig((v) => !v)}
          className="w-full text-left px-2.5 py-2 rounded-[14px] text-[11px] text-[#8A8F98] hover:text-white hover:bg-white/4 transition-colors flex items-center justify-between"
        >
          <span>
            {showBig
              ? 'Hide larger files'
              : `Show larger files (${bigFolded.length}) — ${formatBytes(bigFolded[0].size_bytes)} and up`}
          </span>
          <ChevronDown
            className={`w-3.5 h-3.5 shrink-0 transition-transform ${showBig ? 'rotate-180' : ''}`}
          />
        </button>
      )}
      {showBig &&
        bigFolded.map((rel, idx) =>
          row(rel, friendly.length + bigLead.length + idx),
        )}
    </div>
  )
}

// ONE all-sources compare view: every provider's options in a single
// list — quality, size, language — so the user can compare and choose
// without the old options vanishing on switch. The best source overall
// (full-length, good quality, right size) is badged and its group
// leads; everything else stays folded (long lists + huge files).
// Tapping a row in another provider switches to that exact source and
// keeps the previous provider in the list. Never invents data: only
// known quality/size/language are shown.
function AllSourcesCompare({
  currentProvider,
  currentReleases,
  currentDetails,
  candidates,
  selectedRelease,
  pinnedProvider,
  loading,
  onPickCurrent,
  onPickCandidate,
  onTogglePin,
}: {
  currentProvider: string
  currentReleases: Release[]
  currentDetails: MediaDetails | null
  candidates: SwitchCandidate[]
  selectedRelease: Release | null
  pinnedProvider: string | null
  loading: boolean
  onPickCurrent: (rel: Release) => void
  onPickCandidate: (cand: SwitchCandidate, rel: Release) => void
  onTogglePin: (cand: SwitchCandidate) => void
}) {
  const best = bestOverallRelease([
    currentReleases,
    ...candidates.map((c) => c.releases),
  ])
  const groups: {
    key: string
    provider: string
    releases: Release[]
    details: MediaDetails | null
    cand: SwitchCandidate | null
  }[] = [
    {
      key: `current-${currentProvider}`,
      provider: currentProvider,
      releases: currentReleases,
      details: currentDetails,
      cand: null,
    },
    ...candidates.map((cand) => ({
      key: `${cand.provider}-${cand.details.id.value}`,
      provider: cand.provider as string,
      releases: cand.releases,
      details: cand.details,
      cand,
    })),
  ]
  // Group with the best source first, then the playing group, then rest.
  const rank = (g: (typeof groups)[number]) =>
    best && g.releases.includes(best) ? 0 : g.cand === null ? 1 : 2
  const ordered = [...groups].sort((a, b) => rank(a) - rank(b))
  // Providers start folded — one clean header row each; tap to expand
  // that provider's quality options, tap again to fold. One open at a
  // time so the list never becomes a wall. The Best suggestion stays
  // visible above the folded providers, no unfolding needed.
  const [expandedKey, setExpandedKey] = useState<string | null>(null)
  const bestGroup = best ? ordered.find((g) => g.releases.includes(best)) : null
  const pickBest = () => {
    if (!best || !bestGroup) return
    if (bestGroup.cand) onPickCandidate(bestGroup.cand, best)
    else onPickCurrent(best)
  }
  return (
    <div className="space-y-2">
      {best && bestGroup && (
        <button
          onClick={pickBest}
          className="w-full text-left p-3 rounded-[16px] border border-white/25 bg-white/[0.07] hover:bg-white/11 active:bg-white/[0.14] transition-colors flex items-center justify-between gap-3 min-w-0"
        >
          <span className="min-w-0">
            <span className="flex items-center gap-2 min-w-0">
              <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-white/15 text-white shrink-0">
                Best
              </span>
              <span className="font-mono text-xs font-semibold text-white truncate">
                {providerLabel(bestGroup.provider)} · {best.quality ?? 'Auto'}
              </span>
              {best === selectedRelease && (
                <span className="text-[10px] text-white shrink-0">Playing</span>
              )}
            </span>
            <span className="block font-mono text-[10px] text-[#8A8F98] mt-1 truncate">
              {formatBytes(best.size_bytes)}
              {best.language ? ` · ${best.language}` : ''}
              {best.seeders !== null && best.seeders !== undefined
                ? ` · ${best.seeders} seeds`
                : ''}
              {isTorrentRelease(best) ? ' · Torrent' : ''}
            </span>
          </span>
          {best === selectedRelease ? (
            <Check className="w-4 h-4 text-white shrink-0" />
          ) : (
            <span className="text-[11px] text-white shrink-0">Use this</span>
          )}
        </button>
      )}
      {ordered.map((g) => {
        const audios = sourceAudios(g.releases, g.details)
        const groupBest = bestRelease(g.releases)
        const isCurrent = g.cand === null
        const expanded = expandedKey === g.key
        return (
          <div
            key={g.key}
            className={`rounded-[16px] border overflow-hidden ${
              isCurrent
                ? 'bg-white/6 border-white/45 shadow-[0_0_0_1px_rgba(255,255,255,0.3),0_0_22px_rgba(255,255,255,0.12)]'
                : 'bg-white/2 border-white/6'
            }`}
          >
            {/* Folded header: name + badges, summary below, arrow right.
                Whole row is the tap target; summary truncates so a long
                audio list can never overlap the provider name. */}
            <button
              onClick={() => setExpandedKey(expanded ? null : g.key)}
              aria-expanded={expanded}
              className="w-full min-h-[52px] px-3 py-2.5 text-left flex items-center justify-between gap-3 hover:bg-white/4 active:bg-white/6 transition-colors min-w-0"
            >
              <span className="min-w-0 flex-1">
                <span className="flex items-center gap-2 min-w-0">
                  {isCurrent && (
                    <span className="w-1.5 h-5 rounded-full bg-white shrink-0" />
                  )}
                  <span className="text-sm font-bold tracking-wide text-white shrink-0">
                    {providerLabel(g.provider)}
                  </span>
                  {isCurrent && (
                    <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-white text-black font-semibold shrink-0">
                      Playing
                    </span>
                  )}
                  {groupBest && (
                    <span
                      className={`text-[10px] shrink-0 ${
                        isPreviewRelease(groupBest) ? 'text-amber-300' : 'text-white'
                      }`}
                    >
                      {isPreviewRelease(groupBest) ? 'Preview only' : 'Full'}
                    </span>
                  )}
                  {best && g.releases.includes(best) && (
                    <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-white/15 text-white shrink-0">
                      Best inside
                    </span>
                  )}
                </span>
                <span className="block text-[11px] text-[#8A8F98] truncate mt-0.5">
                  {isCurrent && selectedRelease
                    ? `${selectedRelease.quality ?? 'Auto'} · ${formatBytes(selectedRelease.size_bytes)}`
                    : groupBest?.quality ?? ''}
                  {audios.length > 0 ? ` · ${audios.join(', ')}` : ''}
                  {g.releases.length > 0
                    ? ` · ${g.releases.length} option${g.releases.length === 1 ? '' : 's'}`
                    : ' · No streams'}
                </span>
              </span>
              <ChevronDown
                className={`w-4 h-4 text-[#8A8F98] shrink-0 transition-transform ${expanded ? 'rotate-180' : ''}`}
              />
            </button>
            {expanded && (
              <div className="pl-5 pr-2.5 pb-2.5 border-t border-white/5 pt-2.5">
                {g.releases.length > 0 ? (
                  <ReleaseOptions
                    releases={g.releases}
                    selectedRelease={isCurrent ? selectedRelease : null}
                    bestReleaseRef={best}
                    onPick={(rel) =>
                      g.cand ? onPickCandidate(g.cand, rel) : onPickCurrent(rel)
                    }
                  />
                ) : (
                  <p className="text-xs text-[#8A8F98] px-0.5">No streams found.</p>
                )}
                {g.cand && (
                  <button
                    onClick={() => onTogglePin(g.cand as SwitchCandidate)}
                    className="mt-1.5 px-0.5 py-1 text-[11px] text-[#8A8F98] hover:text-white transition-colors"
                  >
                    {pinnedProvider === g.provider
                      ? `Pinned to ${providerLabel(g.provider)} — tap to remove`
                      : `Always use ${providerLabel(g.provider)} for this title`}
                  </button>
                )}
              </div>
            )}
          </div>
        )
      })}
      {loading && (
        <p className="text-xs text-[#8A8F98] px-0.5 py-1">
          <PillLoader inline label="Checking sources…" />
        </p>
      )}
      {!loading && candidates.length === 0 && (
        <p className="text-xs text-[#8A8F98] px-0.5 py-1">
          No other providers found for this title.
        </p>
      )}
    </div>
  )
}

// One detail-page picker row: label left, current choice + chevron
// right, tap to expand the choices inline below. Module-level on
// purpose (see SettingsList) — no remount/focus theft.
// localStorage key for the update version the user dismissed with "Not now".
// A dismissal only hides that one version: a later check that finds a newer
// latest_version no longer matches, so the notice comes back on its own.
const DISMISSED_UPDATE_KEY = 'moviebox.dismissed_update_version'
const UPDATE_NOTIFICATIONS_KEY = 'moviebox.update_notifications'
const INSTALLED_PREVIEW_KEY = 'moviebox.installed_preview_run'

// Anonymous install counter — one +1 per install, so the total is roughly
// "how many people opened Playora". Free, no account, no key: the endpoint
// is countapi.mileshilliard.com, the open-source successor to countapi.xyz
// (countapi.xyz itself is dead since 2024; counterapi.dev v1 returns 410
// and v2 needs an API key — both checked live 2026-12-15). Nothing
// personal is sent: no device id, no user data, just a GET that bumps the
// public key below. Read the total any time (no login) at
// https://countapi.mileshilliard.com/api/v1/get/playora-installs — the key
// is public, so anyone who knows its name could bump it: treat the number
// as approximate and cross-check it against GitHub release download counts.
const INSTALL_COUNTED_KEY = 'moviebox.install_counted_v1'
const INSTALL_COUNTER_URL = 'https://countapi.mileshilliard.com/api/v1/hit/playora-installs'

// Titles proven unplayable on every provider — dropped from the
// lists so a dead card never shows again (the user's rule: if a
// title is unavailable it must not show in the list). One timestamp
// covers the whole list; entries older than 7 days are forgotten, so
// a title can be re-checked later instead of staying hidden forever
// on the strength of one bad day.
const DEAD_TITLES_KEY = 'moviebox.dead_titles_v1'
const DEAD_TITLES_TTL_MS = 7 * 24 * 60 * 60 * 1000
const DEAD_TITLES_MAX = 200

function loadDeadTitles(): Set<string> {
  try {
    const raw = window.localStorage.getItem(DEAD_TITLES_KEY)
    if (!raw) return new Set()
    const parsed: unknown = JSON.parse(raw)
    if (!parsed || typeof parsed !== 'object') return new Set()
    const { at, keys } = parsed as { at?: unknown; keys?: unknown }
    if (typeof at !== 'number' || Date.now() - at > DEAD_TITLES_TTL_MS) {
      window.localStorage.removeItem(DEAD_TITLES_KEY)
      return new Set()
    }
    if (!Array.isArray(keys)) return new Set()
    return new Set(keys.filter((k): k is string => typeof k === 'string'))
  } catch {
    return new Set()
  }
}

function saveDeadTitles(titles: Set<string>) {
  try {
    window.localStorage.setItem(
      DEAD_TITLES_KEY,
      JSON.stringify({ at: Date.now(), keys: [...titles].slice(0, DEAD_TITLES_MAX) }),
    )
  } catch {
    // ignore — the in-memory set still filters this session
  }
}

const deadTitleKey = (item: CatalogItem) => `${item.id.provider}:${item.id.value}`

// Poster-wall snapshot (preview: instant open). Last browse/anime
// lists are saved to localStorage and seeded on launch so the first
// frame already shows posters; the normal fetch still runs behind
// them (stale-while-revalidate) because loaded refs stay unset.
const BROWSE_SNAPSHOT_KEY = 'moviebox.browse_snapshot_v1'
const ANIME_SNAPSHOT_KEY = 'moviebox.anime_snapshot_v1'
const SNAPSHOT_MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000

function loadCatalogSnapshot(key: string): CatalogItem[] {
  try {
    const raw = window.localStorage.getItem(key)
    if (!raw) return []
    const parsed: unknown = JSON.parse(raw)
    if (!parsed || typeof parsed !== 'object') return []
    const { at, items } = parsed as { at?: unknown; items?: unknown }
    if (typeof at !== 'number' || Date.now() - at > SNAPSHOT_MAX_AGE_MS) return []
    if (!Array.isArray(items)) return []
    const dead = loadDeadTitles()
    return items.filter(
      (i): i is CatalogItem =>
        !!i &&
        typeof i === 'object' &&
        typeof (i as CatalogItem).title === 'string' &&
        !!(i as CatalogItem).id &&
        typeof (i as CatalogItem).id.provider === 'string' &&
        typeof (i as CatalogItem).id.value === 'string' &&
        !dead.has(deadTitleKey(i as CatalogItem)),
    )
  } catch {
    return []
  }
}

function saveCatalogSnapshot(key: string, items: CatalogItem[]) {
  try {
    if (items.length === 0) return
    window.localStorage.setItem(
      key,
      JSON.stringify({ at: Date.now(), items: items.slice(0, 60) }),
    )
  } catch {
    // ignore — snapshot is a speed bonus, never required
  }
}

// localStorage key for the smooth-scrolling mode (Track 1, Advanced).
// Persisted locally because the native set_refresh_rate command (Kotlin
// track) may not exist yet — a failed apply falls back to 'auto'.
const REFRESH_RATE_KEY = 'moviebox.refresh_rate'

// Track 1 Settings redesign: sub-screens inside the Settings view. Local
// state only — the Page type and bottom nav are untouched, except Watch
// History which navigates to the existing 'history' page.
// (Post-1.1.0 cleanup: the 'provider', 'speed', 'quality' and
// 'subtitles' drill-ins were removed — those options live only in
// the video player's own settings panel now.)
type SettingsView =
  | 'main'
  | 'player'
  | 'addons'
  | 'favorites'
  | 'storage'
  | 'updates'
  | 'advanced'
  | 'about'
  | 'tester'
  | 'licences'

function formatPlayerName(id: string): string {
  switch (id.toLowerCase()) {
    case 'builtin':
      return 'Built-in player'
    case 'mpv':
      return 'MPV'
    case 'vlc':
      return 'VLC'
    default:
      return id.toUpperCase()
  }
}

// Defaults for player prefs passed to native playback. Persisted via the
// backend get_player_prefs / save_player_prefs commands when available.
const DEFAULT_PLAYER_PREFS: PlayerPrefs = {
  quality: 'auto',
  captions_enabled: true,
  caption_theme: 'default',
  caption_size: 100,
  caption_language: '',
  brightness: -1,
  volume: 1.0,
  speed: 1.0,
  auto_next: true,
  volume_boost_pct: 100,
  builtin_player_custom: '',
}

export default function App() {
  const inTauri = isTauriRuntime()
  const isAndroid =
    typeof navigator !== 'undefined' &&
    (/Android/i.test(navigator.userAgent) ||
      (typeof window !== 'undefined' &&
        new URLSearchParams(window.location.search).get('mobile') === '1'))

  const [hideHomeScreen, setHideHomeScreen] = useState<boolean>(() => {
    try {
      return localStorage.getItem('playora_hide_home') === '1'
    } catch {
      return false
    }
  })

  const [page, setPage] = useState<Page>(() => (hideHomeScreen ? 'browse' : 'home'))
  const [browseFilter, setBrowseFilter] = useState<BrowseFilter>('all')
  // Browse search (design change): a magnifier icon that expands into a
  // bar on tap or swipe-down. It runs the SAME unified all-sources
  // search as Home, so both pages return identical results.
  const [browseSearchOpen, setBrowseSearchOpen] = useState(false)
  const [browseQuery, setBrowseQuery] = useState('')
  const [browseSearchResults, setBrowseSearchResults] = useState<CatalogItem[]>([])
  const [browseSearching, setBrowseSearching] = useState(false)
  const browseSearchSeqRef = useRef(0)
  const browseInputRef = useRef<HTMLInputElement>(null)
  const [browseFocused, setBrowseFocused] = useState(false)
  // Browse filters are folded into one tap-to-expand control.
  const [browseFilterOpen, setBrowseFilterOpen] = useState(false)
  const [provider, setProvider] = useState<ProviderKind>('moviebox')
  // Search provider switcher (in the search bar): 'all' = unified
  // all-sources search (default), or one provider only. Shared by
  // Home and Browse so both always search the same way.
  const [searchProvider, setSearchProvider] = useState<'all' | ProviderKind>(() => {
    try {
      const saved = localStorage.getItem('moviebox_search_provider')
      if (saved === 'all' || PROVIDERS.some((x) => x.id === saved)) {
        return saved as 'all' | ProviderKind
      }
    } catch {}
    return 'all'
  })
  const [searchProviderMenu, setSearchProviderMenu] = useState<'home' | 'browse' | null>(null)
  const searchProviderLabel =
    searchProvider === 'all' ? 'All sources' : providerLabel(searchProvider)
  const chooseSearchProvider = (next: 'all' | ProviderKind) => {
    setSearchProvider(next)
    setSearchProviderMenu(null)
    try {
      localStorage.setItem('moviebox_search_provider', next)
    } catch {}
  }
  // Pill inside the search bar: the kit's menu grows out of it with
  // All sources + every provider. (The old chips row under the bar is
  // gone — the menu is the picker now.)
  const renderSearchProviderPicker = (which: 'home' | 'browse') => (
    <GlassDropdownMenu
      tempo="quick"
      open={searchProviderMenu === which}
      onOpenChange={(open) => setSearchProviderMenu(open ? which : null)}
    >
      <GlassButtonGroup size="sm" className="bg-neutral-900 text-white">
        <GlassDropdownMenuTrigger asChild>
          <GlassButtonGroupItem
            aria-label="Search provider"
            onMouseDown={(e) => e.preventDefault()}
          >
            {searchProviderLabel}
            <ChevronDown
              className={`w-3 h-3 text-[#8A8F98] transition-transform ${
                searchProviderMenu === which ? 'rotate-180' : ''
              }`}
            />
          </GlassButtonGroupItem>
        </GlassDropdownMenuTrigger>
      </GlassButtonGroup>
      <GlassDropdownMenuContent>
        {[{ id: 'all' as const, label: 'All sources' }, ...PROVIDERS].map((opt) => (
          <GlassDropdownMenuItem key={opt.id} onSelect={() => chooseSearchProvider(opt.id)}>
            {opt.label}
            {searchProvider === opt.id && <Check className="w-4 h-4 ml-auto" />}
          </GlassDropdownMenuItem>
        ))}
      </GlassDropdownMenuContent>
    </GlassDropdownMenu>
  )

  // Catalog & Search
  const [browseItems, setBrowseItems] = useState<CatalogItem[]>(() =>
    loadCatalogSnapshot(BROWSE_SNAPSHOT_KEY),
  )
  const [browseLoading, setBrowseLoading] = useState(false)
  // Browse pagination (MovieBox tab '2' only — the only paged catalog; the
  // 4KHDHub latest list and the Stremio top catalog are single-page).
  const [browsePage, setBrowsePage] = useState(1)
  const [browseHasMore, setBrowseHasMore] = useState(true)
  const [browseLoadingMore, setBrowseLoadingMore] = useState(false)
  // Honest empty-state message for providers with no browsable catalog
  // (e.g. Dramachi) — shown in place of the blank list, never a silent [].
  const [browseNotice, setBrowseNotice] = useState<string | null>(null)
  // Anime section: its own merged feed (Dramachi + 4KHDHub + Stremio
  // Animation + MovieBox genre-verified), cached so swiping back to
  // it is instant instead of a reload.
  const [animeItems, setAnimeItems] = useState<CatalogItem[]>(() =>
    loadCatalogSnapshot(ANIME_SNAPSHOT_KEY),
  )
  const [animeLoading, setAnimeLoading] = useState(false)
  const [animeLoaded, setAnimeLoaded] = useState(false)
  const [animePage, setAnimePage] = useState(1)
  const [animeHasMore, setAnimeHasMore] = useState(true)
  const [animeNotice, setAnimeNotice] = useState<string | null>(null)
  const browseLoadedRef = useRef(false)
  // Feeds load once and stay: revisiting Browse shows the same list
  // instantly. Refresh only after a long absence (30+ min) or a
  // fresh app launch (refs reset). Scroll position is kept per
  // section too.
  const browseLoadedAtRef = useRef(0)
  const animeLoadedAtRef = useRef(0)
  const browseScrollRef = useRef<Partial<Record<BrowseFilter, number>>>({})
  // Floating nav hides while scrolling down (content gets the full
  // screen), returns on scroll up / at top. Boolean only flips, so
  // scrolling never re-renders per frame.
  const [navHidden, setNavHidden] = useState(false)
  const lastMainScrollYRef = useRef(0)
  // Touch-down detail prefetch: started ~90ms after a poster press
  // (cancelled if the gesture becomes a scroll), consumed by
  // openDetail so the detail page opens with data already coming.
  const detailPrefetchRef = useRef<Map<string, Promise<MediaDetails>>>(new Map())
  const detailPrefetchTimerRef = useRef<number | null>(null)
  const [showSwipeHint, setShowSwipeHint] = useState(false)
  const dismissSwipeHint = () => {
    setShowSwipeHint(false)
    try {
      localStorage.setItem('moviebox_browse_swipe_hint_seen_v2', '1')
    } catch {
      // storage unavailable: hint may show again next launch
    }
  }
  // Swipe direction for the section page-turn animation.
  const [browseSwipeDir, setBrowseSwipeDir] = useState(1)
  const browseTouchStart = useRef<{
    x: number
    y: number
    lastX: number
    lastY: number
    t: number
  } | null>(null)
  const [homeQuery, setHomeQuery] = useState('')
  const [homeResults, setHomeResults] = useState<CatalogItem[]>([])
  const [homeSearching, setHomeSearching] = useState(false)
  const [homeIndex, setHomeIndex] = useState(0)
  const [homeFocused, setHomeFocused] = useState(false)
  const homeInputRef = useRef<HTMLInputElement>(null)
  const homeListRef = useRef<HTMLDivElement>(null)
  const homeSearchSeqRef = useRef(0)
  const homeDebounceRef = useRef<number | null>(null)
  const [isMobileViewport, setIsMobileViewport] = useState(
    () => typeof window !== 'undefined' && window.innerWidth < 640,
  )
  const [visualViewportHeight, setVisualViewportHeight] = useState<number | null>(null)
  const [keyboardOpen, setKeyboardOpen] = useState(false)
  const viewportBaselineRef = useRef<{ width: number; height: number }>({
    width: typeof window !== 'undefined' ? window.innerWidth : 0,
    height: typeof window !== 'undefined' ? window.innerHeight : 0,
  })

  // Detail & Streams
  const [selectedCatalog, setSelectedCatalog] = useState<CatalogItem | null>(null)
  // Tab parking (item 11b): when the user leaves the tab a detail page was
  // opened from, the detail is parked — selectedCatalog and all detail
  // state stay alive, the page just hides — so tapping that tab again (or
  // Back from Settings) brings the same movie back instead of the top of
  // the tab. detailOrigin is the tab the detail belongs to. Explicit
  // close (detail back button, Escape, Android back) still calls
  // closeDetail() and clears everything.
  const [detailOrigin, setDetailOrigin] = useState<Page | null>(null)
  const [detailParked, setDetailParked] = useState(false)
  // Page-slide direction (item 8): 1 = forward (into a page/detail),
  // -1 = back. Set by openDetail / closeDetail / navigateTo and the
  // back handlers before the view changes, so AnimatePresence's
  // `custom` carries it to the exiting view too.
  const [navDir, setNavDir] = useState<1 | -1>(1)
  // Detail description fold (item 6): folded to ~2 lines by default,
  // tap "Read more" to expand the full synopsis.
  const [descExpanded, setDescExpanded] = useState(false)
  const [details, setDetails] = useState<MediaDetails | null>(null)
  const [detailsLoading, setDetailsLoading] = useState(false)
  const [selectedSeason, setSelectedSeason] = useState(1)
  const [selectedEpisode, setSelectedEpisode] = useState(1)
  const detailSeqRef = useRef(0)
  const streamSeqRef = useRef(0)
  // A card/history menu's "Play now" / "Download": the detail open that
  // asked for it, by sequence — consumed once by the effect below when
  // the best release lands, and dropped if nothing playable arrives.
  const pendingCardActionRef = useRef<{ action: 'play' | 'download'; seq: number } | null>(null)
  const launchingPlayerRef = useRef(false)
  const browseItemsRef = useRef<CatalogItem[]>([])
  browseItemsRef.current = browseItems
  const prefsSaveTimerRef = useRef<number | null>(null)
  const [releases, setReleases] = useState<Release[]>([])
  const [subtitles, setSubtitles] = useState<SubtitleOption[]>([])
  const [streamsLoading, setStreamsLoading] = useState(false)
  const [selectedRelease, setSelectedRelease] = useState<Release | null>(null)
  // Provider actually serving the current streams — after an automatic
  // switch this differs from details.id.provider, and handlePlay must use
  // servedBy/servedId (provider IDs are not interchangeable).
  const [servedBy, setServedBy] = useState<ProviderKind>('moviebox')
  const [servedId, setServedId] = useState<string | null>(null)
  // Provider the switch moved away from (null when not switched) — drives
  // the persistent provenance chip ("Full movie · 4KHDHub").
  const [switchedFrom, setSwitchedFrom] = useState<ProviderKind | null>(null)
  // Why the switch happened ("preview_only" | "no_streams" |
  // "preferred_unreachable") — returned by the backend with every
  // StreamsResponse; drives the plain-words switched banner.
  const [switchReason, setSwitchReason] = useState<string | null>(null)
  // Inline status line in the stream area ("Checking Dramachi…"). Set by
  // the backend's switch-progress events; cleared once streams land.
  const [switchNote, setSwitchNote] = useState<string | null>(null)
  // Other providers where a match was found during the switch (drawer).
  const [alternatives, setAlternatives] = useState<SwitchCandidate[]>([])
  // Best match scored 0.70–0.89: never auto-played; ask once inline.
  const [pendingCandidate, setPendingCandidate] = useState<SwitchCandidate | null>(null)
  // §6 state when no provider has a playable full-length copy.
  const [noProvider, setNoProvider] = useState<NoProviderInfo | null>(null)
  // "Switch provider automatically" (Settings, default ON).
  const [autoSwitch, setAutoSwitch] = useState(true)
  // Drawer-lazy alternatives + per-title pin.
  const [drawerAlternatives, setDrawerAlternatives] = useState<SwitchCandidate[]>([])
  const [drawerAltLoading, setDrawerAltLoading] = useState(false)
  const [pinnedProvider, setPinnedProvider] = useState<string | null>(null)
  // Saved all-sources results for the currently open title, keyed by
  // opened provider:id:season:episode. Searched ONCE when the title
  // opens; switching source/provider reuses the saved list instantly
  // (no backend re-search, no flicker). Cleared on closeDetail /
  // openDetail, so going back and reopening searches fresh. A
  // different episode is a different key and searches fresh for it.
  const alternativesCacheRef = useRef<
    Map<string, { candidates: SwitchCandidate[]; pin: string | null }>
  >(new Map())
  const alternativesInFlightRef = useRef<Set<string>>(new Set())
  // Bumped whenever the saved sources are dropped (back / reopen), so
  // a fetch started before that can never refill the cache after it.
  const alternativesGenRef = useRef(0)
  // Key of the title/episode currently on screen; a late fetch only
  // paints state if its key still matches (it still fills the cache).
  const alternativesKeyRef = useRef<string | null>(null)
  const alternativesKey = (
    provider: string,
    id: string,
    season: number,
    episode: number,
  ) => `${provider}:${id}:${season}:${episode}`
  // Candidates the user rejected in the inline confirm ("No, keep
  // looking") — blacklisted for this title for the session, so a re-run
  // never offers the same match again.
  const rejectedCandidatesRef = useRef<Set<string>>(new Set())
  // The user explicitly accepted playing a preview-only title this once
  // (via "Play preview anyway"); reset on every stream load so each
  // episode asks again.
  const [previewAcked, setPreviewAcked] = useState(false)
  // Non-empty and every release a preview: the 15-min wall, not a playable
  // title. handlePlay refuses to auto-play these until previewAcked.
  const previewOnly = releases.length > 0 && releases.every(isPreviewRelease)
  const [selectedSubtitle, setSelectedSubtitle] = useState<SubtitleOption | null>(null)
  const [drawerOpen, setDrawerOpen] = useState(false)
  // Episodes popup: the episode list lives in a sheet like the
  // source picker, not as a long inline grid on the detail page.
  const [episodesOpen, setEpisodesOpen] = useState(false)
  const [launchingPlayer, setLaunchingPlayer] = useState(false)

  // User data & Settings
  const [historyItems, setHistoryItems] = useState<UiHistoryItem[]>([])
  const [historyLoading, setHistoryLoading] = useState(false)
  const [favorites, setFavorites] = useState<FavoriteItem[]>([])
  const [downloads, setDownloads] = useState<UiDownloadItem[]>([])
  const [localLibrary, setLocalLibrary] = useState<LocalMediaFile[]>([])
  const [libFilter, setLibFilter] = useState<'all' | 'Movie' | 'Series'>('all')
  const [player, setPlayer] = useState('builtin')
  const [detectedPlayers, setDetectedPlayers] = useState<string[]>(['builtin'])
  const [builtinSession, setBuiltinSession] = useState<BuiltinPlayPayload | null>(null)
  const [downloadDir, setDownloadDir] = useState('~/Downloads/Playora')

  // Player prefs + active playback bridge (Android built-in & Desktop MPV/VLC).
  const [playerPrefs, setPlayerPrefs] = useState<PlayerPrefs>(DEFAULT_PLAYER_PREFS)
  // Ref mirror of playerPrefs, updated synchronously (see
  // updatePlayerPrefs): the player poll runs on a 2s interval and its
  // closure would otherwise read stale prefs, and a next-episode
  // launch in the same tick as a prefs update must already see the
  // new values. The play-request builders below read this ref.
  const playerPrefsRef = useRef<PlayerPrefs>(DEFAULT_PLAYER_PREFS)
  useEffect(() => {
    playerPrefsRef.current = playerPrefs
  }, [playerPrefs])
  // Quality actually sent to the player at the last launch (the capped
  // release quality, not the pref — see the poll handler). The native
  // player reports that launch value back until the user picks a
  // different quality in-player, so the poll must not mistake the
  // launch value for a user choice.
  const lastSentQualityRef = useRef<string>('auto')
  const [playerPolling, setPlayerPolling] = useState(false)
  // Desktop embedded player (bundled mpv via IPC): real track list +
  // position, polled while playback runs. Null on Android / idle.
  const [desktopTracks, setDesktopTracks] = useState<DesktopPlayerTracks | null>(null)
  // Desktop player loading: true from Play until mpv reports real
  // playback (running, not buffering, duration or position known).
  // If 30 s pass without that, the player never came up — clear the
  // loader and show a plain error + Retry instead of a stuck spinner.
  // mpv only: VLC has its own window and no IPC snapshot.
  const [desktopStarting, setDesktopStarting] = useState(false)
  const [desktopStartFailed, setDesktopStartFailed] = useState(false)
  const desktopStartingRef = useRef(false)
  const markDesktopStarting = () => {
    if (isAndroid || player !== 'mpv') return
    desktopStartingRef.current = true
    setDesktopStarting(true)
    setDesktopStartFailed(false)
  }

  // In-window desktop video (Linux/X11): the video plays inside the
  // app, in an X11 child window over the viewport div below, instead
  // of mpv's own separate window. showVideoViewport mounts the div,
  // embedActive means the backend child window exists. Any failure
  // (Wayland, geometry mismatch, no X11) falls back to a separate
  // mpv window — never a hard error. embedDisabledRef remembers a
  // launch that failed while embedded, so Retry plays separate-window
  // instead of failing the same way again; it resets on detail close.
  const [showVideoViewport, setShowVideoViewport] = useState(false)
  const [embedActive, setEmbedActive] = useState(false)
  const videoViewportRef = useRef<HTMLDivElement | null>(null)
  const embedActiveRef = useRef(false)
  const embedDisabledRef = useRef(false)
  const lastViewportRectRef = useRef<VideoViewportRect | null>(null)
  const setEmbedActiveBoth = (v: boolean) => {
    embedActiveRef.current = v
    setEmbedActive(v)
  }
  const measureVideoViewport = (): VideoViewportRect | null => {
    const el = videoViewportRef.current
    if (!el) return null
    const r = el.getBoundingClientRect()
    const dpr = window.devicePixelRatio || 1
    return {
      x: Math.round(r.left * dpr),
      y: Math.round(r.top * dpr),
      width: Math.max(1, Math.round(r.width * dpr)),
      height: Math.max(1, Math.round(r.height * dpr)),
      inner_width: Math.round(window.innerWidth * dpr),
      inner_height: Math.round(window.innerHeight * dpr),
    }
  }
  // Mount the viewport div, measure it, and ask the backend to create
  // the X11 child window over it. Returns true when the video will
  // play inside the app. False (fallback) unmounts the div again so
  // no empty black box is left behind.
  const prepareEmbedForPlayback = async (): Promise<boolean> => {
    if (isAndroid || player !== 'mpv' || embedDisabledRef.current) return false
    setShowVideoViewport(true)
    // Two frames so the div is laid out before measuring it.
    await new Promise<void>((resolve) => {
      requestAnimationFrame(() => requestAnimationFrame(() => resolve()))
    })
    const rect = measureVideoViewport()
    if (!rect) {
      setShowVideoViewport(false)
      return false
    }
    try {
      await prepareVideoEmbed(rect)
      lastViewportRectRef.current = rect
      setEmbedActiveBoth(true)
      return true
    } catch {
      setShowVideoViewport(false)
      return false
    }
  }
  // Hide the viewport div; destroy the backend child window too when
  // asked (detail closed / launch failed). When playback just ended,
  // the child is only unmapped, not destroyed, so the next Play reuses
  // it without a fresh prepare round-trip.
  const teardownVideoEmbed = (destroyBackend: boolean) => {
    setShowVideoViewport(false)
    setEmbedActiveBoth(false)
    if (destroyBackend) {
      void destroyVideoEmbed().catch(() => {})
    } else if (lastViewportRectRef.current) {
      void setVideoViewport(lastViewportRectRef.current, false).catch(() => {})
    }
  }

  // In-app torrent streaming: true while a torrent stream feeds the
  // player. The ref mirrors the state for the polling interval, which
  // must not restart every time the status updates.
  const [torrentActive, setTorrentActive] = useState(false)
  const setTorrentStatus = (st: TorrentStreamStatus | null) => torrentProgressStore.setStatus(st)
  const torrentActiveRef = useRef(false)
  // Torrent start: clean 15 s countdown plate (no peers/speed numbers).
  const [torrentStarting, setTorrentStarting] = useState(false)
  const setTorrentStartElapsed = (elapsed: number) => torrentProgressStore.setElapsed(elapsed)
  const torrentStartCancelledRef = useRef(false)
  // Generation tokens: Cancel bumps both, so a late async result from
  // the cancelled start is ignored and can never clear/kill a newer
  // launch. Without this, launchingPlayer stayed true until the
  // backend start returned (minutes), leaving Play/source rows
  // circling and unclickable after Cancel (user glitch 2026-12-12).
  const torrentStartGenRef = useRef(0)
  const launchGenRef = useRef(0)
  const [torrentNextSource, setTorrentNextSource] = useState<string | null>(null)
  const torrentTryAnotherRef = useRef<(() => void) | null>(null)
  // Countdown ended / no peers: clean sorry page with Try again.
  const [torrentStartFailed, setTorrentStartFailed] = useState(false)
  // Countdown hit 0 but the session keeps buffering behind the
  // options screen; "Wait longer" starts another 15 s round.
  const [torrentWaitExpired, setTorrentWaitExpired] = useState(false)
  const [torrentCountdownRound, setTorrentCountdownRound] = useState(0)
  // Background buffering: leaving the countdown (backdrop tap /
  // Browse while waiting) keeps the session buffering; a floating
  // glass circle shows buffering, then expands to "Ready to play".
  // Only explicit Cancel, Stop, or starting another torrent ends it.
  const [torrentBackground, setTorrentBackground] = useState(false)
  const torrentBackgroundRef = useRef(false)
  const [torrentReady, setTorrentReady] = useState(false)
  const [torrentTitle, setTorrentTitle] = useState('')
  const torrentPlayGateRef = useRef<(() => void) | null>(null)
  const setTorrentBackgroundBoth = (v: boolean) => {
    torrentBackgroundRef.current = v
    setTorrentBackground(v)
  }
  // After the stream is ready, hold here while backgrounded until
  // the user taps the Ready pill; foreground plays immediately.
  const awaitTorrentPlayGate = async () => {
    if (!torrentBackgroundRef.current) return
    setTorrentReady(true)
    await new Promise<void>((resolve) => {
      torrentPlayGateRef.current = resolve
    })
    torrentPlayGateRef.current = null
    setTorrentReady(false)
    setTorrentBackgroundBoth(false)
  }
  const torrentRetryRef = useRef<(() => void) | null>(null)
  const torrentSubtitleUrlRef = useRef<string | null>(null)
  // Mid-playback swarm death: sustained 0 peers + 0 speed while the
  // file is incomplete, counted in poll ticks (2 s each).
  const torrentDeadTicksRef = useRef(0)

  // Chunk 3: installed Stremio addons (Settings → Stream Addons).
  const [addons, setAddons] = useState<UiAddon[]>([])
  const [addonsLoading, setAddonsLoading] = useState(false)
  // Track 1: Settings sub-screen state.
  const [settingsView, setSettingsView] = useState<SettingsView>('main')
  // Downloaded-library totals for the "Storage used" row (loaded when
  // Settings opens; no backend cache command exists, so there is no
  // clear-cache action to wire — see the Storage sub-screen).
  const [storageInfo, setStorageInfo] = useState<{ bytes: number; files: number } | null>(null)
  // Smooth scrolling (Advanced): 'auto' | '60' | 'max'. Applied through
  // the native refresh-rate plugin (PlayerPlugin.kt); on builds without
  // it (desktop) the row hides and Auto stays selected.
  const [refreshRate, setRefreshRateState] = useState<RefreshRateMode>(() => {
    try {
      const v = window.localStorage.getItem(REFRESH_RATE_KEY)
      return v === '60' || v === 'max' ? v : 'auto'
    } catch {
      return 'auto'
    }
  })
  // False on builds without the Android refresh-rate plugin — hides the
  // Smooth scrolling row (desktop has no plugin to call).
  const [refreshRateSupported, setRefreshRateSupported] = useState(true)
  // Bug 4: shown when a magnet has nowhere to go (no torrent app).
  const [magnetNoApp, setMagnetNoApp] = useState(false)
  // One shared confirmation dialog (delete a download/file, download a
  // preview-only copy): destructive or misleading actions are never one
  // accidental tap.
  // Download options sheet: Download never starts at once — the user
  // picks provider / quality / language / size / captions first.
  const [downloadSheetOpen, setDownloadSheetOpen] = useState(false)
  const [downloadPick, setDownloadPick] = useState<{
    key: string
    cand: SwitchCandidate | null
    rel: Release
  } | null>(null)
  const [downloadLang, setDownloadLang] = useState<string | null>(null)
  const [downloadShowAll, setDownloadShowAll] = useState(false)
  const [downloadShowBlocked, setDownloadShowBlocked] = useState(false)
  // Batch episode download (user, 2026-12-17): tick episodes and
  // download them together instead of one by one. Placement moved
  // inside the download options sheet the same evening (his words:
  // open Download and get providers/quality/language AND the
  // episodes in that one menu, not outside it). Selection keys are
  // "season:episode"; selectSeason is the season being browsed
  // inside the sheet (browsing must not reload the playing
  // episode's streams). downloadRetrySelection holds episodes a
  // batch skipped, pre-ticked next time the sheet opens on this
  // title; batchProgress is the visible checking/queueing state.
  const [downloadEpisodeSelection, setDownloadEpisodeSelection] = useState<Set<string>>(
    new Set(),
  )
  const [downloadRetrySelection, setDownloadRetrySelection] = useState<Set<string>>(
    new Set(),
  )
  const [selectSeason, setSelectSeason] = useState<number | null>(null)
  const [batchProgress, setBatchProgress] = useState<{
    done: number
    total: number
    started: number
    skipped: number
  } | null>(null)
  const batchCancelRef = useRef(false)
  const [confirmAction, setConfirmAction] = useState<{
    title: string
    body: string
    confirmLabel: string
    // Destructive confirms (delete a download / file) use the Bencho
    // slide-to-confirm instead of a tap button, so a stray tap can't
    // delete anything. Everything else keeps the plain button.
    destructive?: boolean
    onConfirm: () => void
    onCancel?: () => void
  } | null>(null)
  // Episode currently playing, for progress saves on Android.
  const androidTrackRef = useRef<{
    provider: string
    subjectId: string
    season: number
    episode: number
    duration: number
    title: string
  } | null>(null)
  const androidLastSavedRef = useRef(0)
  // Latest handlePlayNextEpisode / handlePlayPrevEpisode for the polling effect.
  const handlePlayNextEpisodeRef = useRef<(() => Promise<void>) | null>(null)
  const handlePlayPrevEpisodeRef = useRef<(() => Promise<void>) | null>(null)

  // Cross-platform in-app updates (see src/components/AppUpdate.tsx).
  // Preview mode (no Tauri runtime) never checks — it just toasts.
  const [autoUpdate, setAutoUpdate] = useState(true)
  const [updateInfo, setUpdateInfo] = useState<AppUpdateInfo | null>(null)
  const [updateChecking, setUpdateChecking] = useState(false)
  const [updateDownloading, setUpdateDownloading] = useState(false)
  const [updateProgress, setUpdateProgress] = useState(0)
  const [downloadedUpdatePath, setDownloadedUpdatePath] = useState<string | null>(null)
  const [updateInstalling, setUpdateInstalling] = useState(false)
  const [needsInstallPermission, setNeedsInstallPermission] = useState(false)
  const [updateStatus, setUpdateStatus] = useState<string | null>(null)
  const [updateLastChecked, setUpdateLastChecked] = useState(0)
  const updateAutoCheckedRef = useRef(false)
  // Update notification popup toggle (default on, persisted locally).
  const [updateNotifications, setUpdateNotifications] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem(UPDATE_NOTIFICATIONS_KEY) !== 'off'
    } catch {
      return true
    }
  })

  // Tester-only preview channel (preview builds only — the section is
  // hidden entirely unless IS_PREVIEW_BUILD). The token is the tester's
  // GitHub token, saved on-device by the backend; the input below only
  // holds a new token while it is typed.
  const [previewToken, setPreviewToken] = useState<string | null>(null)
  const [previewTokenInput, setPreviewTokenInput] = useState('')
  const [previewTokenSaving, setPreviewTokenSaving] = useState(false)
  const [showTokenInput, setShowTokenInput] = useState(false)
  const [previewInfo, setPreviewInfo] = useState<PreviewBuildInfo | null>(null)
  const [previewChecking, setPreviewChecking] = useState(false)
  const [previewDownloading, setPreviewDownloading] = useState(false)
  const [previewProgress, setPreviewProgress] = useState(0)
  const [downloadedPreviewPath, setDownloadedPreviewPath] = useState<string | null>(null)
  const [previewInstalling, setPreviewInstalling] = useState(false)
  const [previewStatus, setPreviewStatus] = useState<string | null>(null)
  const [previewError, setPreviewError] = useState<string | null>(null)
  // Preview-only: lets the tester see the update popup on demand. The
  // real popup never shows on preview builds (stable can't install
  // over a preview), so this renders it with sample data instead.
  const [testUpdatePopup, setTestUpdatePopup] = useState(false)
  // Version whose update notice the user dismissed ("Not now"). Read once
  // from localStorage so the dismissal survives app restarts.
  const [dismissedUpdateVersion, setDismissedUpdateVersion] = useState<string | null>(() => {
    try {
      return window.localStorage.getItem(DISMISSED_UPDATE_KEY)
    } catch {
      return null
    }
  })

  // Bug 5b: Android system Back trap — one dummy history entry while a
  // layer (search / detail / drawer) is open — plus the previous keyboard
  // state for the collapse-on-keyboard-close effect.
  const backTrapRef = useRef(false)
  const programmaticBackRef = useRef(false)
  const prevKeyboardOpenRef = useRef(false)

  // Toasts are Sileo now (one host near the root, below), re-themed
  // to the app's liquid glass; showToast keeps its old call
  // signature so every call site is unchanged — it just hands the
  // message to Sileo's queue.
  const showToast = (msg: string) => {
    toast(msg)
  }

  // Batch 3: the last-watched title (get_history is newest-first) and the
  // history remove/clear actions. All history surfaces below read the same
  // historyItems state, so removing here stays in sync everywhere.
  const lastWatched = historyItems[0] ?? null

  const handleResumeLast = () => {
    if (!lastWatched) return
    showToast(`Resuming ${lastWatched.title}`)
    openDetail(
      {
        id: {
          provider: (lastWatched.provider as ProviderKind) || 'moviebox',
          value: lastWatched.subject_id,
        },
        title: lastWatched.title,
        media_type: lastWatched.stype === 2 ? 'series' : 'movie',
        year: lastWatched.release_year || null,
        poster_url: lastWatched.cover_url,
        season_count: null,
      },
      lastWatched.season,
      lastWatched.episode,
    )
  }

  const openHistoryEntry = (item: UiHistoryItem, pendingAction?: 'play' | 'download') =>
    openDetail(
      {
        id: {
          provider: (item.provider as ProviderKind) || 'moviebox',
          value: item.subject_id,
        },
        title: item.title,
        media_type: item.stype === 2 ? 'series' : 'movie',
        year: item.release_year || null,
        poster_url: item.cover_url,
        season_count: null,
      },
      item.season,
      item.episode,
      pendingAction,
    )

  const [selectedHistoryKeys, setSelectedHistoryKeys] = useState<string[]>([])

  const historyKeyOf = (h: UiHistoryItem) =>
    `${h.provider}:${h.subject_id}:${h.season}:${h.episode}`

  const toggleHistorySelection = (item: UiHistoryItem) => {
    const k = historyKeyOf(item)
    setSelectedHistoryKeys((prev) =>
      prev.includes(k) ? prev.filter((x) => x !== k) : [...prev, k],
    )
  }

  const startHistorySelection = (item: UiHistoryItem) => {
    const k = historyKeyOf(item)
    setSelectedHistoryKeys((prev) => (prev.includes(k) ? prev : [...prev, k]))
  }

  const deleteSelectedHistory = () => {
    if (selectedHistoryKeys.length === 0) return
    const selectedSet = new Set(selectedHistoryKeys)
    const toRemove = historyItems.filter((h) => selectedSet.has(historyKeyOf(h)))
    setHistoryItems((prev) => prev.filter((h) => !selectedSet.has(historyKeyOf(h))))
    setSelectedHistoryKeys([])
    if (!inTauri) return
    Promise.all(
      toRemove.map((item) =>
        removeHistoryItem(item.provider, item.subject_id, item.season, item.episode),
      ),
    ).catch(() => {
      getHistory().then(setHistoryItems).catch(() => {})
      showToast('Could not remove selected history entries')
    })
  }

  // Slide-to-delete (item 12): swipe one history card sideways to remove
  // just that entry — same optimistic delete as select-mode, no confirm,
  // no per-card X. The long-press select-mode delete stays as well.
  const deleteSingleHistory = (item: UiHistoryItem) => {
    const k = historyKeyOf(item)
    setHistoryItems((prev) => prev.filter((h) => historyKeyOf(h) !== k))
    setSelectedHistoryKeys((prev) => prev.filter((x) => x !== k))
    if (!inTauri) return
    removeHistoryItem(item.provider, item.subject_id, item.season, item.episode).catch(() => {
      getHistory().then(setHistoryItems).catch(() => {})
      showToast('Could not remove that history entry')
    })
  }

  // Delete is select-mode only (long-press a card) — no per-card X,
  // and no clear-all (standing rule).

  // Track mobile viewport & soft keyboard height via visualViewport so the
  // Home search bar slides to the top and results remain visible above the keyboard.
  useEffect(() => {
    if (typeof window === 'undefined') return
    const syncViewport = () => {
      const w = window.innerWidth
      const mobile = w < 640
      setIsMobileViewport(mobile)
      const vv = window.visualViewport
      const vvHeight = vv ? vv.height : window.innerHeight
      const baseline = viewportBaselineRef.current
      if (Math.abs(w - baseline.width) > 40) {
        viewportBaselineRef.current = { width: w, height: Math.max(window.innerHeight, vvHeight) }
      } else {
        baseline.height = Math.max(baseline.height, window.innerHeight, vvHeight)
      }
      if (mobile || isAndroid) {
        const kbOpen = vvHeight < viewportBaselineRef.current.height * 0.8
        setKeyboardOpen(kbOpen)
        setVisualViewportHeight(kbOpen ? Math.round(vvHeight) : null)
      } else {
        setKeyboardOpen(false)
        setVisualViewportHeight(null)
      }
    }
    syncViewport()
    window.addEventListener('resize', syncViewport)
    window.visualViewport?.addEventListener('resize', syncViewport)
    window.visualViewport?.addEventListener('scroll', syncViewport)
    return () => {
      window.removeEventListener('resize', syncViewport)
      window.visualViewport?.removeEventListener('resize', syncViewport)
      window.visualViewport?.removeEventListener('scroll', syncViewport)
    }
  }, [isAndroid])

  // Bug 5a: on Android, pressing Back only hides the keyboard — the input
  // never blurs, so the Home search stayed stretched over an empty screen.
  // When the keyboard closes with an empty query, collapse the search.
  // Same treatment for the Browse search bar (same bug, different input).
  useEffect(() => {
    if (prevKeyboardOpenRef.current && !keyboardOpen) {
      if (!homeQuery.trim() && homeFocused) {
        homeInputRef.current?.blur()
        setHomeFocused(false)
      }
      if (!browseQuery.trim() && browseFocused) {
        browseInputRef.current?.blur()
        setBrowseSearchOpen(false)
      }
    }
    prevKeyboardOpenRef.current = keyboardOpen
  }, [keyboardOpen, homeQuery, homeFocused, browseQuery, browseFocused])

  // Browse search: focus the input as soon as the bar expands (swipe-down
  // or magnifier tap) so the keyboard opens right away — no extra tap.
  // The 180ms wait lets the 0.16s open animation mount the input first.
  useEffect(() => {
    if (!browseSearchOpen) return
    const t = window.setTimeout(() => browseInputRef.current?.focus(), 180)
    return () => window.clearTimeout(t)
  }, [browseSearchOpen])

  // Initial load of settings, favorites, history
  useEffect(() => {
    if (!inTauri) {
      setBrowseItems(mockToCatalog())
      return
    }
    getSettings()
      .then((s) => {
        const allowed = isAndroid ? ['builtin'] : ['builtin', 'mpv', 'vlc']
        const filtered = (s.detected_players ?? []).filter((p) => allowed.includes(p))
        const available = filtered.length > 0 ? filtered : ['builtin']
        // Fresh-install default: on desktop prefer a detected external
        // Default to the built-in player on all platforms; external players
        // (mpv, vlc) remain selectable in Settings.
        const fallback = 'builtin'
        setPlayer(allowed.includes(s.default_player) ? s.default_player : fallback)
        setDetectedPlayers(available)
        setDownloadDir(s.download_dir)
        if (s.active_provider) {
          setProvider(
            PROVIDERS.some((p) => p.id === s.active_provider)
              ? (s.active_provider as ProviderKind)
              : 'moviebox',
          )
        }
        setAutoUpdate(s.auto_update ?? true)
        setUpdateLastChecked(s.last_update_check ?? 0)
        setAutoSwitch(s.auto_switch ?? true)
      })
      .catch(() => {})
    getPlayerPrefs()
      .then(setPlayerPrefs)
      .catch(() => {})
    getFavorites()
      .then(setFavorites)
      .catch(() => {})
    getHistory()
      .then(setHistoryItems)
      .catch(() => {})
  }, [inTauri])

  // Anonymous install counter: ping once per install, on first launch.
  // The flag is set BEFORE the fetch, so a failed/offline ping never
  // retries and never shows an error — the count just misses that one
  // install. Fire-and-forget with a 5 s cap; counting must never slow
  // down or break startup.
  useEffect(() => {
    if (!inTauri) return
    try {
      if (window.localStorage.getItem(INSTALL_COUNTED_KEY)) return
      window.localStorage.setItem(INSTALL_COUNTED_KEY, '1')
    } catch {
      return
    }
    try {
      const ctrl = new AbortController()
      const timer = window.setTimeout(() => ctrl.abort(), 5000)
      fetch(INSTALL_COUNTER_URL, { signal: ctrl.signal })
        .catch(() => {})
        .finally(() => window.clearTimeout(timer))
    } catch {
      // ignore — counting must never break startup
    }
  }, [inTauri])

  // All sources, eagerly — but searched ONCE per opened title/episode
  // and saved in alternativesCacheRef. Switching source/provider must
  // never re-search: this effect re-runs when streamsLoading toggles
  // during a switch-path loadStreams, and the cache/in-flight guards
  // make those re-runs no-ops that just repaint the saved list.
  // (Before, every streamsLoading toggle cleared + refetched
  // findAlternatives, so switching looked like a fresh source search.)
  useEffect(() => {
    if (!details || !inTauri) return
    const key = alternativesKey(
      details.id.provider,
      details.id.value,
      selectedSeason,
      selectedEpisode,
    )
    alternativesKeyRef.current = key
    const cached = alternativesCacheRef.current.get(key)
    if (cached) {
      setDrawerAlternatives(cached.candidates)
      setPinnedProvider(cached.pin)
      setDrawerAltLoading(false)
      return
    }
    // Lazy Sources (preview): the all-provider search runs only when
    // the Sources drawer or download sheet is open — opening a title
    // no longer pays for it. Cache paint above stays ungated so a
    // previous episode's candidates never leak into this one.
    if (!drawerOpen && !downloadSheetOpen) return
    if (streamsLoading || alternativesInFlightRef.current.has(key)) return
    alternativesInFlightRef.current.add(key)
    const gen = alternativesGenRef.current
    setDrawerAltLoading(true)
    const { title, year, media_type: mediaType } = details
    Promise.all([
      findAlternatives(title, year, mediaType, selectedSeason, selectedEpisode),
      getProviderPin(title, year, mediaType).catch(() => null),
    ])
      .then(([found, pin]) => {
        if (gen !== alternativesGenRef.current) return
        // Keep every candidate; providerOptions filters out whichever
        // provider is currently serving, so switching keeps the old
        // provider in the list.
        alternativesCacheRef.current.set(key, { candidates: found, pin })
        if (alternativesKeyRef.current === key) {
          setDrawerAlternatives(found)
          setPinnedProvider(pin)
        }
      })
      .catch(() => {})
      .finally(() => {
        alternativesInFlightRef.current.delete(key)
        if (gen === alternativesGenRef.current && alternativesKeyRef.current === key) {
          setDrawerAltLoading(false)
        }
      })
    // Title/episode identity only: servedBy changes on an in-place
    // source pick and must not refetch (or clear) the compare list.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    details?.id.provider,
    details?.id.value,
    details?.title,
    details?.year,
    details?.media_type,
    selectedSeason,
    selectedEpisode,
    streamsLoading,
    inTauri,
    drawerOpen,
    downloadSheetOpen,
  ])

  // While a torrent starts, poll live peer/buffer status and only surface the
  // slow-peers prompt after 25 s if nothing has started downloading yet.
  useEffect(() => {
    if (!torrentStarting) return
    setTorrentWaitExpired(false)
    setTorrentStartElapsed(0)
    const startedAt = Date.now()
    let hasTransfer = false
    const pollStatus = () => {
      getTorrentStreamStatus()
        .then((st) => {
          setTorrentStatus(st)
          if (st.downloaded_bytes > 0 || st.download_speed_bps > 0) {
            hasTransfer = true
          }
        })
        .catch(() => {})
    }
    pollStatus()
    const statusTimer = window.setInterval(pollStatus, 800)
    const tickTimer = window.setInterval(() => {
      const elapsed = Math.floor((Date.now() - startedAt) / 1000)
      setTorrentStartElapsed(elapsed)
      if (elapsed >= 25 && !hasTransfer) {
        if (autoSwitch && torrentTryAnotherRef.current) {
          cancelTorrentStart()
          showToast('No active peers — switching to next available source…')
          torrentTryAnotherRef.current()
        } else {
          setTorrentWaitExpired(true)
        }
      }
    }, 500)
    return () => {
      window.clearInterval(statusTimer)
      window.clearInterval(tickTimer)
    }
  }, [torrentStarting, torrentCountdownRound])

  const cancelTorrentStart = () => {
    torrentStartCancelledRef.current = true
    torrentStartGenRef.current += 1
    launchGenRef.current += 1
    setTorrentBackgroundBoth(false)
    setTorrentReady(false)
    torrentPlayGateRef.current?.()
    torrentPlayGateRef.current = null
    setTorrentWaitExpired(false)
    setTorrentStartFailed(false)
    setTorrentStarting(false)
    // Reset the launch lock NOW, not when the in-flight backend
    // start eventually returns — rows/Play must be clickable again
    // immediately after Cancel.
    launchingPlayerRef.current = false
    setLaunchingPlayer(false)
    void stopTorrentStream().catch(() => {})
  }

  // Per-title pin ("Always use X for this title", design §5).
  const handleTogglePin = async (candidate: SwitchCandidate) => {
    if (!details) return
    try {
      if (pinnedProvider === candidate.provider) {
        await clearProviderPin(details.title, details.year, details.media_type)
        setPinnedProvider(null)
        const entry = alternativesKeyRef.current
          ? alternativesCacheRef.current.get(alternativesKeyRef.current)
          : undefined
        if (entry) entry.pin = null
      } else {
        await setProviderPin(
          details.title,
          details.year,
          details.media_type,
          candidate.provider,
        )
        setPinnedProvider(candidate.provider)
        const entry = alternativesKeyRef.current
          ? alternativesCacheRef.current.get(alternativesKeyRef.current)
          : undefined
        if (entry) entry.pin = candidate.provider
      }
    } catch (e) {
      showToast(String(e))
    }
  }

  // Desktop built-in WebView player launch events from play_media.
  useEffect(() => {
    if (!inTauri || isAndroid) return
    let unlisten: (() => void) | undefined
    listen<BuiltinPlayPayload>('playora://builtin-play', (event) => {
      setBuiltinSession(event.payload)
    })
      .then((fn) => {
        unlisten = fn
      })
      .catch(() => {})
    return () => {
      unlisten?.()
    }
  }, [inTauri, isAndroid])

  // Make WebView canvas transparent while native libmpv renders into GLArea behind it.
  useEffect(() => {
    const active = !isAndroid && builtinSession?.backend === 'libmpv'
    document.documentElement.dataset.playerTransparent = active ? 'true' : 'false'
    return () => {
      document.documentElement.dataset.playerTransparent = 'false'
    }
  }, [isAndroid, builtinSession])

  // Poll torrent stream progress while the desktop built-in player plays a torrent.
  useEffect(() => {
    if (isAndroid || !builtinSession || !torrentActive) return
    const timer = window.setInterval(() => {
      getTorrentStreamStatus()
        .then(setTorrentStatus)
        .catch(() => {})
    }, 2000)
    return () => window.clearInterval(timer)
  }, [isAndroid, builtinSession, torrentActive])

  // Active player bridge: poll the backend every 2s while Android built-in
  // or Desktop MPV/VLC is running. On Android, saves progress every 10s;
  // on Desktop, refreshes history on exit and handles MPV auto-next.
  useEffect(() => {
    if (!playerPolling || !selectedCatalog) return
    let cancelled = false
    let inFlight = false
    const timer = setInterval(() => {
      if (inFlight || cancelled) return
      inFlight = true
      getPlayerState()
        .then((st) => {
          if (cancelled) return
          // In-player prefs the native player reports (Android only):
          // a speed / captions / quality / brightness change he made
          // inside the player carries forward to the next video.
          // Applied FIRST in this tick, before next/prev/closed
          // handling below, so a next-episode launch already uses
          // the new values. Desktop is excluded on purpose: the
          // desktop player persists its own changes via
          // onUpdatePrefs, and its poll returns defaults that must
          // never overwrite them.
          // Quality needs one guard: the player is launched with the
          // capped release quality (e.g. "1080p" while the pref is
          // "auto"), and it reports that launch value back until he
          // picks a different quality in-player — so only a value
          // different from the last-sent launch quality counts as
          // his choice.
          if (isAndroid) {
            const cur = playerPrefsRef.current
            const patch: Partial<PlayerPrefs> = {}
            if (Number.isFinite(st.speed) && Math.abs(st.speed - cur.speed) > 0.001) {
              patch.speed = st.speed
            }
            if (st.captions_enabled !== cur.captions_enabled) {
              patch.captions_enabled = st.captions_enabled
            }
            if (st.caption_theme && st.caption_theme !== cur.caption_theme) {
              patch.caption_theme = st.caption_theme
            }
            if (
              st.quality &&
              st.quality !== cur.quality &&
              st.quality !== lastSentQualityRef.current
            ) {
              patch.quality = st.quality
            }
            if (
              Number.isFinite(st.brightness) &&
              Math.abs(st.brightness - cur.brightness) > 0.01
            ) {
              patch.brightness = st.brightness
            }
            if (Object.keys(patch).length > 0) updatePlayerPrefs(patch)
          }
          // Save progress with the REAL duration the player reports.
          // (Before: duration was hardcoded 0, so duration_seconds
          // stayed null and Continue Watching could never fill.)
          const saveProgress = (force: boolean) => {
            if (!isAndroid) return
            const track = androidTrackRef.current
            if (!track || st.position_seconds <= 0) return
            const knownDuration = st.duration_seconds > 0 ? st.duration_seconds : track.duration
            const durationNewlyKnown = track.duration <= 0 && knownDuration > 0
            if (
              !force &&
              !durationNewlyKnown &&
              Math.abs(st.position_seconds - androidLastSavedRef.current) < 10
            ) {
              return
            }
            track.duration = knownDuration
            androidLastSavedRef.current = st.position_seconds
            saveWatchProgress(
              track.provider,
              track.subjectId,
              track.season,
              track.episode,
              st.position_seconds,
              knownDuration,
              track.title,
            )
              .then(() => {
                if (force) getHistory().then(setHistoryItems).catch(() => {})
              })
              .catch(() => {})
          }
          if (st.next_requested) {
            saveProgress(true)
            setPlayerPolling(false)
            void stopTorrentIfActive()
            if (!isAndroid) {
              getHistory().then(setHistoryItems).catch(() => {})
            }
            handlePlayNextEpisodeRef.current?.()
          } else if (st.prev_requested) {
            saveProgress(true)
            setPlayerPolling(false)
            void stopTorrentIfActive()
            handlePlayPrevEpisodeRef.current?.()
          } else if (st.closed) {
            // Player backed out: final save (with duration), refresh
            // the shelf, stop polling and stop the torrent.
            saveProgress(true)
            setPlayerPolling(false)
            void stopTorrentIfActive()
            if (!isAndroid) {
              getHistory().then(setHistoryItems).catch(() => {})
            }
          } else if (st.ended && !st.auto_next_pending) {
            saveProgress(true)
            setPlayerPolling(false)
            void stopTorrentIfActive()
            if (!isAndroid) {
              getHistory().then(setHistoryItems).catch(() => {})
            }
          } else if (isAndroid && st.position_seconds > 0) {
            saveProgress(false)
          }
        })
        .catch(() => {})
        .finally(() => {
          inFlight = false
        })
      // While a torrent stream feeds the player, poll
      // its download progress for the status line on the detail page
      // (the player itself is a separate Android activity, so the
      // frontend can't overlay onto it).
      if (torrentActiveRef.current) {
        getTorrentStreamStatus()
          .then((st) => {
            setTorrentStatus(st)
            const incomplete =
              st.file_size_bytes !== null &&
              st.downloaded_bytes < st.file_size_bytes
            if (st.active && incomplete && st.peers_connected === 0 && st.download_speed_bps === 0) {
              torrentDeadTicksRef.current += 1
              if (torrentDeadTicksRef.current >= 30) {
                // ~60 s with nobody sharing mid-playback: stop the
                // torrent behind the error and offer another source
                // on the detail page (visible when player closes).
                torrentDeadTicksRef.current = 0
                void stopTorrentIfActive()
                // Sorry page alone says it — no duplicate toast.
                setTorrentStartFailed(true)
              }
            } else {
              torrentDeadTicksRef.current = 0
            }
          })
          .catch(() => {})
      }
      if (!isAndroid) {
        getDesktopTracks()
          .then((t) => {
            setDesktopTracks(t.running ? t : null)
            // First real playback: running, not buffering, and a
            // duration or position is known — the loading state ends.
            if (
              t.running &&
              !t.buffering &&
              (t.duration_seconds > 0 || t.position_seconds > 0)
            ) {
              desktopStartingRef.current = false
              setDesktopStarting(false)
            }
          })
          .catch(() => {})
      }
    }, 2000)
    return () => {
      cancelled = true
      clearInterval(timer)
    }
  }, [playerPolling, selectedCatalog, isAndroid])

  // Desktop player never came up: after 30 s of "Starting video…",
  // stop waiting and say so plainly with a Retry — never a stuck
  // spinner. The ref guards against a newer launch that already
  // cleared the state while this timer was pending.
  useEffect(() => {
    if (!desktopStarting) return
    const timer = window.setTimeout(() => {
      if (!desktopStartingRef.current) return
      desktopStartingRef.current = false
      setDesktopStarting(false)
      setDesktopStartFailed(true)
      // The embedded launch itself failed (mpv never attached): drop
      // the child window and remember not to embed on Retry, so the
      // next attempt plays in a separate window instead of failing
      // the same way again.
      if (embedActiveRef.current) {
        teardownVideoEmbed(true)
        embedDisabledRef.current = true
      }
    }, 30_000)
    return () => window.clearTimeout(timer)
  }, [desktopStarting])

  // In-window video: keep the X11 child window over the viewport div
  // while it is shown — on window resize, page scroll, or layout
  // change. Hidden (unmapped, audio continues) while the viewport is
  // scrolled out of view; mapped again when it comes back.
  useEffect(() => {
    if (!showVideoViewport || isAndroid) return
    let raf = 0
    let lastKey = ''
    const report = () => {
      raf = 0
      const rect = measureVideoViewport()
      if (!rect) return
      const key = `${rect.x},${rect.y},${rect.width},${rect.height}`
      const el = videoViewportRef.current
      const visible =
        !!el &&
        el.getBoundingClientRect().bottom > 0 &&
        el.getBoundingClientRect().top < window.innerHeight
      // Move even when hidden (scrolling changes the rect), so the
      // window is already in the right place when it comes back.
      if (key === lastKey && visible) return
      lastKey = key
      lastViewportRectRef.current = rect
      void setVideoViewport(rect, visible).catch(() => {})
    }
    const schedule = () => {
      if (!raf) raf = requestAnimationFrame(report)
    }
    const ro = new ResizeObserver(schedule)
    if (videoViewportRef.current) ro.observe(videoViewportRef.current)
    window.addEventListener('resize', schedule)
    window.addEventListener('scroll', schedule, true)
    schedule()
    return () => {
      if (raf) cancelAnimationFrame(raf)
      ro.disconnect()
      window.removeEventListener('resize', schedule)
      window.removeEventListener('scroll', schedule, true)
    }
  }, [showVideoViewport, isAndroid])

  // Player polling stopped (closed / ended / detail left): the
  // desktop loading state ends with it.
  useEffect(() => {
    if (!playerPolling) {
      desktopStartingRef.current = false
      setDesktopStarting(false)
      // Playback ended: hide the viewport and unmap the child window,
      // but keep it alive — the next Play reuses it. Destroying here
      // would race the next-episode launch, which prepares again
      // before its own playMedia call.
      if (showVideoViewport) teardownVideoEmbed(false)
    }
  }, [playerPolling])

  // Never leave player polling running after the detail view closes.
  // Closing the detail also stops any torrent stream (its cache is
  // deleted with it) so a stream never keeps running unseen.
  useEffect(() => {
    if (!selectedCatalog) {
      setPlayerPolling(false)
      setDesktopStartFailed(false)
      // Detail closed: the embedded video window goes away with it,
      // and a fresh title gets a fresh embedding attempt.
      teardownVideoEmbed(true)
      embedDisabledRef.current = false
      setBuiltinSession((prev) => (prev && !prev.is_live && prev.subject_id !== '' ? null : prev))
      if (torrentActiveRef.current) void stopTorrentIfActive()
    }
  }, [selectedCatalog])

  // Auto-check for app updates once on open (when auto-update is on).
  // Throttled to once every 6h by the backend unless forced from Settings.
  useEffect(() => {
    if (!inTauri || !autoUpdate || updateAutoCheckedRef.current) return
    updateAutoCheckedRef.current = true
    checkAppUpdate(false)
      .then((info) => {
        setUpdateInfo(info)
        setUpdateLastChecked(info.checked_at)
      })
      .catch(() => {})
  }, [inTauri, autoUpdate])

  // Browse is one merged feed: every enabled provider together,
  // balanced round-robin, duplicates merged (backend). The Anime
  // section is the same merge over each provider's real anime
  // source. Both feeds load once and stay cached while swiping
  // between sections; the search provider switcher is unaffected.
  useEffect(() => {
    if (page !== 'browse') return
    if (!inTauri) {
      if (!browseLoadedRef.current) {
        browseLoadedRef.current = true
        setBrowseItems(mockToCatalog())
        setBrowseHasMore(false)
        setAnimeItems(mockToCatalog())
        setAnimeLoaded(true)
        setAnimeHasMore(false)
      }
      return
    }
    let cancelled = false
    const STALE_MS = 30 * 60 * 1000
    if (browseFilter === 'anime') {
      if (animeLoaded && Date.now() - animeLoadedAtRef.current < STALE_MS) return
      if (animeLoaded) setAnimeLoaded(false)
      setAnimeLoading(true)
      setAnimeNotice(null)
      getMergedBrowseCatalog(1, true)
        .then((items) => {
          if (cancelled) return
          const freshAnime = withoutDeadTitles(items)
          setAnimeItems(freshAnime)
          saveCatalogSnapshot(ANIME_SNAPSHOT_KEY, freshAnime)
          setAnimePage(1)
          setAnimeHasMore(items.length > 0)
          setAnimeLoaded(true)
          animeLoadedAtRef.current = Date.now()
        })
        .catch((e) => {
          if (cancelled) return
          // Keep the snapshot/previous posters on error — a failed
          // refresh must not blank a wall that was already showing.
          setAnimeItems((prev) => prev)
          setAnimeHasMore(false)
          setAnimeLoaded(true)
          setAnimeNotice(String(e))
        })
        .finally(() => {
          if (!cancelled) setAnimeLoading(false)
        })
    } else if (
      !browseLoadedRef.current ||
      Date.now() - browseLoadedAtRef.current >= STALE_MS
    ) {
      browseLoadedRef.current = true
      setBrowseLoading(true)
      setBrowseNotice(null)
      getMergedBrowseCatalog(1, false)
        .then((items) => {
          if (cancelled) return
          const freshBrowse = withoutDeadTitles(items)
          setBrowseItems(freshBrowse)
          saveCatalogSnapshot(BROWSE_SNAPSHOT_KEY, freshBrowse)
          setBrowsePage(1)
          setBrowseHasMore(items.length > 0)
          browseLoadedAtRef.current = Date.now()
        })
        .catch((e) => {
          if (cancelled) return
          browseLoadedRef.current = false
          setBrowseItems((prev) => prev)
          setBrowseHasMore(false)
          setBrowseNotice(String(e))
        })
        .finally(() => {
          if (!cancelled) setBrowseLoading(false)
        })
    }
    return () => {
      cancelled = true
    }
  }, [page, browseFilter, animeLoaded, inTauri])

  // One-time swipe hint for new users + per-section scroll restore.
  useEffect(() => {
    if (page !== 'browse') return
    try {
      if (!localStorage.getItem('moviebox_browse_swipe_hint_seen_v2')) {
        setShowSwipeHint(true)
      }
    } catch {
      // ignore
    }
    const saved = browseScrollRef.current[browseFilter] ?? 0
    const raf = requestAnimationFrame(() => {
      document.querySelector('main')?.scrollTo({ top: saved })
    })
    return () => cancelAnimationFrame(raf)
  }, [page, browseFilter])

  // Load the next merged page for the current feed (All or Anime).
  // Stops when a page comes back empty or repeats what we have.
  const loadMoreBrowse = () => {
    const anime = browseFilter === 'anime'
    if (browseLoadingMore || !(anime ? animeHasMore : browseHasMore)) return
    const nextPage = (anime ? animePage : browsePage) + 1
    setBrowseLoadingMore(true)
    getMergedBrowseCatalog(nextPage, anime)
      .then((items) => {
        const setItems = anime ? setAnimeItems : setBrowseItems
        const setHasMore = anime ? setAnimeHasMore : setBrowseHasMore
        setItems((prev) => {
          const seen = new Set(
            prev.map((i) => `${i.id.provider}:${i.id.value}:${i.title.toLowerCase()}`),
          )
          const fresh = withoutDeadTitles(items).filter(
            (i) => !seen.has(`${i.id.provider}:${i.id.value}:${i.title.toLowerCase()}`),
          )
          if (fresh.length === 0) setHasMore(false)
          return [...prev, ...fresh]
        })
        if (items.length === 0) setHasMore(false)
        else if (anime) setAnimePage(nextPage)
        else setBrowsePage(nextPage)
      })
      .catch((e) => showToast(String(e)))
      .finally(() => setBrowseLoadingMore(false))
  }

  // Design change: no Featured rows on Home — the row and its fetch are
  // gone, so Home is just the logo and the search bar.

  const hasActiveDownloads = downloads.some((d) => d.status === 'Downloading')
  const prevDownloadStatusRef = useRef<Record<string, string>>({})

  // Detect download completion anywhere in the app and fire a crisp toast.
  useEffect(() => {
    const prev = prevDownloadStatusRef.current
    const next: Record<string, string> = {}
    for (const d of downloads) {
      next[d.id] = d.status
      if (prev[d.id] === 'Downloading' && d.status === 'Completed') {
        showToast(`Download complete: ${d.title}`)
      }
    }
    prevDownloadStatusRef.current = next
  }, [downloads])

  // Keep polling active downloads even when the user is on another tab.
  useEffect(() => {
    if (!inTauri || !hasActiveDownloads || page === 'downloads') return
    const timer = window.setInterval(() => {
      getDownloads()
        .then((list) => {
          setDownloads(list)
          if (list.some((d) => d.status === 'Completed')) {
            getDownloadedLibrary().then(setLocalLibrary).catch(() => {})
          }
        })
        .catch(() => {})
    }, 2000)
    return () => window.clearInterval(timer)
  }, [inTauri, hasActiveDownloads, page])

  // Load page-specific live data
  useEffect(() => {
    if (!inTauri) return
    if (page === 'history' || page === 'settings') {
      if (page === 'history') setHistoryLoading(true)
      getHistory()
        .then(setHistoryItems)
        .catch(() => {})
        .finally(() => setHistoryLoading(false))
    }
    if (page === 'downloads') {
      getDownloads()
        .then(setDownloads)
        .catch(() => {})
      getDownloadedLibrary()
        .then(setLocalLibrary)
        .catch(() => {})
      const timer = setInterval(() => {
        getDownloads()
          .then((list) => {
            setDownloads(list)
            if (list.some((d) => d.status === 'Completed')) {
              getDownloadedLibrary().then(setLocalLibrary).catch(() => {})
            }
          })
          .catch(() => {})
      }, 1500)
      return () => clearInterval(timer)
    }
  }, [page, browseFilter, inTauri])

  const executeHomeSearch = (rawQuery: string) => {
    const q = rawQuery.trim()
    if (!q) {
      homeSearchSeqRef.current += 1
      setHomeResults([])
      setHomeSearching(false)
      return
    }
    if (!inTauri) {
      setHomeResults(
        mockToCatalog().filter((m) => m.title.toLowerCase().includes(q.toLowerCase())),
      )
      setHomeSearching(false)
      return
    }
    const seq = ++homeSearchSeqRef.current
    setHomeSearching(true)
    searchMedia(q, searchProvider === 'all' ? undefined : searchProvider)
      .then((res) => {
        if (seq === homeSearchSeqRef.current) setHomeResults(withoutDeadTitles(res))
      })
      .catch((e) => {
        if (seq === homeSearchSeqRef.current) showToast(String(e))
      })
      .finally(() => {
        if (seq === homeSearchSeqRef.current) setHomeSearching(false)
      })
  }

  // Debounced Home search with stale-response cancellation
  useEffect(() => {
    if (homeDebounceRef.current !== null) {
      window.clearTimeout(homeDebounceRef.current)
      homeDebounceRef.current = null
    }
    const q = homeQuery.trim()
    if (!q) {
      homeSearchSeqRef.current += 1
      setHomeResults([])
      setHomeSearching(false)
      return
    }
    if (!inTauri) {
      executeHomeSearch(q)
      return
    }
    // Same unified search as Browse — no local-catalog shortcut, or the
    // two pages would show different results for the same query.
    // Keep previous results under the new query until fresh ones
    // land — clearing on every keystroke made search feel broken.
    setHomeSearching(true)
    homeDebounceRef.current = window.setTimeout(() => {
      homeDebounceRef.current = null
      executeHomeSearch(q)
    }, 350)
    return () => {
      if (homeDebounceRef.current !== null) {
        window.clearTimeout(homeDebounceRef.current)
        homeDebounceRef.current = null
      }
    }
  }, [homeQuery, inTauri, searchProvider])

  useEffect(() => {
    setHomeIndex(0)
  }, [homeQuery, homeResults])

  useEffect(() => {
    const el = homeListRef.current?.children[homeIndex] as HTMLElement | undefined
    el?.scrollIntoView({ block: 'nearest' })
  }, [homeIndex])

  // Browse search: identical unified all-sources search to Home.
  useEffect(() => {
    const q = browseQuery.trim()
    if (!q) {
      browseSearchSeqRef.current += 1
      setBrowseSearchResults([])
      setBrowseSearching(false)
      return
    }
    if (!inTauri) {
      setBrowseSearchResults(
        mockToCatalog().filter((m) => m.title.toLowerCase().includes(q.toLowerCase())),
      )
      setBrowseSearching(false)
      return
    }
    const seq = ++browseSearchSeqRef.current
    setBrowseSearching(true)
    const timer = window.setTimeout(() => {
      searchMedia(q, searchProvider === 'all' ? undefined : searchProvider)
        .then((res) => {
          if (seq === browseSearchSeqRef.current)
            setBrowseSearchResults(withoutDeadTitles(res))
        })
        .catch((e) => {
          if (seq === browseSearchSeqRef.current) showToast(String(e))
        })
        .finally(() => {
          if (seq === browseSearchSeqRef.current) setBrowseSearching(false)
        })
    }, 350)
    return () => window.clearTimeout(timer)
  }, [browseQuery, inTauri, searchProvider])

  // A card/history menu's "Play now" / "Download": openDetail opened the
  // title and the streams response picked the best release; act on it
  // once, only for the detail open that asked for it. The ref is
  // consumed here, so a later manual pick never replays the action.
  useEffect(() => {
    const pending = pendingCardActionRef.current
    if (!pending || pending.seq !== detailSeqRef.current || !selectedRelease) return
    pendingCardActionRef.current = null
    if (pending.action === 'play') void handlePlay(selectedRelease)
    else openDownloadSheet()
    // Only the release matters: handlePlay / openDownloadSheet are
    // re-created every render, like the other effects' handlers.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedRelease])

  const closeDetail = () => {
    detailSeqRef.current += 1
    streamSeqRef.current += 1
    setDetailsLoading(false)
    setStreamsLoading(false)
    setSelectedCatalog(null)
    // Back out of the detail: the page slides in reverse (item 8).
    setNavDir(-1)
    setDetailOrigin(null)
    setDetailParked(false)
    // Going back drops the saved sources: reopening the title
    // searches all sources fresh.
    alternativesCacheRef.current.clear()
    alternativesInFlightRef.current.clear()
    alternativesGenRef.current += 1
    alternativesKeyRef.current = null
    setAlternatives([])
    setDrawerAlternatives([])
    setDrawerAltLoading(false)
    setPinnedProvider(null)
    // Batch-download selection belongs to the title being closed.
    setDownloadEpisodeSelection(new Set())
    setDownloadRetrySelection(new Set())
    setSelectSeason(null)
    setEpisodesOpen(false)
  }

  // Apply one getEpisodeStreams response to stream state: releases,
  // serving provider (+ id), provenance, pending confirm and §6 state.
  // The explicit full-length pick is the guard from §7 step 1.
  const applyStreamsResponse = (
    res: Awaited<ReturnType<typeof getEpisodeStreams>>,
    prov: string,
    id: string,
  ) => {
    const served = (res.served_by ?? prov) as ProviderKind
    setServedBy(served)
    setServedId(res.served_id ?? id)
    setReleases(res.releases)
    setSubtitles(res.subtitles)
    const picked = pickRelease(res.releases)
    setSelectedRelease(picked)
    // A card "Play now" / "Download" that found nothing playable has
    // nowhere to go — drop it so it can't fire on a later title.
    if (!picked) pendingCardActionRef.current = null
    // Subtitle for this title: the remembered language first (the one
    // he picked last time), else the first in the list as before.
    setSelectedSubtitle(
      pickSubtitleForPrefs(res.subtitles, playerPrefsRef.current.caption_language),
    )
    setAlternatives(res.alternatives ?? [])
    setPendingCandidate(res.pending_candidate ?? null)
    setNoProvider(res.no_provider ?? null)
    setSwitchedFrom((res.switched_from as ProviderKind | null) ?? null)
    setSwitchReason((res.switch_reason as string | null) ?? null)
    // A landed switch clears the transient status line — the plain-words
    // banner below the action row carries it from here.
    if (res.switched_from) setSwitchNote(null)
  }

  // After the user rejects an ambiguous match ("No, keep looking"), move
  // on: a confident full-length alternative plays, else the next ambiguous
  // one asks, else the §6 not-found state.
  const advanceAfterRejection = (alts: SwitchCandidate[]) => {
    const rejected = rejectedCandidatesRef.current
    const remaining = alts.filter(
      (c) => !rejected.has(`${c.provider}:${c.details.id.value}`),
    )
    const confident = remaining.find(
      (c) => c.confidence >= 0.9 && c.releases.some((r) => !isPreviewRelease(r)),
    )
    if (confident && details) {
      const siblings = details.dubs.map((x) => x.subject_id)
      void loadStreams(confident.provider, confident.details.id.value, selectedSeason, selectedEpisode, siblings, {
        title: details.title,
        year: details.year,
        mediaType: details.media_type,
        autoSwitch: false,
      })
      return
    }
    const nextAsk = remaining.find((c) => c.confidence >= 0.7)
    if (nextAsk) {
      setPendingCandidate(nextAsk)
      setAlternatives(remaining)
      return
    }
    setPendingCandidate(null)
    setNoProvider({
      checked: [
        ...(details ? [details.id.provider] : []),
        ...alts.map((c) => c.provider),
      ].filter((v, i, a) => a.indexOf(v) === i),
      preview_only: false,
      unreachable: [],
      unchecked: [],
    })
  }

  const loadStreams = async (
    prov: string,
    id: string,
    season: number,
    episode: number,
    siblings: string[],
    opts: {
      title?: string | null
      year?: string | null
      mediaType?: string | null
      autoSwitch?: boolean | null
    } = {},
  ) => {
    if (!inTauri) return
    const seq = ++streamSeqRef.current
    setStreamsLoading(true)
    setReleases([])
    setSubtitles([])
    setSelectedRelease(null)
    setPreviewAcked(false)
    setSelectedSubtitle(null)
    setServedBy(prov as ProviderKind)
    setServedId(id)
    setSwitchedFrom(null)
    setSwitchReason(null)
    setSwitchNote(null)
    // Saved sources for this title+episode stay put while switching
    // (no empty flicker, no re-search). Only a cache miss — first
    // open or a different episode — clears the list for a fresh one.
    const savedSources = details
      ? alternativesCacheRef.current.get(
          alternativesKey(details.id.provider, details.id.value, season, episode),
        )
      : undefined
    if (savedSources) {
      setDrawerAlternatives(savedSources.candidates)
      setPinnedProvider(savedSources.pin)
      setDrawerAltLoading(false)
    } else {
      setAlternatives([])
      setDrawerAlternatives([])
    }
    setPendingCandidate(null)
    setNoProvider(null)
    // Live §4 status line: the backend emits the §1 trigger first ("Only
    // a 15-min preview on MovieBox — checking other providers…"), then one
    // event per provider tried ("Checking Dramachi…").
    let unlistenTrigger: (() => void) | null = null
    let unlistenProgress: (() => void) | null = null
    try {
      unlistenTrigger = await listen<{ reason: string; from: string }>(
        'provider-switch-trigger',
        (event) => {
          const fromLabel = providerLabel(event.payload.from)
          setSwitchNote(
            event.payload.reason === 'preview_only'
              ? `Only a 15-min preview on ${fromLabel} — checking other providers…`
              : event.payload.reason === 'preferred_unreachable'
                ? `Couldn't reach ${fromLabel} — checking other providers…`
                : `No streams on ${fromLabel} — checking other providers…`,
          )
        },
      )
      unlistenProgress = await listen<string>('provider-switch-progress', (event) => {
        setSwitchNote(`Checking ${providerLabel(event.payload)}…`)
      })
      const res = await getEpisodeStreams(prov, id, season, episode, siblings, {
        title: opts.title ?? details?.title ?? selectedCatalog?.title ?? null,
        year: opts.year ?? details?.year ?? selectedCatalog?.year ?? null,
        mediaType: opts.mediaType ?? details?.media_type ?? selectedCatalog?.media_type ?? null,
        autoSwitch: opts.autoSwitch ?? autoSwitch,
      })
      if (seq !== streamSeqRef.current) return
      applyStreamsResponse(res, prov, id)
      // A rejected candidate must never be offered again: if the backend
      // returned the same one (e.g. after Retry), advance past it.
      if (res.pending_candidate) {
        const key = `${res.pending_candidate.provider}:${res.pending_candidate.details.id.value}`
        if (rejectedCandidatesRef.current.has(key)) {
          advanceAfterRejection(res.alternatives ?? [])
        }
      }
    } catch (e) {
      if (seq === streamSeqRef.current) showToast(String(e))
    } finally {
      unlistenTrigger?.()
      unlistenProgress?.()
      if (seq === streamSeqRef.current) {
        setStreamsLoading(false)
        // The transient status line ends with the load — a landed switch
        // is carried by the plain-words banner, a pending match by the
        // confirm box, a failure by the §6 state.
        setSwitchNote(null)
      }
    }
  }

  // Titles proven unplayable on every provider (see DEAD_TITLES_KEY
  // above). The ref is the live set; every list load filters through
  // it, and markTitleDead drops a card from all four lists at once.
  const deadTitlesRef = useRef<Set<string> | null>(null)
  const deadTitles = () => {
    if (!deadTitlesRef.current) deadTitlesRef.current = loadDeadTitles()
    return deadTitlesRef.current
  }
  const withoutDeadTitles = (items: CatalogItem[]) => {
    const dead = deadTitles()
    return dead.size === 0 ? items : items.filter((i) => !dead.has(deadTitleKey(i)))
  }
  const markTitleDead = (item: CatalogItem) => {
    const dead = deadTitles()
    dead.add(deadTitleKey(item))
    // Cap the list: drop the oldest entries first (Sets keep
    // insertion order).
    while (dead.size > DEAD_TITLES_MAX) {
      const first = dead.values().next().value
      if (first === undefined) break
      dead.delete(first)
    }
    saveDeadTitles(dead)
    const drop = (list: CatalogItem[]) => list.filter((i) => !dead.has(deadTitleKey(i)))
    setBrowseItems((prev) => drop(prev))
    setAnimeItems((prev) => drop(prev))
    setBrowseSearchResults((prev) => drop(prev))
    setHomeResults((prev) => drop(prev))
  }

  const openDetail = async (
    item: CatalogItem,
    initialSeason?: number,
    initialEpisode?: number,
    pendingAction?: 'play' | 'download',
  ) => {
    const detailSeq = ++detailSeqRef.current
    pendingCardActionRef.current = pendingAction
      ? { action: pendingAction, seq: detailSeq }
      : null
    streamSeqRef.current += 1
    setHomeFocused(false)
    homeInputRef.current?.blur()
    setSelectedCatalog(item)
    // Forward into the detail: the page slides in from the right (item 8).
    setNavDir(1)
    // The detail belongs to the tab it was opened from (item 11a/b):
    // the nav keeps that tab highlighted, and leaving the tab parks
    // the detail instead of closing it.
    setDetailOrigin(page)
    setDetailParked(false)
    setDescExpanded(false)
    // A fresh title starts with no batch-download selection.
    setDownloadEpisodeSelection(new Set())
    setDownloadRetrySelection(new Set())
    setSelectSeason(null)
    setDetails(null)
    setReleases([])
    setSubtitles([])
    setSelectedRelease(null)
    setSelectedSubtitle(null)
    setStreamsLoading(false)
    setDrawerOpen(false)
    setServedBy(item.id.provider)
    setServedId(item.id.value)
    setSwitchedFrom(null)
    setSwitchReason(null)
    setSwitchNote(null)
    setAlternatives([])
    setPendingCandidate(null)
    setNoProvider(null)
    setDrawerAlternatives([])
    setPinnedProvider(null)
    // Fresh open = fresh all-sources search, even for the same title.
    alternativesCacheRef.current.clear()
    alternativesInFlightRef.current.clear()
    alternativesGenRef.current += 1
    alternativesKeyRef.current = null
    setDrawerAltLoading(false)

    if (!inTauri) {
      setDetailsLoading(false)
      const mock = MOCK_MEDIA.find((m) => m.id === item.id.value) ?? MOCK_MEDIA[0]
      const mockSeasons =
        item.media_type === 'series'
          ? [
              {
                number: 1,
                episodes: [
                  { season: 1, number: 1, title: 'Episode 1', overview: null },
                  { season: 1, number: 2, title: 'Episode 2', overview: null },
                  { season: 1, number: 3, title: 'Episode 3', overview: null },
                ],
              },
            ]
          : []
      const mockDetails: MediaDetails = {
        id: item.id,
        title: item.title,
        media_type: item.media_type,
        year: item.year,
        description: mock.synopsis,
        tagline: mock.tagline,
        imdb_rating: mock.rating,
        director: null,
        stars: null,
        prints: null,
        audios: null,
        poster_url: item.poster_url ?? mock.posterUrl,
        duration: mock.duration,
        genres: mock.genres,
        seasons: mockSeasons,
        dubs: [],
      }
      setDetails(mockDetails)
      const sampleVideo =
        'https://commondatastorage.googleapis.com/gtv-videos-bucket/sample/BigBuckBunny.mp4'
      const mockReleases: Release[] = mock.sources.map((s) => ({
        provider: 'moviebox',
        filename: `${mock.title} [${s.quality}]`,
        size_bytes: s.quality === '4K' ? 4_800_000_000 : s.quality === '1080p' ? 2_200_000_000 : 950_000_000,
        quality: s.quality,
        codec: s.codec,
        language: 'English',
        season: item.media_type === 'series' ? 1 : null,
        episode: item.media_type === 'series' ? 1 : null,
        mirrors: [
          {
            label: s.provider,
            resolver_url: sampleVideo,
            direct_file: true,
            headers: [],
          },
        ],
      }))
      setReleases(mockReleases)
      setSelectedRelease(mockReleases[0] ?? null)
      setAlternatives([
        {
          provider: 'moviebox',
          details: mockDetails,
          releases: mockReleases,
          confidence: 1,
        },
        {
          provider: 'fourkhdhub',
          details: { ...mockDetails, id: { provider: 'fourkhdhub', value: mock.id } },
          releases: mockReleases.map((r) => ({ ...r, provider: 'fourkhdhub' as const })).reverse(),
          confidence: 0.9,
        },
        {
          provider: 'addons',
          details: { ...mockDetails, id: { provider: 'addons', value: mock.id } },
          releases: mockReleases.map((r) => ({ ...r, provider: 'addons' as const })),
          confidence: 0.85,
        },
      ])
      return
    }

    setDetailsLoading(true)
    try {
      const prefetchKey = `${item.id.provider}:${item.id.value}`
      const prefetched = detailPrefetchRef.current.get(prefetchKey)
      detailPrefetchRef.current.delete(prefetchKey)
      const d = await (prefetched ??
        getMediaDetails(item.id.provider, item.id.value))
      if (detailSeq !== detailSeqRef.current) return
      setDetails(d)
      const isSeries = d.media_type === 'series' || d.seasons.length > 0
      const matchedSeason =
        isSeries && initialSeason !== undefined
          ? d.seasons.find((s) => s.number === initialSeason)
          : undefined
      const se = isSeries ? (matchedSeason?.number ?? d.seasons[0]?.number ?? 1) : 0
      const activeSeasonObj = isSeries
        ? d.seasons.find((s) => s.number === se) ?? d.seasons[0]
        : undefined
      const matchedEp =
        isSeries && initialEpisode !== undefined
          ? activeSeasonObj?.episodes.find((e) => e.number === initialEpisode)
          : undefined
      const ep = isSeries
        ? (matchedEp?.number ?? activeSeasonObj?.episodes[0]?.number ?? 1)
        : 0
      setSelectedSeason(se)
      setSelectedEpisode(ep)
      const siblings = d.dubs.map((x) => x.subject_id)
      loadStreams(d.id.provider, d.id.value, se, ep, siblings, {
        title: d.title,
        year: d.year,
        mediaType: d.media_type,
      })
    } catch (e) {
      if (detailSeq !== detailSeqRef.current) return
      // Offline: nothing can be checked, and nothing may be marked
      // dead on the strength of a dead connection.
      if (typeof navigator !== 'undefined' && navigator.onLine === false) {
        showToast('You seem to be offline — try reopening this title when you are back online')
        return
      }
      // Details failed (parse error, timeout, not found) — the title
      // may still play from another provider. findAlternatives
      // returns full details per match, so a hit makes the page
      // playable from there instead of a dead card.
      try {
        const isSeriesCard = item.media_type === 'series'
        const found = await findAlternatives(
          item.title,
          item.year,
          item.media_type,
          isSeriesCard ? 1 : 0,
          isSeriesCard ? 1 : 0,
        )
        if (detailSeq !== detailSeqRef.current) return
        const full =
          found.find(
            (c) => c.confidence >= 0.9 && c.releases.some((r) => !isPreviewRelease(r)),
          ) ?? found.find((c) => c.releases.some((r) => !isPreviewRelease(r)))
        if (full) {
          const d2 = full.details
          setDetails(d2)
          const se2 = d2.media_type === 'series' ? (d2.seasons[0]?.number ?? 1) : 0
          const ep2 =
            d2.media_type === 'series' ? (d2.seasons[0]?.episodes[0]?.number ?? 1) : 0
          setSelectedSeason(se2)
          setSelectedEpisode(ep2)
          const siblings2 = d2.dubs.map((x) => x.subject_id)
          showToast(
            `Found it on ${providerLabel(full.provider)} — ${providerLabel(item.id.provider)} couldn't load this title`,
          )
          loadStreams(full.provider, full.details.id.value, se2, ep2, siblings2, {
            title: d2.title,
            year: d2.year,
            mediaType: d2.media_type,
            autoSwitch: false,
          })
          return
        }
      } catch {
        // Fall through to the dead-card path below.
      }
      // No provider has it. A transient failure (timeout, unreachable,
      // rate limit) must not hide a good title — only a definitive
      // miss drops the card from the lists.
      const msg = String(e)
      if (/cannot reach|timed out|rate limited|unavailable/i.test(msg)) {
        showToast(msg)
        return
      }
      markTitleDead(item)
      showToast(`Couldn't load "${item.title}" on any provider — removed from the list`)
    } finally {
      if (detailSeq === detailSeqRef.current) setDetailsLoading(false)
    }
  }

  const handleEpisodeSelect = (se: number, ep: number) => {
    if (!details) return
    setSelectedSeason(se)
    setSelectedEpisode(ep)
    const siblings = details.dubs.map((x) => x.subject_id)
    // Episode changes re-run the switch per episode (§1 series nuance):
    // S01E01 can be full-length on MovieBox while S01E03 is preview-only.
    loadStreams(details.id.provider, details.id.value, se, ep, siblings, {
      title: details.title,
      year: details.year,
      mediaType: details.media_type,
    })
  }

  // Manual fallback (auto-switch OFF): the countermeasures Option 2
  // button. Finds the best full-length match elsewhere and plays it from
  // there; an ambiguous match asks inline instead of auto-playing.
  const handleTryAnotherProvider = async () => {
    if (!details || !inTauri) return
    setStreamsLoading(true)
    setSwitchNote('Checking other providers…')
    try {
      // Reuse the saved all-sources results for this title when we
      // already searched them; only search if there is no saved list.
      const saved = alternativesKeyRef.current
        ? alternativesCacheRef.current.get(alternativesKeyRef.current)
        : undefined
      const found =
        saved?.candidates ??
        (await findAlternatives(
          details.title,
          details.year,
          details.media_type,
          selectedSeason,
          selectedEpisode,
        ))
      const full =
        found.find(
          (c) => c.confidence >= 0.9 && c.releases.some((r) => !isPreviewRelease(r)),
        ) ?? found.find((c) => c.releases.some((r) => !isPreviewRelease(r)))
      if (full) {
        const siblings = details.dubs.map((x) => x.subject_id)
        await loadStreams(full.provider, full.details.id.value, selectedSeason, selectedEpisode, siblings, {
          title: details.title,
          year: details.year,
          mediaType: details.media_type,
          autoSwitch: false,
        })
        return
      }
      const ask = found.find((c) => c.confidence >= 0.7)
      if (ask) {
        setPendingCandidate(ask)
        setAlternatives(found)
        return
      }
      // findAlternatives walks MovieBox + Dramachi + 4KHDHub in the
      // default config (Addons only when a stream addon is installed).
      setNoProvider({
        checked: ['moviebox', 'fourkhdhub', 'dramachi'],
        preview_only: false,
        unreachable: [],
        unchecked: [],
      })
    } catch (e) {
      showToast(String(e))
    } finally {
      setStreamsLoading(false)
      setSwitchNote(null)
    }
  }

  // Next episode in the flat season/episode list (reused by handlePlayNextEpisode).
  const getAdjacentEpisode = (offset: 1 | -1, se?: number, ep?: number) => {
    const curSe = se ?? selectedSeason
    const curEp = ep ?? selectedEpisode
    const flat: { se: number; ep: number }[] = []
    for (const s of activeSeasons) {
      for (const e of s.episodes) flat.push({ se: s.number, ep: e.number })
    }
    const idx = flat.findIndex((x) => x.se === curSe && x.ep === curEp)
    const targetIdx = idx + offset
    return idx >= 0 && targetIdx >= 0 && targetIdx < flat.length ? flat[targetIdx] : null
  }

  const getNextEpisode = (se?: number, ep?: number) => getAdjacentEpisode(1, se, ep)
  const getPrevEpisode = (se?: number, ep?: number) => getAdjacentEpisode(-1, se, ep)

  // Resume position from history: only when past a minute and not nearly done.
  const computeResumeSeconds = (
    prov: string,
    id: string,
    se: number,
    ep: number,
  ): number | undefined => {
    const hit = historyItems.find(
      (h) => h.provider === prov && h.subject_id === id && h.season === se && h.episode === ep,
    )
    if (hit && hit.progress_seconds > 60 && hit.percent < 90) return hit.progress_seconds
    return undefined
  }

  // Open an external link, saying plainly when it can't open. The old
  // `void openExternalUrl(...)` call sites swallowed the rejection, so a
  // broken link (Settings → GitHub) looked like a dead button.
  const openLink = async (url: string) => {
    try {
      await openExternalUrl(url)
    } catch {
      showToast('Could not open that link — no app on this device can open it')
    }
  }

  // Bug 4: open a magnet in a torrent app; when none is installed, show
  // the install dialog (one-tap free LibreTorrent) instead of a bare toast.
  const handleOpenMagnet = async (magnet: string) => {
    try {
      showToast(await openMagnet(magnet))
    } catch (e) {
      if (String(e).includes('No torrent app installed')) setMagnetNoApp(true)
      else showToast(String(e))
    }
  }

  // Stop the active in-app torrent stream (if any) and delete everything
  // it downloaded. Safe to call when nothing is streaming.
  const stopTorrentIfActive = async () => {
    if (!torrentActiveRef.current) return
    torrentActiveRef.current = false
    setTorrentActive(false)
    setTorrentStatus(null)
    try {
      await stopTorrentStream()
    } catch {
      /* already stopped — nothing to clean up */
    }
  }

  // Start a magnet as an in-app stream and return its local stream URL,
  // or null when it fell back to the external torrent app. Size gate: a
  // torrent can eat a mobile-data plan in minutes, so huge files are
  // Wi-Fi-only — but a mobile-friendly file (2–5 GB) may stream over
  // mobile data. Unknown size counts as huge (can't prove it's small).
  // On mobile data with a big file, or when the in-app stream can't
  // start, the magnet opens in a torrent app instead — the old
  // behaviour, never a dead end.
  // Large-file mobile-data note: a small quiet toast only — never a
  // dialog, never blocks. Over 3 GB on mobile data; Wi-Fi, unknown
  // network, unknown size, or 3 GB and under stays silent.
  const notifyLargeOnMobileData = (sizeBytes: number | null) => {
    const WARN_BYTES = 3 * 1024 * 1024 * 1024
    if (!isAndroid || sizeBytes === null || sizeBytes <= WARN_BYTES) return
    void getNetworkType().then((type) => {
      if (type === 'cellular') {
        showToast(`Mobile data · ${formatBytes(sizeBytes)} file`)
      }
    })
  }

  const startInAppTorrent = async (
    magnet: string,
    sizeBytes: number | null,
    choice?: {
      fileIdx?: number | null
      season?: number | null
      episode?: number | null
      durationSeconds?: number | null
      resumeSeconds?: number | null
    },
  ) => {
    if (!inTauri) return null
    const smallEnoughForMobileData =
      sizeBytes !== null && sizeBytes <= MOBILE_FRIENDLY_MAX_BYTES
    try {
      if (!(await isWifiConnected()) && !smallEnoughForMobileData) {
        showToast(
          sizeBytes !== null
            ? `This file is ${formatBytes(sizeBytes)} — big files need Wi-Fi. Opening in a torrent app instead`
            : 'Torrent streaming needs Wi-Fi — opening in a torrent app instead',
        )
        await handleOpenMagnet(magnet)
        return null
      }
    } catch {
      if (!smallEnoughForMobileData) {
        showToast('Could not check Wi-Fi — opening in a torrent app instead')
        await handleOpenMagnet(magnet)
        return null
      }
    }
    torrentStartCancelledRef.current = false
    const startGen = ++torrentStartGenRef.current
    setTorrentStartFailed(false)
    setTorrentReady(false)
    setTorrentBackgroundBoth(true)
    setTorrentTitle(details?.title ?? '')
    setTorrentStarting(true)
    showToast('Finding torrent peers in the background…')
    try {
      const info = await startTorrentStream(magnet, choice)
      if (startGen !== torrentStartGenRef.current) {
        // Cancelled (and possibly superseded by a newer start):
        // ignore this late result. Only stop the backend if no
        // newer start owns the session now.
        if (torrentStartCancelledRef.current) {
          void stopTorrentStream().catch(() => {})
        }
        return null
      }
      // Countdown plate stays up until the caller launches the
      // player and clears it — no silent gap.
      return info
    } catch (e) {
      if (startGen !== torrentStartGenRef.current) return null
      setTorrentStarting(false)
      if (torrentStartCancelledRef.current) return null
      // No peers within the countdown: clean sorry page with
      // Try again / another source — no dump into a torrent app.
      if (String(e).includes('No peers yet')) {
        setTorrentStartFailed(true)
        return null
      }
      // Plain refusals (archive source, not enough space) read as-is.
      if (
        String(e).includes("can't play") ||
        String(e).includes('Not enough space')
      ) {
        showToast(String(e))
        return null
      }
      showToast(`Couldn't start the in-app stream (${e}) — opening in a torrent app instead`)
      await handleOpenMagnet(magnet)
      return null
    }
  }

  const handlePlay = async (
    releaseOverride?: Release | null,
    allowPreview = false,
    internal = false,
    // Auto-recovery state (mirror resolution is flaky — 2026-12-12 a
    // 4KHDHub episode failed twice, then played on the third manual
    // try; the app must do those retries itself): retry the same
    // release twice, then fall back to the next best source, and only
    // then show an error with a Retry button.
    recovery: { sameTries: number; triedUrls: string[] } = { sameTries: 0, triedUrls: [] },
    // One-off player for the detail menu's "Open in MPV": plays this
    // title in MPV without changing the saved default player.
    playerOverride?: string,
  ) => {
    if ((!internal && launchingPlayerRef.current) || detailsLoading) return
    let rel = releaseOverride ?? selectedRelease
    if (!details) {
      if (selectedCatalog) showToast('Details are still unavailable — try reopening this title')
      return
    }
    const item = details
    const title = item.title
    const effectivePlayer = playerOverride ?? player
    // Play from the provider actually serving the streams — after an
    // automatic switch this is Dramachi/4KHDHub, not the detail page's
    // provider, and the subject id is that provider's own id.
    const prov = servedBy
    const id = servedId ?? item.id.value
    if (!inTauri) {
      const sampleVideo =
        'https://commondatastorage.googleapis.com/gtv-videos-bucket/sample/BigBuckBunny.mp4'
      const activeUrl = rel?.mirrors[0]?.resolver_url || sampleVideo
      const previewSeason = item.media_type === 'series' ? selectedSeason : 0
      const previewEpisode = item.media_type === 'series' ? selectedEpisode : 0
      setBuiltinSession({
        session_id: Date.now(),
        backend: 'html5',
        provider: prov,
        subject_id: id,
        title,
        display_title:
          item.media_type === 'series' && previewSeason > 0 && previewEpisode > 0
            ? `${title} · S${String(previewSeason).padStart(2, '0')}E${String(previewEpisode).padStart(2, '0')}`
            : title,
        cover_url: details?.poster_url ?? item.poster_url,
        media_type: item.media_type,
        year: details?.year ?? item.year,
        season: previewSeason,
        episode: previewEpisode,
        stream_url: activeUrl,
        remux_url: null,
        probe_url: null,
        sub_track_base: null,
        subtitle_url: null,
        stream_kind: 'video',
        is_local: false,
        is_live: false,
        resume_seconds: 0,
        next_season: item.media_type === 'series' ? previewSeason : null,
        next_episode: item.media_type === 'series' ? previewEpisode + 1 : null,
        prev_season: item.media_type === 'series' && previewEpisode > 1 ? previewSeason : null,
        prev_episode: item.media_type === 'series' && previewEpisode > 1 ? previewEpisode - 1 : null,
        auto_next: true,
        quality_options: releases.map((r) => ({
          label: r.quality ?? 'Auto',
          streamUrl: r.mirrors[0]?.resolver_url || sampleVideo,
          remuxUrl: null,
          probeUrl: null,
          subTrackBase: null,
          streamKind: 'video',
          isPreview: false,
        })),
      })
      return
    }

    const detailSeq = detailSeqRef.current
    const launchGen = ++launchGenRef.current
    launchingPlayerRef.current = true
    setLaunchingPlayer(true)
    // Declared outside the try so the catch can stop the stream if the
    // player fails to launch after it started.
    let directUrl: string | null = null
    let allReleases = releases
    try {
      let activeSub = selectedSubtitle
      if (!rel) {
        const siblings = item.dubs.map((x) => x.subject_id)
        const streamSeq = ++streamSeqRef.current
        const res = await getEpisodeStreams(prov, id, selectedSeason, selectedEpisode, siblings, {
          title: item.title,
          year: item.year,
          mediaType: item.media_type,
          autoSwitch,
        })
        if (detailSeq !== detailSeqRef.current || streamSeq !== streamSeqRef.current) return
        applyStreamsResponse(res, prov, id)
        allReleases = res.releases
        rel = pickRelease(res.releases)
        activeSub = pickSubtitleForPrefs(res.subtitles, playerPrefsRef.current.caption_language)
        if (!rel && res.pending_candidate) {
          showToast(
            `Found a possible match on ${providerLabel(res.pending_candidate.provider)} — confirm it above first`,
          )
          return
        }
      }
      if (!rel) {
        showToast('No playable stream sources available')
        return
      }
      // Quiet mobile-data note (first attempt only). A huge torrent
      // on mobile data is diverted to a torrent app below, so it
      // needs no note.
      if (
        recovery.sameTries === 0 &&
        recovery.triedUrls.length === 0 &&
        !(
          isTorrentRelease(rel) &&
          rel.size_bytes !== null &&
          rel.size_bytes > MOBILE_FRIENDLY_MAX_BYTES
        )
      ) {
        notifyLargeOnMobileData(rel.size_bytes)
      }
      // Torrent release: never send a magnet to the built-in player.
      // Play it inside Playora (in-app torrent stream) — over Wi-Fi,
      // or over mobile data when the file is mobile-friendly sized.
      // Big files on mobile data, or a stream that can't start, open
      // in a torrent app instead (startInAppTorrent handles it).
      if (isTorrentRelease(rel)) {
        // Next best source across every provider, ready if this
        // torrent has no peers — offer it on the sorry page.
        const pools: { owner: SwitchCandidate | null; rel: Release }[] = [
          ...allReleases.map((r) => ({ owner: null, rel: r })),
          ...[...alternatives, ...drawerAlternatives]
            .filter((c) => c.provider !== prov)
            .flatMap((c) => c.releases.map((r) => ({ owner: c, rel: r }))),
        ]
        const currentUrl = rel.mirrors[0]?.resolver_url
        const nextBest = pools
          .filter((x) => x.rel.mirrors[0]?.resolver_url !== currentUrl)
          .sort((a, b) => sourceScore(b.rel) - sourceScore(a.rel))[0]
        setTorrentNextSource(
          nextBest
            ? `${providerLabel(nextBest.owner?.provider ?? prov)} · ${nextBest.rel.quality ?? 'Auto'}`
            : null,
        )
        torrentTryAnotherRef.current = nextBest
          ? () => {
              cancelTorrentStart()
              let tries = 0
              const attempt = () => {
                if (!launchingPlayerRef.current || tries++ > 10) {
                  if (nextBest.owner) handlePickCandidateRelease(nextBest.owner, nextBest.rel)
                  void handlePlay(nextBest.rel, false, true, undefined, playerOverride)
                } else {
                  window.setTimeout(attempt, 500)
                }
              }
              window.setTimeout(attempt, 600)
            }
          : null
        torrentRetryRef.current = () => void handlePlay(rel, false, true, undefined, playerOverride)
        const info = await startInAppTorrent(
          rel.mirrors[0]?.resolver_url ?? '',
          rel.size_bytes,
          {
            fileIdx: rel.file_idx,
            season: selectedSeason,
            episode: selectedEpisode,
            durationSeconds: parseDurationSeconds(item.duration),
            resumeSeconds: computeResumeSeconds(prov, id, selectedSeason, selectedEpisode),
          },
        )
        if (!info) return
        await awaitTorrentPlayGate()
        if (torrentStartCancelledRef.current) return
        directUrl = info.stream_url
        if (info.subtitle_url && !activeSub) {
          activeSub = { url: info.subtitle_url, name: 'Torrent subtitles' }
        }
      }
      // Preview-only title: never silently auto-play the 15-min preview.
      // The user must tap "Play preview anyway" in the inline warning
      // first (allowPreview) or have already accepted it (previewAcked).
      // A deliberately chosen preview when a full-length release also
      // exists is fine — this guard only fires when *all* are previews.
      // A torrent stream is always full-length, so it skips the guard.
      if (
        !directUrl &&
        !allowPreview &&
        !previewAcked &&
        isPreviewRelease(rel) &&
        allReleases.length > 0 &&
        allReleases.every(isPreviewRelease)
      ) {
        showToast('Only a 15-min preview is available — tap "Play preview anyway" to play it')
        return
      }
      const isSeries = item?.media_type === 'series' || (item?.seasons?.length ?? 0) > 0
      const next = isSeries ? getNextEpisode() : null
      const prev = isSeries ? getPrevEpisode() : null
      const resumeSeconds = computeResumeSeconds(prov, id, selectedSeason, selectedEpisode)
      const req = {
        player: effectivePlayer,
        provider: prov,
        subject_id: id,
        title,
        cover_url: item?.poster_url ?? selectedCatalog?.poster_url ?? null,
        media_type: item?.media_type ?? selectedCatalog?.media_type ?? 'movie',
        year: item?.year ?? selectedCatalog?.year ?? null,
        season: selectedSeason,
        episode: selectedEpisode,
        release: directUrl ? null : rel,
        direct_url: directUrl,
        subtitle_url: activeSub?.url ?? null,
        resume_seconds: resumeSeconds ?? null,
        next_season: next?.se ?? null,
        next_episode: next?.ep ?? null,
        prev_season: prev?.se ?? null,
        prev_episode: prev?.ep ?? null,
        auto_next: playerPrefsRef.current.auto_next,
        captions_enabled: playerPrefsRef.current.captions_enabled,
        caption_theme: playerPrefsRef.current.caption_theme,
        caption_size: playerPrefsRef.current.caption_size,
        brightness: playerPrefsRef.current.brightness,
        volume: playerPrefsRef.current.volume,
        speed: playerPrefsRef.current.speed,
        quality: cappedQuality(rel.quality, playerPrefsRef.current.quality),
        all_releases: allReleases,
      }
      // Remember the quality actually sent, so the poll can tell a
      // user-picked quality apart from this launch value (see above).
      lastSentQualityRef.current = req.quality

      // Desktop mpv: try in-window playback first — the video renders
      // inside the app over the viewport div. Any failure falls back
      // to a separate mpv window; playMedia runs either way.
      if (!isAndroid && effectivePlayer === 'mpv') {
        await prepareEmbedForPlayback()
      }
      const msg = await playMedia({
        ...req,
        player: effectivePlayer,
      })
      // Mark the stream active before the stale-detail check below, so
      // the stop hooks always see it — otherwise a stream started here
      // could keep running unseen if the detail changed mid-launch.
      if (directUrl) {
        torrentActiveRef.current = true
        setTorrentActive(true)
      }
      if (detailSeq !== detailSeqRef.current) return
      showToast(msg)
      if ((isAndroid && effectivePlayer === 'builtin') || (!isAndroid && effectivePlayer !== 'builtin')) {
        const hit = historyItems.find(
          (h) =>
            h.provider === prov &&
            h.subject_id === id &&
            h.season === selectedSeason &&
            h.episode === selectedEpisode,
        )
        androidTrackRef.current = {
          provider: prov,
          subjectId: id,
          season: selectedSeason,
          episode: selectedEpisode,
          duration: hit?.duration_seconds ?? 0,
          title,
        }
        androidLastSavedRef.current = 0
        setPlayerPolling(true)
        markDesktopStarting()
      }
    } catch (e) {
      // Launch failed: drop the embedded video window too, so a
      // later Play starts from a clean state.
      teardownVideoEmbed(true)
      // If the player failed to launch after the torrent stream started,
      // stop the stream so it doesn't keep downloading unseen. Direct
      // stop (not stopTorrentIfActive): the active flag is only set
      // after a successful launch, so it would no-op here.
      if (directUrl) {
        torrentActiveRef.current = false
        setTorrentActive(false)
        void stopTorrentStream().catch(() => {})
      }
      if (detailSeq !== detailSeqRef.current) return
      // Auto-recovery: never dead-end on a flaky mirror. Retry the
      // same release twice with short backoff, then the next best
      // source across providers; only then a plain error + Retry.
      const currentUrl = rel?.mirrors[0]?.resolver_url
      if (rel && !directUrl && recovery.sameTries < 2) {
        showToast('Trying again…')
        await new Promise((r) => window.setTimeout(r, 800 * (recovery.sameTries + 1)))
        if (detailSeq !== detailSeqRef.current) return
        await handlePlay(rel, allowPreview, true, {
          sameTries: recovery.sameTries + 1,
          triedUrls: recovery.triedUrls,
        }, playerOverride)
        return
      }
      if (rel && !directUrl && recovery.triedUrls.length < 4) {
        const tried = new Set([...recovery.triedUrls, ...(currentUrl ? [currentUrl] : [])])
        const pools: { owner: SwitchCandidate | null; rel: Release }[] = [
          ...allReleases.map((r) => ({ owner: null, rel: r })),
          ...[...alternatives, ...drawerAlternatives]
            .filter((c) => c.provider !== prov)
            .flatMap((c) => c.releases.map((r) => ({ owner: c, rel: r }))),
        ]
        const nextBest = pools
          .filter(
            (x) =>
              !tried.has(x.rel.mirrors[0]?.resolver_url ?? '') &&
              (allowPreview || previewAcked || !isPreviewRelease(x.rel)),
          )
          .sort((a, b) => sourceScore(b.rel) - sourceScore(a.rel))[0]
        if (nextBest) {
          showToast(
            `That source didn't work — trying ${providerLabel(nextBest.owner?.provider ?? prov)} ${nextBest.rel.quality ?? ''}`.trim(),
          )
          if (nextBest.owner) handlePickCandidateRelease(nextBest.owner, nextBest.rel)
          else setSelectedRelease(nextBest.rel)
          await handlePlay(nextBest.rel, allowPreview, true, {
            sameTries: 0,
            triedUrls: [...tried],
          }, playerOverride)
          return
        }
      }
      setConfirmAction({
        title: "Couldn't play this title",
        body: `${String(e)} We retried automatically and tried the other sources. Check your connection, then retry.`,
        confirmLabel: 'Retry',
        onConfirm: () => void handlePlay(rel, allowPreview, false, undefined, playerOverride),
      })
    } finally {
      // A Cancel (or newer launch) already reset/superseded this
      // launch — don't clear the newer launch's state.
      if (launchGen === launchGenRef.current) {
        launchingPlayerRef.current = false
        setLaunchingPlayer(false)
        setTorrentStarting(false)
      }
    }
  }

  const playAdjacentEpisode = async (offset: 1 | -1) => {
    if (launchingPlayerRef.current || !details || activeSeasons.length === 0) return
    const target = getAdjacentEpisode(offset)
    if (!target) return

    const detailSeq = detailSeqRef.current
    const streamSeq = ++streamSeqRef.current
    const item = details
    const launchGen = ++launchGenRef.current
    launchingPlayerRef.current = true
    setTorrentNextSource(null)
    torrentTryAnotherRef.current = null
    setSelectedSeason(target.se)
    setSelectedEpisode(target.ep)
    setPreviewAcked(false)
    setLaunchingPlayer(true)
    // Declared outside the try so the catch can stop the stream if the
    // player fails to launch after it started.
    let nextDirectUrl: string | null = null
    try {
      const siblings = item.dubs.map((x) => x.subject_id)
      // Next-episode auto-play re-runs the switch for the new episode
      // instead of assuming the same provider still serves it.
      const res = await getEpisodeStreams(item.id.provider, item.id.value, target.se, target.ep, siblings, {
        title: item.title,
        year: item.year,
        mediaType: item.media_type,
        autoSwitch,
      })
      if (detailSeq !== detailSeqRef.current || streamSeq !== streamSeqRef.current) return
      applyStreamsResponse(res, item.id.provider, item.id.value)
      const nextRel = pickRelease(res.releases)
      const nextSub = pickSubtitleForPrefs(
        res.subtitles,
        playerPrefsRef.current.caption_language,
      )
      if (!nextRel) {
        if (res.pending_candidate) {
          showToast(
            `Found a possible match for S${target.se}E${target.ep} on ${providerLabel(res.pending_candidate.provider)} — confirm it on the detail page`,
          )
        } else {
          showToast(`No streams found for S${target.se}E${target.ep}`)
        }
        return
      }
      // A torrent-only next episode plays in-app, same as handlePlay
      // (Wi-Fi, or mobile data for a mobile-friendly size) —
      // pickRelease only falls back to a magnet when nothing else
      // exists, and startInAppTorrent falls back to the torrent app
      // when the in-app stream can't start.
      if (isTorrentRelease(nextRel)) {
        torrentRetryRef.current = () => playAdjacentEpisode(offset)
        const info = await startInAppTorrent(
          nextRel.mirrors[0]?.resolver_url ?? '',
          nextRel.size_bytes,
          {
            fileIdx: nextRel.file_idx,
            season: target.se,
            episode: target.ep,
            durationSeconds: parseDurationSeconds(item.duration),
          },
        )
        if (!info) return
        await awaitTorrentPlayGate()
        if (torrentStartCancelledRef.current) return
        nextDirectUrl = info.stream_url
        torrentSubtitleUrlRef.current = info.subtitle_url
      }
      // Never silently auto-play a preview-only next episode — this path
      // is also the in-player auto-next. Leave the warning on the detail
      // page for the user to accept explicitly.
      if (res.releases.length > 0 && res.releases.every(isPreviewRelease)) {
        showToast(`Only a 15-min preview is available for S${target.se}E${target.ep}`)
        return
      }
      const following = getNextEpisode(target.se, target.ep)
      const preceding = getPrevEpisode(target.se, target.ep)
      const req = {
        player,
        provider: (res.served_by ?? item.id.provider) as ProviderKind,
        subject_id: res.served_id ?? item.id.value,
        title: item.title,
        cover_url: item.poster_url,
        media_type: item.media_type,
        year: item.year,
        season: target.se,
        episode: target.ep,
        release: nextDirectUrl ? null : nextRel,
        direct_url: nextDirectUrl,
        subtitle_url: nextSub?.url ?? torrentSubtitleUrlRef.current ?? null,
        resume_seconds: null,
        next_season: following?.se ?? null,
        next_episode: following?.ep ?? null,
        prev_season: preceding?.se ?? null,
        prev_episode: preceding?.ep ?? null,
        auto_next: playerPrefsRef.current.auto_next,
        captions_enabled: playerPrefsRef.current.captions_enabled,
        caption_theme: playerPrefsRef.current.caption_theme,
        caption_size: playerPrefsRef.current.caption_size,
        brightness: playerPrefsRef.current.brightness,
        volume: playerPrefsRef.current.volume,
        speed: playerPrefsRef.current.speed,
        quality: cappedQuality(nextRel.quality, playerPrefsRef.current.quality),
        all_releases: res.releases,
      }
      // Remember the quality actually sent (see handlePlay above).
      lastSentQualityRef.current = req.quality
      // Next/previous episode: same in-window prepare as handlePlay —
      // the existing embedded window is reused when there is one.
      if (!isAndroid && player === 'mpv') {
        await prepareEmbedForPlayback()
      }
      const msg = await playMedia({
        ...req,
        player,
      })
      // Mark the stream active before the stale-detail check, same as
      // handlePlay — the stop hooks must always see it.
      if (nextDirectUrl) {
        torrentActiveRef.current = true
        setTorrentActive(true)
      }
      if (detailSeq !== detailSeqRef.current || streamSeq !== streamSeqRef.current) return
      showToast(msg)
      if ((isAndroid && player === 'builtin') || (!isAndroid && player !== 'builtin')) {
        androidTrackRef.current = {
          provider: (res.served_by ?? item.id.provider) as ProviderKind,
          subjectId: res.served_id ?? item.id.value,
          season: target.se,
          episode: target.ep,
          duration: 0,
          title: item.title,
        }
        androidLastSavedRef.current = 0
        setPlayerPolling(true)
        markDesktopStarting()
      }
    } catch (e) {
      // Episode switch failed: drop the embedded video window too.
      teardownVideoEmbed(true)
      if (nextDirectUrl) {
        torrentActiveRef.current = false
        setTorrentActive(false)
        void stopTorrentStream().catch(() => {})
      }
      if (detailSeq === detailSeqRef.current) showToast(String(e))
    } finally {
      if (launchGen === launchGenRef.current) {
        launchingPlayerRef.current = false
        setLaunchingPlayer(false)
        setTorrentStarting(false)
      }
    }
  }

  const handlePlayNextEpisode = () => playAdjacentEpisode(1)
  const handlePlayPrevEpisode = () => playAdjacentEpisode(-1)

  useEffect(() => {
    handlePlayNextEpisodeRef.current = handlePlayNextEpisode
    handlePlayPrevEpisodeRef.current = handlePlayPrevEpisode
  })

  // Slide-to-download (item 2): the download icon flies from the
  // slide's end to the Downloads nav icon. holdPointRef is the fly
  // origin — set from the slide track when the slide commits.
  const holdPointRef = useRef<{ x: number; y: number } | null>(null)
  const slideDownloadRef = useRef<HTMLDivElement | null>(null)
  const [flyIcon, setFlyIcon] = useState<{
    x: number
    y: number
    tx: number
    ty: number
    // Toast shown when the icon lands (single: "Download started:
    // <title>"; batch: the plain summary, e.g. "Downloading 10
    // episodes · 2 skipped — no downloadable source").
    toast: string
    key: number
  } | null>(null)

  // Fly a download icon from the finger to the Downloads icon in the
  // bottom nav (or the top nav on desktop) — the toast follows when
  // it lands. Declared before handleDownload, which calls it for
  // quiet (hold-to-download) starts.
  const flyDownloadIcon = (toast: string) => {
    // TEMP-DEBUG (post-1.1.0 fly fix): prove on-device whether the
    // fly fires at all and where it is aimed. Remove once confirmed.
    const target = document
      .querySelector('[aria-label="Downloads"]')
      ?.getBoundingClientRect()
    console.log('[fly-debug] flyDownloadIcon', {
      toast,
      targetFound: !!target,
      from: holdPointRef.current,
    })
    const tx = target ? target.left + target.width / 2 : window.innerWidth / 2
    const ty = target ? target.top + target.height / 2 : window.innerHeight - 48
    const from = holdPointRef.current ?? {
      x: window.innerWidth / 2,
      y: window.innerHeight / 2,
    }
    setFlyIcon({ x: from.x, y: from.y, tx, ty, toast, key: Date.now() })
  }

  const handleDownload = async (
    releaseOverride?: Release,
    recovery: { sameTries: number; triedUrls: string[] } = { sameTries: 0, triedUrls: [] },
    opts?: { provider?: string; pool?: Release[]; quiet?: boolean },
  ) => {
    if (!inTauri) {
      showToast('Launch via Tauri to download media')
      return
    }
    const rel = releaseOverride ?? selectedRelease
    if (!rel || !details) {
      showToast('Select a stream source first')
      return
    }
    // Torrent sources download in-app now (same engine as streaming)
    // — no refusal, progress shows in Downloads like any other file.
    // Retries and re-taps reuse the one entry for this file
    // (start_download is idempotent per destination), so the cascade
    // below can never pile up phantom entries.
    const start = async () => {
      try {
        const isSeries = details.media_type === 'series' || details.seasons.length > 0
        const item = await startDownload({
          provider: opts?.provider ?? servedBy,
          title: details.title,
          is_series: isSeries,
          season: selectedSeason,
          episode: selectedEpisode,
          release: rel,
          cover_url: details.poster_url ?? null,
        })
        if (item.status === 'Completed') {
          // TEMP-DEBUG (post-1.1.0 fly fix): this branch skips the
          // fly on purpose (nothing new started) — log it so a
          // missing fly on a re-download is not mistaken for a
          // broken fly. Remove once confirmed.
          console.log('[fly-debug] skip fly: already downloaded', details.title)
          showToast('Already downloaded — find it in Downloads')
        } else if (opts?.quiet) {
          // Slide-to-download (item 2): no toast and no jump to the
          // Downloads page yet — the icon flies to the nav first and
          // the toast pops when it lands.
          flyDownloadIcon(`Download started: ${details.title}`)
        } else {
          showToast(`Download started: ${item.title}`)
        }
        // Refresh the list so the Downloads nav badge (+1, item 8)
        // appears right away, even off the Downloads page.
        void getDownloads().then(setDownloads).catch(() => {})
        // After the started toast so the quiet mobile-data note is
        // the one that stays visible (first attempt only).
        if (recovery.sameTries === 0 && recovery.triedUrls.length === 0) {
          notifyLargeOnMobileData(rel.size_bytes)
        }
        if (!opts?.quiet) setPage('downloads')
      } catch (e) {
        // Same flaky-mirror recovery as Play: retry twice, then the
        // next best release, only then a plain error with Retry.
        if (recovery.sameTries < 2) {
          showToast('Trying again…')
          await new Promise((r) => window.setTimeout(r, 800 * (recovery.sameTries + 1)))
          await handleDownload(rel, { ...recovery, sameTries: recovery.sameTries + 1 }, opts)
          return
        }
        const tried = new Set([
          ...recovery.triedUrls,
          ...(rel.mirrors[0]?.resolver_url ? [rel.mirrors[0].resolver_url] : []),
        ])
        const nextBest =
          recovery.triedUrls.length < 4
            ? (opts?.pool ?? releases)
                .filter(
                  (r) =>
                    !tried.has(r.mirrors[0]?.resolver_url ?? '') &&
                    downloadBlockReason(r, isAndroid) === null,
                )
                .sort((a, b) => sourceScore(b) - sourceScore(a))[0]
            : undefined
        if (nextBest) {
          showToast(`That source didn't work — trying ${nextBest.quality ?? 'another source'}`)
          setSelectedRelease(nextBest)
          await handleDownload(nextBest, { sameTries: 0, triedUrls: [...tried] }, opts)
          return
        }
        setConfirmAction({
          title: "Couldn't download this title",
          body: `${String(e)} We retried automatically and tried the other sources. Check your connection, then retry.`,
          confirmLabel: 'Retry',
          onConfirm: () => void handleDownload(rel, undefined, opts),
        })
      }
    }
    // A preview copy is only 15 minutes — never file it as the full
    // movie without the user knowing.
    if (isPreviewRelease(rel)) {
      setConfirmAction({
        title: 'Only a 15-min preview',
        body: 'This source is a 15-minute preview, not the full movie. Download the preview anyway?',
        confirmLabel: 'Download preview',
        onConfirm: () => void start(),
      })
      return
    }
    await start()
  }

  // Favourite haptic (item 13): a short buzz on add/remove, the same
  // tactile feel delete has — a no-op where vibration isn't available
  // (desktop browsers).
  const buzzFavorite = () => {
    try {
      navigator.vibrate?.(15)
    } catch {}
  }

  const handleToggleFavorite = async () => {
    if (!details) return
    if (!inTauri) {
      showToast('Preview mode: favorites persist in Tauri')
      return
    }
    try {
      const nowFav = await toggleFavorite(details.id.provider, details)
      const updated = await getFavorites()
      setFavorites(updated)
      buzzFavorite()
      showToast(nowFav ? 'Added to favourites' : 'Removed from favourites')
    } catch (e) {
      showToast(String(e))
    }
  }

  // Card menu favourite: toggle_favorite only matches on provider +
  // subject id, so the same minimal details object the Favorites
  // screen builds from a FavoriteItem works from a CatalogItem too.
  const isFavoriteItem = (item: CatalogItem) =>
    favorites.some((f) => f.provider === item.id.provider && f.subject_id === item.id.value)

  const handleToggleFavoriteItem = async (item: CatalogItem) => {
    if (!inTauri) {
      showToast('Preview mode: favorites persist in Tauri')
      return
    }
    try {
      const nowFav = await toggleFavorite(item.id.provider, {
        id: item.id,
        title: item.title,
        media_type: item.media_type,
        year: item.year,
        description: null,
        tagline: null,
        imdb_rating: null,
        director: null,
        stars: null,
        prints: null,
        audios: null,
        poster_url: item.poster_url,
        duration: null,
        genres: [],
        seasons: [],
        dubs: [],
      })
      setFavorites(await getFavorites())
      buzzFavorite()
      showToast(nowFav ? 'Added to favourites' : 'Removed from favourites')
    } catch (e) {
      showToast(String(e))
    }
  }

  const updatePlayerPrefs = (patch: Partial<PlayerPrefs>) => {
    // Merge against the ref, not state: the player poll calls this
    // from a 2s-interval closure that would otherwise merge against
    // prefs from when polling started and clobber newer changes.
    const next = { ...playerPrefsRef.current, ...patch }
    // Refresh the ref synchronously, so a next-episode launch in the
    // same tick already reads the new values (state updates land on
    // the next render, which is too late for that launch).
    playerPrefsRef.current = next
    setPlayerPrefs(next)
    if (!inTauri) return
    if (prefsSaveTimerRef.current !== null) {
      window.clearTimeout(prefsSaveTimerRef.current)
    }
    prefsSaveTimerRef.current = window.setTimeout(() => {
      prefsSaveTimerRef.current = null
      savePlayerPrefs(next).catch((e) => showToast(String(e)))
    }, 150)
  }

  const persistSettings = (
    nextPlayer: string,
    nextProvider: ProviderKind,
    nextDir: string,
    nextAutoSwitch: boolean = autoSwitch,
  ) => {
    setPlayer(nextPlayer)
    setProvider(nextProvider)
    setDownloadDir(nextDir)
    setAutoSwitch(nextAutoSwitch)
    if (inTauri) {
      saveSettings(nextPlayer, nextProvider, nextDir, nextAutoSwitch).catch((e) =>
        showToast(String(e)),
      )
    }
  }

  // --- Track 1: Settings redesign helpers --------------------------------
  // Back from a Settings sub-screen: player options are children of 'player',
  // everything else returns straight to the main list.
  const backFromSettingsView = () =>
    setSettingsView((v) =>
      v === 'tester'
        ? 'advanced'
        : v === 'licences'
          ? 'about'
          : 'main',
    )

  // One-tap free stream addon presets (Torrentio, Peerflix).
  const findPresetAddon = (needle: string) =>
    addons.find((a) => a.manifest_url.toLowerCase().includes(needle)) ?? null

  const torrentioAddon = findPresetAddon('torrentio')
  const peerflixAddon = findPresetAddon('peerflix.mov')

  const handleToggleAddonPreset = async (
    presetId: string,
    label: string,
    existing: (typeof addons)[number] | null,
  ) => {
    if (!inTauri) {
      showToast('Preview mode: install addons in the Tauri app')
      return
    }
    try {
      if (existing) {
        setAddons(await removeAddon(existing.manifest_url))
        showToast(`${label} removed`)
      } else {
        setAddons(await installAddonPreset(presetId))
        showToast(`${label} installed`)
      }
    } catch (e) {
      showToast(String(e))
    }
  }

  // Smooth scrolling (Advanced): apply the mode through the native
  // refresh-rate plugin; a failure (plugin absent) stays silent and Auto
  // remains selected — the user never sees the missing plugin.
  const handleSetRefreshRate = async (mode: RefreshRateMode) => {
    if (!inTauri) {
      setRefreshRateState('auto')
      return
    }
    try {
      await setRefreshRate(mode)
      setRefreshRateState(mode)
      try {
        window.localStorage.setItem(REFRESH_RATE_KEY, mode)
      } catch {
        /* storage unavailable — the mode still applies for this session */
      }
    } catch {
      setRefreshRateState('auto')
      try {
        window.localStorage.removeItem(REFRESH_RATE_KEY)
      } catch {
        /* nothing to clear */
      }
    }
  }

  // Favorites list screen: a FavoriteItem has no full MediaDetails, but
  // toggle_favorite only matches on provider + subject id, so a minimal
  // details object built from the item is enough to remove it.
  const favoriteToCatalog = (f: FavoriteItem): CatalogItem => ({
    id: { provider: (f.provider as ProviderKind) || 'moviebox', value: f.subject_id },
    title: f.title,
    media_type: f.stype === 2 ? 'series' : 'movie',
    year: f.release_year || null,
    poster_url: f.cover_url,
    season_count: null,
  })

  const handleRemoveFavorite = async (f: FavoriteItem) => {
    if (!inTauri) return
    try {
      await toggleFavorite(f.provider, {
        id: { provider: (f.provider as ProviderKind) || 'moviebox', value: f.subject_id },
        title: f.title,
        media_type: f.stype === 2 ? 'series' : 'movie',
        year: f.release_year || null,
        description: null,
        tagline: null,
        imdb_rating: null,
        director: null,
        stars: null,
        prints: null,
        audios: null,
        poster_url: f.cover_url,
        duration: null,
        genres: [],
        seasons: [],
        dubs: [],
      })
      setFavorites(await getFavorites())
    } catch (e) {
      showToast(String(e))
    }
  }

  // --- Stream addons (Chunk 3) ---------------------------------------------
  const refreshAddons = async () => {
    if (!inTauri) return
    setAddonsLoading(true)
    try {
      setAddons(await getAddons())
    } catch (e) {
      showToast(String(e))
    } finally {
      setAddonsLoading(false)
    }
  }

  // Load the installed addons + downloaded-library totals whenever
  // Settings opens (the totals drive the "Storage used" row).
  useEffect(() => {
    if (page === 'settings') {
      void refreshAddons()
      if (inTauri) {
        getDownloadedLibrary()
          .then((lib) => {
            setLocalLibrary(lib)
            setStorageInfo({
              bytes: lib.reduce((s, f) => s + (f.size_bytes || 0), 0),
              files: lib.length,
            })
          })
          .catch(() => setStorageInfo(null))
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [page])

  // Leaving Settings always returns to the main list, never a sub-screen.
  useEffect(() => {
    if (page !== 'settings') setSettingsView('main')
  }, [page])

  // Re-apply the saved smooth-scrolling mode on launch. On builds
  // without the Android refresh-rate plugin the row hides instead.
  useEffect(() => {
    if (!inTauri) return
    void getMaxRefreshRate().then((info) => {
      if (!info) setRefreshRateSupported(false)
    })
    let saved: string | null = null
    try {
      saved = window.localStorage.getItem(REFRESH_RATE_KEY)
    } catch {
      /* storage unavailable — stay on Auto */
    }
    if (saved !== '60' && saved !== 'max') return
    setRefreshRate(saved).catch(() => {
      setRefreshRateState('auto')
      try {
        window.localStorage.removeItem(REFRESH_RATE_KEY)
      } catch {
        /* nothing to clear */
      }
    })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [inTauri])

  const handleRemoveAddon = async (addon: UiAddon) => {
    if (!inTauri) return
    try {
      setAddons(await removeAddon(addon.manifest_url))
      showToast(`${addon.name} removed`)
    } catch (e) {
      showToast(String(e))
    }
  }

  // --- In-app updates -------------------------------------------------------
  const handleCheckUpdate = async () => {
    if (!inTauri) {
      showToast('Preview mode: updates check in the Tauri app')
      return
    }
    setUpdateChecking(true)
    setUpdateStatus(null)
    try {
      const info = await checkAppUpdate(true)
      setUpdateInfo(info)
      setUpdateLastChecked(info.checked_at)
    } catch (e) {
      showToast(String(e))
    } finally {
      setUpdateChecking(false)
    }
  }

  const handleToggleAutoUpdate = async (next: boolean) => {
    setAutoUpdate(next)
    if (!inTauri) return
    try {
      const saved = await saveUpdateSettings(next)
      setUpdateLastChecked(saved.last_update_check)
    } catch (e) {
      showToast(String(e))
    }
  }

  // "Not now": hide the update notice for the current latest version only.
  // A later check that finds a newer version does not match the stored one,
  // so the notice reappears on its own.
  const handleDismissUpdate = () => {
    const v = updateInfo?.latest_version
    if (!v) return
    setDismissedUpdateVersion(v)
    try {
      window.localStorage.setItem(DISMISSED_UPDATE_KEY, v)
    } catch {
      /* storage unavailable — dismissal still applies for this session */
    }
  }

  // Bring back a dismissed update notice for the current latest version.
  const handleShowUpdate = () => {
    setDismissedUpdateVersion(null)
    try {
      window.localStorage.removeItem(DISMISSED_UPDATE_KEY)
    } catch {
      /* storage unavailable — nothing to clear */
    }
  }

  const handleDownloadUpdate = async () => {
    if (!inTauri) {
      showToast('Preview mode: updates download in the Tauri app')
      return
    }
    if (!updateInfo?.apk_url) return null
    setUpdateDownloading(true)
    setUpdateProgress(0)
    setUpdateStatus(null)
    let unlisten: (() => void) | null = null
    try {
      unlisten = await listen<AppUpdateProgress>('app-update-progress', (event) => {
        const { downloaded, total } = event.payload
        setUpdateProgress(total > 0 ? downloaded / total : -1)
      })
      const dl = await downloadAppUpdate(
        updateInfo.apk_url,
        updateInfo.apk_size,
        updateInfo.sha256_url,
      )
      setDownloadedUpdatePath(dl.path)
      setUpdateStatus(`Downloaded ${dl.filename} — ready to install.`)
      return dl.path
    } catch (e) {
      showToast(String(e))
      return null
    } finally {
      setUpdateDownloading(false)
      unlisten?.()
    }
  }

  const handleInstallUpdate = async (pathOverride?: string) => {
    if (!inTauri) {
      showToast('Preview mode: install runs in the Tauri app')
      return
    }
    const path = pathOverride ?? downloadedUpdatePath
    if (!path) return
    setUpdateInstalling(true)
    try {
      const res = await installAppUpdate(path)
      if (res.status === 'needs_permission') {
        setNeedsInstallPermission(true)
      }
      setUpdateStatus(res.message)
    } catch (e) {
      showToast(String(e))
    } finally {
      setUpdateInstalling(false)
    }
  }

  // Popup "Update": download then install in one tap, reusing the updater.
  const handlePopupUpdate = async () => {
    if (downloadedUpdatePath) {
      await handleInstallUpdate()
      return
    }
    const path = await handleDownloadUpdate()
    if (path) await handleInstallUpdate(path)
  }

  const handleToggleUpdateNotifications = (next: boolean) => {
    setUpdateNotifications(next)
    try {
      window.localStorage.setItem(UPDATE_NOTIFICATIONS_KEY, next ? 'on' : 'off')
    } catch {
      /* storage unavailable — applies for this session */
    }
  }

  const handleOpenInstallSettings = async () => {
    if (!inTauri) return
    try {
      await openInstallSettings()
    } catch (e) {
      showToast(String(e))
    }
  }

  // --- Tester-only preview channel (preview builds only) ----------------
  // Load the saved GitHub token when the tester screen opens, so the
  // screen can check for a preview without asking twice.
  useEffect(() => {
    if (settingsView !== 'tester' || !IS_PREVIEW_BUILD || !inTauri) return
    getPreviewToken()
      .then((t) => {
        setPreviewToken(t)
        setShowTokenInput(!t)
      })
      .catch(() => {})
  }, [settingsView, inTauri])

  const handleCheckPreview = async () => {
    if (!inTauri) {
      showToast('Preview mode: tester builds download in the Tauri app')
      return
    }
    if (!previewToken) {
      setPreviewError('Add your GitHub token first — preview downloads need one.')
      return
    }
    setPreviewChecking(true)
    setPreviewError(null)
    setPreviewStatus(null)
    try {
      const info = await checkPreviewBuild(previewToken)
      setPreviewInfo(info)
      setDownloadedPreviewPath(null)
      const installedRun = Number(
        window.localStorage.getItem(INSTALLED_PREVIEW_KEY) ?? 0,
      )
      if (info.artifact_id && installedRun >= info.run_number && installedRun > 0) {
        setPreviewStatus(
          `Preview #${info.run_number} is already installed on this phone — no need to download it again.`,
        )
      } else if (info.artifact_id) {
        setPreviewStatus(
          `Preview #${info.run_number} found${info.artifact_size_bytes ? ` · ${formatBytes(info.artifact_size_bytes)}` : ''} — ready to download.`,
        )
      } else if (info.needs_token) {
        setPreviewError('Add your GitHub token first — preview downloads need one.')
      }
    } catch (e) {
      setPreviewError(String(e))
    } finally {
      setPreviewChecking(false)
    }
  }

  const handleSavePreviewToken = async () => {
    if (!inTauri) return
    if (!previewTokenInput.trim()) {
      setPreviewError('Paste a token first.')
      return
    }
    setPreviewTokenSaving(true)
    setPreviewError(null)
    try {
      await savePreviewToken(previewTokenInput.trim())
      setPreviewToken(previewTokenInput.trim())
      setPreviewTokenInput('')
      setShowTokenInput(false)
      setPreviewStatus('Token saved — tap “Check for preview” to make sure GitHub accepts it.')
    } catch (e) {
      setPreviewError(String(e))
    } finally {
      setPreviewTokenSaving(false)
    }
  }

  const handleRemovePreviewToken = async () => {
    if (!inTauri) return
    try {
      await clearPreviewToken()
      setPreviewToken(null)
      setPreviewInfo(null)
      setDownloadedPreviewPath(null)
      setShowTokenInput(true)
      setPreviewStatus('Token removed.')
    } catch (e) {
      setPreviewError(String(e))
    }
  }

  const handleDownloadPreview = async () => {
    if (!inTauri) {
      showToast('Preview mode: tester builds download in the Tauri app')
      return
    }
    if (!previewToken) {
      setPreviewError('Add your GitHub token first — preview downloads need one.')
      return
    }
    if (!previewInfo?.artifact_id) {
      setPreviewError('Check for a preview first.')
      return
    }
    setPreviewDownloading(true)
    setPreviewProgress(0)
    setPreviewError(null)
    setPreviewStatus(null)
    let unlisten: (() => void) | null = null
    try {
      unlisten = await listen<AppUpdateProgress>('preview-download-progress', (event) => {
        const { downloaded, total } = event.payload
        setPreviewProgress(total > 0 ? downloaded / total : -1)
      })
      const dl = await downloadPreviewBuild(previewToken, previewInfo.artifact_id)
      setDownloadedPreviewPath(dl.path)
      setPreviewStatus(`Downloaded ${dl.filename} — ready to install.`)
    } catch (e) {
      setPreviewError(String(e))
    } finally {
      setPreviewDownloading(false)
      unlisten?.()
    }
  }

  const handleInstallPreview = async () => {
    if (!inTauri) {
      showToast('Preview mode: install runs in the Tauri app')
      return
    }
    if (!downloadedPreviewPath) return
    setPreviewInstalling(true)
    try {
      const res = await installAppUpdate(downloadedPreviewPath)
      if (res.status === 'needs_permission') {
        setNeedsInstallPermission(true)
      } else if (previewInfo?.run_number) {
        // Remember which preview was installed so Check doesn't keep
        // offering to re-download the build already on the phone.
        try {
          window.localStorage.setItem(
            INSTALLED_PREVIEW_KEY,
            String(previewInfo.run_number),
          )
        } catch {
          /* storage unavailable */
        }
      }
      setPreviewStatus(res.message)
    } catch (e) {
      setPreviewError(String(e))
    } finally {
      setPreviewInstalling(false)
    }
  }

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        if (hideHomeScreen || (page === 'browse' && !selectedCatalog)) {
          if (selectedCatalog) {
            setSelectedCatalog(null)
            setDetailParked(false)
          }
          setPage('browse')
          setBrowseSearchOpen(true)
          window.setTimeout(() => browseInputRef.current?.focus(), 60)
        } else {
          if (selectedCatalog) {
            setSelectedCatalog(null)
            setDetailParked(false)
          }
          setPage('home')
          setHomeFocused(true)
          window.setTimeout(() => homeInputRef.current?.focus(), 60)
        }
        return
      }
      if (e.key === 'Escape') {
        if (downloadSheetOpen) {
          batchCancelRef.current = true
          setDownloadSheetOpen(false)
        }
      else if (confirmAction) { confirmAction.onCancel?.(); setConfirmAction(null) }
        else if (magnetNoApp) setMagnetNoApp(false)
        else if (drawerOpen) setDrawerOpen(false)
        else if (episodesOpen) setEpisodesOpen(false)
        else if (selectedCatalog && !detailParked) closeDetail()
        else if (detailParked) {
          // Back from another tab returns to the parked movie, not
          // the top of its tab (item 11b) — reverse slide (item 8).
          setNavDir(-1)
          setDetailParked(false)
          setPage(detailOrigin ?? 'browse')
        }
        else if (page === 'settings' && settingsView !== 'main') backFromSettingsView()
        else if (page === 'history') setPage('settings')
        else if (
          page === 'home' &&
          (isAndroid || isMobileViewport) &&
          (homeFocused || keyboardOpen || Boolean(homeQuery.trim()))
        ) {
          // Same condition as mobileSearchActive (declared below).
          homeInputRef.current?.blur()
          setHomeFocused(false)
          setHomeQuery('')
        } else if (page === 'browse' && browseSearchOpen) {
          browseInputRef.current?.blur()
          setBrowseSearchOpen(false)
          setBrowseQuery('')
        }
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [drawerOpen, episodesOpen, selectedCatalog, detailParked, detailOrigin, page, settingsView, isMobileViewport, homeFocused, keyboardOpen, homeQuery, browseSearchOpen, browseFilter, magnetNoApp, confirmAction])

  const filteredBrowseItems = useMemo(() => {
    // A Browse query shows the unified all-sources search results (the
    // exact same list Home shows); the type filter still applies.
    const q = browseQuery.trim().toLowerCase()
    if (q && browseFilter !== 'favorites') {
      return browseSearchResults.filter((item) => {
        if (browseFilter === 'movie') return item.media_type === 'movie'
        if (browseFilter === 'series') return item.media_type === 'series'
        return true
      })
    }
    const byQuery = (items: CatalogItem[]) =>
      q ? items.filter((i) => i.title.toLowerCase().includes(q)) : items
    if (browseFilter === 'favorites') {
      return byQuery(
        favorites.map((f) => ({
          id: { provider: (f.provider as ProviderKind) || 'moviebox', value: f.subject_id },
          title: f.title,
          media_type: f.stype === 2 ? ('series' as const) : ('movie' as const),
          year: f.release_year || null,
          poster_url: f.cover_url,
          season_count: null,
        })),
      )
    }
    const feed = browseFilter === 'anime' ? animeItems : browseItems
    return byQuery(
      feed.filter((item) => {
        if (browseFilter === 'movie') return item.media_type === 'movie'
        if (browseFilter === 'series') return item.media_type === 'series'
        return true
      }),
    )
  }, [browseItems, animeItems, browseFilter, favorites, browseQuery, browseSearchResults])

  const openDetailRef = useRef(openDetail)
  openDetailRef.current = openDetail
  const prefetchDetailRef = useRef((item: CatalogItem) => {
    if (detailPrefetchTimerRef.current !== null) {
      window.clearTimeout(detailPrefetchTimerRef.current)
    }
    detailPrefetchTimerRef.current = window.setTimeout(() => {
      detailPrefetchTimerRef.current = null
      const key = `${item.id.provider}:${item.id.value}`
      if (!detailPrefetchRef.current.has(key)) {
        const req = getMediaDetails(item.id.provider, item.id.value)
        // A failed prefetch must never surface; openDetail re-fetches
        // fresh if the consumed promise rejects... it cannot, so drop
        // the entry on failure instead of caching the rejection.
        req.catch(() => detailPrefetchRef.current.delete(key))
        detailPrefetchRef.current.set(key, req)
      }
    }, 90)
  })
  const cancelPrefetchRef = useRef(() => {
    if (detailPrefetchTimerRef.current !== null) {
      window.clearTimeout(detailPrefetchTimerRef.current)
      detailPrefetchTimerRef.current = null
    }
  })
  const handleToggleFavItemRef = useRef(handleToggleFavoriteItem)
  handleToggleFavItemRef.current = handleToggleFavoriteItem
  const isFavItemRef = useRef(isFavoriteItem)
  isFavItemRef.current = isFavoriteItem

  // Memoize Browse grid cards so opening dropdowns ("All", "All sources") or
  // typing in search doesn't re-reconcile 100+ cards + card menus on click.
  const browseGridCards = useMemo(
    () =>
      filteredBrowseItems.map((item, idx) => (
        <motion.button
          key={`${item.id.provider}-${item.id.value}`}
          initial={idx < 12 ? { opacity: 0, y: 14, scale: 0.96 } : false}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          transition={{ ...SPRING_SOFT, delay: Math.min(idx, 10) * 0.03 }}
          whileHover={{ y: -5, scale: 1.02 }}
          whileTap={{ scale: 0.98 }}
          onClick={() => openDetailRef.current(item)}
          onPointerDown={() => prefetchDetailRef.current(item)}
          onPointerCancel={() => cancelPrefetchRef.current()}
          onPointerLeave={() => cancelPrefetchRef.current()}
          className="group row-card poster-specular-frame relative aspect-2/3 rounded-[22px] overflow-hidden text-left shadow-2xl"
        >
          <PosterArt
            title={item.title}
            subtitle={item.media_type}
            year={item.year}
            posterUrl={item.poster_url}
          />

          <div className="absolute top-2.5 inset-x-2.5 flex items-center justify-between pointer-events-none">
            <span className="font-mono text-[10px] uppercase px-2 py-0.5 rounded-full bg-black/70 text-zinc-200 border border-white/10">
              {item.media_type}
            </span>
            {item.year && (
              <span className="font-mono text-[10px] px-2 py-0.5 rounded-full bg-black/70 text-zinc-200 border border-white/8">
                {item.year}
              </span>
            )}
          </div>

          <div className="absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 opacity-0 group-hover:opacity-100 scale-75 group-hover:scale-100 transition-[transform,opacity] duration-300 w-11 h-11 rounded-full bg-white text-[#08090A] flex items-center justify-center shadow-2xl">
            <Play className="w-4 h-4 fill-current ml-0.5" />
          </div>

          <div
            className="absolute bottom-2.5 right-2.5 z-10"
            onClick={(e) => e.stopPropagation()}
            onPointerDown={(e) => e.stopPropagation()}
          >
            <CardGlassMenu label={`More options for ${item.title}`}>
                <GlassDropdownMenuItem
                  onSelect={() => void openDetailRef.current(item, undefined, undefined, 'play')}
                >
                  <Play className="w-4 h-4" />
                  Play now
                </GlassDropdownMenuItem>
                <GlassDropdownMenuItem
                  onSelect={() => void openDetailRef.current(item, undefined, undefined, 'download')}
                >
                  <Download className="w-4 h-4" />
                  Download
                </GlassDropdownMenuItem>
                <GlassDropdownMenuItem
                  onSelect={(e) => {
                    e.preventDefault()
                    void handleToggleFavItemRef.current(item)
                  }}
                >
                  <motion.span
                    key={String(isFavItemRef.current(item))}
                    initial={{ scale: 0.4 }}
                    animate={{ scale: 1 }}
                    transition={{ type: 'spring', stiffness: 500, damping: 18 }}
                    className="flex"
                  >
                    <Heart
                      className={`w-4 h-4 ${isFavItemRef.current(item) ? 'fill-current text-rose-400' : ''}`}
                    />
                  </motion.span>
                  {isFavItemRef.current(item)
                    ? 'Remove from favourites'
                    : 'Add to favourites'}
                </GlassDropdownMenuItem>
            </CardGlassMenu>
          </div>
        </motion.button>
      )),
    [filteredBrowseItems, favorites],
  )

  const isFavorited = Boolean(
    selectedCatalog &&
      favorites.some((f) => f.subject_id === selectedCatalog.id.value),
  )

  const navigateTo = (target: Page) => {
    setNavHidden(false)
    if (selectedCatalog) {
      if (detailParked) {
        // Parked on another tab: returning to the origin tab unparks
        // the detail (same movie, same position); any other tab stays
        // parked.
        if (target === detailOrigin) {
          setDetailParked(false)
          // Back to the parked movie: reverse slide (item 8).
          setNavDir(-1)
        } else setNavDir(1)
      } else if (target !== detailOrigin) {
        // Leaving the detail's home tab: park it, don't close it —
        // the torrent keeps loading in the background and the movie
        // is still there when the user comes back.
        setDetailParked(true)
        setNavDir(1)
      } else setNavDir(1)
      // target === origin while visible: the detail is already shown.
    } else setNavDir(1)
    setDrawerOpen(false)
    setPage(target)
  }

  // Active downloads drive the +1 badge on the Downloads nav icon
  // (item 8): it appears the moment a download starts and counts
  // every download still going.
  const activeDownloadCount = downloads.filter((d) => d.status !== 'Completed').length
  const downloadsNavIcon = (sizeClass: string) => (
    <span className="relative flex">
      <Download className={sizeClass} />
      {activeDownloadCount > 0 && (
        <span className="absolute -top-2 -right-2.5 min-w-4 h-4 px-1 rounded-full bg-[#FF3B30] text-white text-[10px] leading-none font-bold flex items-center justify-center">
          {activeDownloadCount}
        </span>
      )}
    </span>
  )

  const iconSize = isAndroid ? 'size-[22px]!' : 'size-5!'
  const navLinks: { id: Page; label: string; icon: React.ReactNode }[] = hideHomeScreen
    ? [
        { id: 'browse', label: 'Browse', icon: <Compass className={iconSize} /> },
        { id: 'history', label: 'History', icon: <Clock className={iconSize} /> },
        { id: 'downloads', label: 'Downloads', icon: downloadsNavIcon(iconSize) },
        { id: 'settings', label: 'Settings', icon: <Settings className={iconSize} /> },
      ]
    : isAndroid
      ? [
          { id: 'home', label: 'Home', icon: <Home className="size-[22px]!" /> },
          { id: 'browse', label: 'Browse', icon: <Compass className="size-[22px]!" /> },
          { id: 'downloads', label: 'Downloads', icon: downloadsNavIcon('size-[22px]!') },
          { id: 'settings', label: 'Settings', icon: <Settings className="size-[22px]!" /> },
        ]
      : [
          { id: 'home', label: 'Home', icon: <Home className="size-5!" /> },
          { id: 'browse', label: 'Browse', icon: <Compass className="size-5!" /> },
          { id: 'history', label: 'History', icon: <Clock className="size-5!" /> },
          { id: 'downloads', label: 'Downloads', icon: downloadsNavIcon('size-5!') },
          { id: 'settings', label: 'Settings', icon: <Settings className="size-5!" /> },
        ]

  const viewKey = selectedCatalog
    ? `detail-${selectedCatalog.id.provider}-${selectedCatalog.id.value}`
    : page
  const mobileSearchActive =
    !selectedCatalog &&
    page === 'home' &&
    (isAndroid || isMobileViewport) &&
    (homeFocused || keyboardOpen || Boolean(homeQuery.trim()))
  const mobileResultsMaxHeight =
    mobileSearchActive && typeof window !== 'undefined'
      ? Math.max(160, (visualViewportHeight ?? window.innerHeight) - 112)
      : undefined

  // Bug 5b: Android system Back should collapse the topmost open layer
  // (Home search / Browse search / detail / drawer) instead of dropping
  // out of the app. While a layer is open we park one dummy history
  // entry; a back press pops it (popstate) and we collapse the layer
  // instead of exiting. (Lives here because it reads mobileSearchActive,
  // declared above.)
  useEffect(() => {
    const trapped =
      downloadSheetOpen ||
      magnetNoApp ||
      !!confirmAction ||
      drawerOpen ||
      !!selectedCatalog ||
      mobileSearchActive ||
      browseSearchOpen ||
      (page === 'settings' && settingsView !== 'main') ||
      // History (Settings page): Back must return to Settings,
      // not close the app.
      page === 'history'
    if (trapped && !backTrapRef.current) {
      window.history.pushState({ movieboxTrap: true }, '')
      backTrapRef.current = true
    } else if (!trapped && backTrapRef.current) {
      backTrapRef.current = false
      programmaticBackRef.current = true
      window.history.back()
    }
  }, [downloadSheetOpen, magnetNoApp, confirmAction, drawerOpen, episodesOpen, selectedCatalog, detailParked, detailOrigin, mobileSearchActive, browseSearchOpen, page, settingsView, browseFilter])

  useEffect(() => {
    const onPopState = () => {
      if (programmaticBackRef.current) {
        programmaticBackRef.current = false
        backTrapRef.current = false
        return
      }
      if (!backTrapRef.current) return
      backTrapRef.current = false
      // Collapse the topmost layer; the effect above re-arms the trap if
      // another layer is still open after this one closes.
      if (confirmAction) { confirmAction.onCancel?.(); setConfirmAction(null) }
      else if (magnetNoApp) setMagnetNoApp(false)
      else if (drawerOpen) setDrawerOpen(false)
      else if (episodesOpen) setEpisodesOpen(false)
      else if (selectedCatalog && !detailParked) closeDetail()
      else if (detailParked) {
        // Back to the parked movie: reverse slide (item 8).
        setNavDir(-1)
        setDetailParked(false)
        setPage(detailOrigin ?? 'browse')
      }
      else if (page === 'settings' && settingsView !== 'main') backFromSettingsView()
      else if (page === 'history') setPage('settings')
      else if (mobileSearchActive) {
        homeInputRef.current?.blur()
        setHomeFocused(false)
        setHomeQuery('')
      } else if (browseSearchOpen) {
        browseInputRef.current?.blur()
        setBrowseSearchOpen(false)
        setBrowseQuery('')
      }
    }
    window.addEventListener('popstate', onPopState)
    return () => window.removeEventListener('popstate', onPopState)
  }, [downloadSheetOpen, magnetNoApp, confirmAction, drawerOpen, episodesOpen, selectedCatalog, detailParked, detailOrigin, mobileSearchActive, browseSearchOpen, page, settingsView, browseFilter])

  const activeSeasons = details?.seasons ?? []
  const currentSeasonObj = activeSeasons.find((s) => s.number === selectedSeason) ?? activeSeasons[0]
  // Season browsed inside the download sheet's episode picker:
  // ticking episodes from another season must not change the
  // playing episode or reload its streams.
  const downloadSeasonObj =
    activeSeasons.find((s) => s.number === (selectSeason ?? selectedSeason)) ??
    currentSeasonObj

  // Detail-page picker rows (provider / quality / audio / captions).
  // Provider options: the serving provider plus every alternative found
  // (switch-time + drawer-lazy), deduped, current one excluded.
  const providerOptions = [...alternatives, ...drawerAlternatives].filter(
    (c, i, arr) =>
      c.provider !== servedBy &&
      arr.findIndex(
        (x) => x.provider === c.provider && x.details.id.value === c.details.id.value,
      ) === i,
  )
  // Current audio language: the selected release's own language tag,
  // else the playing dub's language. Shown on the Sources pill and
  // picked per-source in the source picker (releases carry their
  // language) — there is no separate Audio row any more (item 8).
  const currentAudio =
    selectedRelease?.language ??
    details?.dubs.find((d) => d.subject_id === servedId)?.language ??
    null

  // Pick an exact source from another provider in the compare view:
  // switch in place (no reload, no vanishing options) — the provider
  // we came from stays in the list as an alternative, so the user can
  // compare back and forth and choose. Subtitles for the new provider
  // are unknown here, so captions reset to Off rather than guessing.
  const handlePickCandidateRelease = (cand: SwitchCandidate, rel: Release) => {
    if (!details) return
    const previous: SwitchCandidate = {
      provider: servedBy,
      details,
      releases,
      confidence: 1,
    }
    const rest = providerOptions.filter(
      (c) => !(c.provider === cand.provider && c.details.id.value === cand.details.id.value),
    )
    const nextAlternatives = [previous, ...rest]
    setAlternatives(nextAlternatives)
    setDrawerAlternatives(nextAlternatives)
    // Keep the saved list complete (new current included) so any
    // later switch reuses it as-is; providerOptions hides the
    // currently-serving provider.
    if (alternativesKeyRef.current) {
      const entry = alternativesCacheRef.current.get(alternativesKeyRef.current)
      alternativesCacheRef.current.set(alternativesKeyRef.current, {
        candidates: [cand, ...nextAlternatives],
        pin: entry?.pin ?? pinnedProvider,
      })
    }
    setSwitchedFrom(servedBy)
    setSwitchReason(null)
    setServedBy(cand.provider)
    setServedId(cand.details.id.value)
    setReleases(cand.releases)
    setSelectedRelease(rel)
    setSubtitles([])
    setSelectedSubtitle(null)
    setPreviewAcked(false)
    showToast(
      `Source: ${providerLabel(cand.provider)} · ${rel.quality ?? 'Auto'} · ${formatBytes(rel.size_bytes)}`,
    )
  }

  // Download sheet options: every known source (current provider +
  // all alternatives), best first. Only truly downloadable sources
  // are selectable; blocked ones carry their plain reason and are
  // shown folded/disabled. Captions are only known for the serving
  // provider (its subtitle list); other providers stay "unknown" —
  // never invented. Audio is the release's own language tag only.
  type DownloadOption = {
    key: string
    provider: string
    cand: SwitchCandidate | null
    rel: Release
    captions: string[] | null
    blockReason: string | null
  }
  const currentCaptions: string[] | null = streamsLoading
    ? null
    : subtitles.length > 0
      ? subtitles.map((sub) => sub.name)
      : switchedFrom
        ? null
        : []
  const downloadOptions: DownloadOption[] = [
    ...releases.map((rel, i) => ({
      key: `cur-${i}-${rel.filename}`,
      provider: servedBy as string,
      cand: null,
      rel,
      captions: currentCaptions,
      blockReason: downloadBlockReason(rel, isAndroid),
    })),
    ...providerOptions.flatMap((cand) =>
      cand.releases.map((rel, i) => ({
        key: `${cand.provider}-${cand.details.id.value}-${i}-${rel.filename}`,
        provider: cand.provider as string,
        cand,
        rel,
        captions: null,
        blockReason: downloadBlockReason(rel, isAndroid),
      })),
    ),
  ].sort((a, b) => sourceScore(b.rel) - sourceScore(a.rel))
  const downloadableOptions = downloadOptions.filter((o) => o.blockReason === null)
  const blockedOptions = downloadOptions.filter((o) => o.blockReason !== null)
  const downloadLanguages = [
    ...new Set(
      downloadableOptions
        .map((o) => o.rel.language)
        .filter((l): l is string => !!l),
    ),
  ]

  // Episodes ticked inside the download sheet (series only). The
  // default tick is the current episode alone, so a plain single
  // download behaves exactly as before; ticking more episodes (or
  // one different episode) switches the slide to the batch queue.
  const downloadTotalEps = activeSeasons.reduce((n, s) => n + s.episodes.length, 0)
  const showEpisodePicker = downloadTotalEps > 1
  const downloadEps = [...downloadEpisodeSelection]
    .map((k) => {
      const [season, episode] = k.split(':').map(Number)
      return { season, episode }
    })
    .sort((a, b) => a.season - b.season || a.episode - b.episode)
  const downloadEpCount = downloadEps.length
  const downloadSingleCurrent =
    downloadEpCount === 1 &&
    downloadEps[0].season === selectedSeason &&
    downloadEps[0].episode === selectedEpisode
  const downloadIsBatch =
    (details?.seasons.length ?? 0) > 0 && downloadEpCount > 0 && !downloadSingleCurrent
  // Header count freezes while a batch queues (selection itself is
  // only re-initialised on the next open).
  const sheetEpCount = batchProgress?.total ?? downloadEpCount

  const openDownloadSheet = () => {
    if (!details) {
      showToast('Select a stream source first')
      return
    }
    // Pre-tick episodes inside the sheet: leftovers a batch skipped
    // (retry), else just the current episode.
    if (details.seasons.length > 0) {
      setDownloadEpisodeSelection(
        downloadRetrySelection.size > 0
          ? new Set(downloadRetrySelection)
          : new Set([`${selectedSeason}:${selectedEpisode}`]),
      )
      setSelectSeason(selectedSeason)
    }
    // Best downloadable source preselected; blocked ones never are.
    // With several episodes ticked this pick is the preference
    // (provider / quality / language) applied to each of them.
    const best = downloadableOptions[0] ?? null
    setDownloadPick(best ? { key: best.key, cand: best.cand, rel: best.rel } : null)
    setDownloadLang(null)
    setDownloadShowAll(false)
    setDownloadShowBlocked(false)
    setDownloadSheetOpen(true)
  }

  // Batch download: check each selected episode one by one (never a
  // burst of provider calls — that is what earns a 429), pick the
  // downloadable source closest to the sheet choice, and queue it
  // through startDownload, the same command/queue single downloads
  // use. Episodes with no downloadable source are skipped and named
  // in the summary — the batch never fails silently as a whole.
  const runBatchDownload = async (
    eps: { season: number; episode: number }[],
    pick: { cand: SwitchCandidate | null; rel: Release } | null,
  ) => {
    if (!details || batchProgress) return
    if (!inTauri) {
      showToast('Launch via Tauri to download media')
      return
    }
    batchCancelRef.current = false
    const seqAtStart = detailSeqRef.current
    const title = details.title
    const poster = details.poster_url ?? null
    const siblings = details.dubs.map((x) => x.subject_id)
    const prefProvider = pick ? (pick.cand?.provider ?? servedBy) : null
    const prefQuality = pick?.rel.quality ?? null
    // An explicitly tapped language chip is a requirement; the
    // preselected source's language is only a preference.
    const requiredLanguage = downloadLang
    const prefLanguage = downloadLang ?? pick?.rel.language ?? null
    const currentPool: { provider: string; rel: Release }[] = [
      ...releases.map((rel) => ({ provider: servedBy as string, rel })),
      ...providerOptions.flatMap((cand) =>
        cand.releases.map((rel) => ({ provider: cand.provider as string, rel })),
      ),
    ]
    const epLabel = (se: number, ep: number) =>
      `S${String(se).padStart(2, '0')}E${String(ep).padStart(2, '0')}`
    let started = 0
    let already = 0
    let checked = 0
    let totalBytes = 0
    let sizesKnown = 0
    const skippedNoSource: string[] = []
    const failedToStart: string[] = []
    const doneKeys = new Set<string>()
    setBatchProgress({ done: 0, total: eps.length, started: 0, skipped: 0 })
    for (const { season, episode } of eps) {
      if (batchCancelRef.current) break
      let pool: { provider: string; rel: Release }[] = []
      try {
        if (season === selectedSeason && episode === selectedEpisode) {
          pool = currentPool
        } else {
          // Same fetch an episode tap makes, auto-switch included,
          // so an episode that is preview-only on one provider can
          // still come from another.
          const res = await getEpisodeStreams(
            details.id.provider,
            details.id.value,
            season,
            episode,
            siblings,
            {
              title: details.title,
              year: details.year,
              mediaType: details.media_type,
              autoSwitch,
            },
          )
          pool = [
            ...res.releases.map((rel) => ({ provider: res.served_by as string, rel })),
            ...(res.alternatives ?? []).flatMap((cand) =>
              cand.releases.map((rel) => ({ provider: cand.provider as string, rel })),
            ),
          ]
        }
      } catch {
        pool = []
      }
      const seen = new Set<string>()
      const candidates = pool
        .filter((o) => downloadBlockReason(o.rel, isAndroid) === null)
        .filter((o) => !requiredLanguage || o.rel.language === requiredLanguage)
        .filter((o) => {
          const key = `${o.rel.mirrors[0]?.resolver_url ?? ''}|${o.rel.filename}`
          if (seen.has(key)) return false
          seen.add(key)
          return true
        })
        .sort((a, b) => {
          const match = (o: { provider: string; rel: Release }) =>
            (prefProvider && o.provider === prefProvider ? 4 : 0) +
            (prefLanguage && o.rel.language === prefLanguage ? 2 : 0) +
            (prefQuality && o.rel.quality === prefQuality ? 1 : 0)
          return match(b) - match(a) || sourceScore(b.rel) - sourceScore(a.rel)
        })
      if (candidates.length === 0) {
        skippedNoSource.push(epLabel(season, episode))
      } else {
        // Try the best source, then the next ones — one dead mirror
        // must not lose the episode (same idea as single download's
        // recovery, without its dialogs).
        let queued = false
        for (const cand of candidates.slice(0, 3)) {
          if (batchCancelRef.current) break
          try {
            const item = await startDownload({
              provider: cand.provider,
              title,
              is_series: true,
              season,
              episode,
              release: cand.rel,
              cover_url: poster,
            })
            if (item.status === 'Completed') already += 1
            else {
              started += 1
              if (cand.rel.size_bytes) {
                totalBytes += cand.rel.size_bytes
                sizesKnown += 1
              }
            }
            doneKeys.add(`${season}:${episode}`)
            queued = true
            break
          } catch {
            // fall through to the next candidate
          }
        }
        if (!queued && !batchCancelRef.current) {
          failedToStart.push(epLabel(season, episode))
        }
      }
      checked += 1
      setBatchProgress({
        done: checked,
        total: eps.length,
        started,
        skipped: skippedNoSource.length + failedToStart.length,
      })
      // Badge count grows as episodes queue, even with the sheet up.
      void getDownloads().then(setDownloads).catch(() => {})
    }
    const remaining = eps.length - checked
    setBatchProgress(null)
    setDownloadSheetOpen(false)
    // Skipped and unreached episodes stay ticked for a retry: they
    // are pre-ticked next time the download sheet opens on this
    // title. Started / already-downloaded ones drop out.
    if (detailSeqRef.current === seqAtStart) {
      setDownloadRetrySelection(
        new Set(
          eps
            .map((e) => `${e.season}:${e.episode}`)
            .filter((k) => !doneKeys.has(k)),
        ),
      )
    }
    void getDownloads().then(setDownloads).catch(() => {})
    const parts: string[] = []
    if (started > 0) {
      parts.push(
        `Downloading ${started} episode${started === 1 ? '' : 's'}` +
          // Total size only when every started episode reported a
          // real size — never an invented number.
          (sizesKnown === started && totalBytes > 0
            ? ` · ${formatBytes(totalBytes)} total`
            : ''),
      )
    }
    if (already > 0) parts.push(`${already} already downloaded`)
    if (skippedNoSource.length > 0) {
      parts.push(
        skippedNoSource.length <= 4
          ? `Skipped ${skippedNoSource.join(', ')} — no downloadable source`
          : `${skippedNoSource.length} skipped — no downloadable source`,
      )
    }
    if (failedToStart.length > 0) {
      parts.push(
        failedToStart.length <= 4
          ? `Couldn't start ${failedToStart.join(', ')}`
          : `${failedToStart.length} episodes couldn't start`,
      )
    }
    if (remaining > 0) parts.push(`Stopped before ${remaining} episode${remaining === 1 ? '' : 's'}`)
    const summary =
      parts.length > 0 ? parts.join(' · ') : 'No episodes were downloaded'
    if (started > 0) {
      flyDownloadIcon(summary)
      if (sizesKnown === started && totalBytes > 0) {
        notifyLargeOnMobileData(totalBytes)
      }
    } else {
      showToast(summary)
    }
  }

  const confirmDownloadPick = () => {
    if (downloadIsBatch) {
      // Batch: the sheet stays open with visible progress while
      // episodes are checked and queued one by one. A null pick is
      // allowed here — the current episode may have no downloadable
      // source while others do; each is checked on its own.
      if (downloadPick && downloadBlockReason(downloadPick.rel, isAndroid) !== null) return
      void runBatchDownload(downloadEps, downloadPick)
      return
    }
    // Every episode unticked: nothing to download (the slide is
    // hidden in that state; this is belt-and-braces).
    if (showEpisodePicker && downloadEpCount === 0) return
    if (!downloadPick) return
    // A started single download consumes any leftover retry ticks.
    setDownloadRetrySelection(new Set())
    const { cand, rel } = downloadPick
    if (downloadBlockReason(rel, isAndroid) !== null) return
    // Post-1.1.0 fix: the slide's tick needs ~0.47s to draw, but
    // the sheet used to close in ~0.18s and unmounted the slide
    // first. The download itself starts at once below — only the
    // sheet close waits 600ms, so the tick is visible before the
    // sheet leaves. (Kept here, not in the slide handler, so a
    // Cancel tap during the wait still just closes the sheet.)
    window.setTimeout(() => setDownloadSheetOpen(false), 600)
    // Quiet start: no toast and no jump to the Downloads page yet —
    // the icon flies from the slide to the nav first and the toast
    // pops when it lands (same as hold-to-download did).
    if (cand) {
      // Make the chosen source the current one, then download it
      // with its own provider + fallback pool.
      handlePickCandidateRelease(cand, rel)
      void handleDownload(rel, undefined, { provider: cand.provider, pool: cand.releases, quiet: true })
    } else {
      setSelectedRelease(rel)
      void handleDownload(rel, undefined, { provider: servedBy, pool: releases, quiet: true })
    }
  }

  // The update notice is dismissed per version: only the version the user
  // tapped "Not now" on stays hidden. A newer latest_version reappears.
  const updateDismissed =
    !!updateInfo?.latest_version && dismissedUpdateVersion === updateInfo.latest_version
  // Popup: only a strictly newer, installable release, never dismissed,
  // never on preview builds (stable can't install over a preview), and
  // only when notifications are on. One background check on open feeds it.
  const showUpdatePopup =
    updateNotifications &&
    !IS_PREVIEW_BUILD &&
    !!updateInfo?.update_available &&
    !!updateInfo.latest_version &&
    isNewerVersion(updateInfo.latest_version, updateInfo.current_version) &&
    !updateDismissed

  // Shared props for the update card in Settings. The top popup is
  // separate (UpdateNotificationPopup) and dismissible per version.
  // currentVersion is also the version shown on the About sub-screen.
  const currentVersion = updateInfo?.current_version ?? '0.2.4'
  const updateCardProps = {
    currentVersion,
    info: updateInfo,
    autoUpdate,
    onToggleAutoUpdate: handleToggleAutoUpdate,
    lastChecked: updateLastChecked,
    checking: updateChecking,
    onCheckNow: handleCheckUpdate,
    downloading: updateDownloading,
    downloadProgress: updateProgress,
    downloadedPath: downloadedUpdatePath,
    installing: updateInstalling,
    onDownload: handleDownloadUpdate,
    onInstall: handleInstallUpdate,
    onOpenInstallSettings: handleOpenInstallSettings,
    needsInstallPermission,
    status: updateStatus,
    dismissed: updateDismissed,
    onDismissUpdate: handleDismissUpdate,
    onShowUpdate: handleShowUpdate,
    isPreviewBuild: IS_PREVIEW_BUILD,
  }

  return (
    <MotionConfig reducedMotion="user">
    <div
      style={visualViewportHeight ? { height: `${visualViewportHeight}px` } : undefined}
      className="h-dvh w-full flex flex-col linear-canvas text-[#F7F8F8] overflow-hidden select-none relative"
    >
      {/* Drifting Subtle Ambient Light Orbs — gradients only, NO filter
          blur: the radial gradients already fade to transparent, so the
          60-70px blur added nothing visible but forced WebKitGTK (the
          Linux desktop webview) to re-rasterize three huge layers on
          every scroll/paint — the main desktop freeze. Static soft
          gradients paint once and cost nothing while scrolling. */}
      <div className="pointer-events-none fixed inset-0 overflow-hidden z-0">
        <div
          className="ambient-orb-a absolute -top-40 left-1/2 -translate-x-1/2 w-[780px] h-[420px] rounded-full opacity-55"
          style={{
            background:
              'radial-gradient(circle, rgba(118, 128, 224, 0.22) 0%, rgba(72, 85, 160, 0.06) 48%, transparent 72%)',
          }}
        />
        <div
          className="ambient-orb-b absolute top-[44%] left-[18%] w-[460px] h-[460px] rounded-full opacity-40"
          style={{
            background: 'radial-gradient(circle, rgba(95, 130, 210, 0.14) 0%, transparent 68%)',
          }}
        />
        <div
          className="ambient-orb-a absolute top-[35%] right-[14%] w-[420px] h-[420px] rounded-full opacity-35"
          style={{
            background: 'radial-gradient(circle, rgba(160, 125, 220, 0.12) 0%, transparent 68%)',
          }}
        />
      </div>

      {/* Full-screen Media Detail backdrop: fills the entire viewport with the
          active movie/show's color atmosphere and soft artwork accent while
          keeping text contrast high and zero hard-cut edges. */}
      {selectedCatalog && !detailParked && (details?.poster_url ?? selectedCatalog.poster_url) && (
        <div
          aria-hidden
          className="pointer-events-none fixed inset-0 overflow-hidden z-0"
        >
          <img
            src={details?.poster_url ?? selectedCatalog.poster_url ?? undefined}
            alt=""
            className="w-full h-full object-cover object-center scale-115 blur-xl transform-gpu opacity-45 saturate-150"
          />
          <img
            src={details?.poster_url ?? selectedCatalog.poster_url ?? undefined}
            alt=""
            className="absolute inset-x-0 top-0 w-full h-[80%] md:left-auto md:right-0 md:w-[62%] md:h-[82%] object-cover object-top opacity-35 md:opacity-30"
            style={{
              maskImage:
                'radial-gradient(ellipse 85% 75% at 55% 28%, black 15%, rgba(0,0,0,0.5) 50%, transparent 86%)',
              WebkitMaskImage:
                'radial-gradient(ellipse 85% 75% at 55% 28%, black 15%, rgba(0,0,0,0.5) 50%, transparent 86%)',
            }}
          />
          <div className="absolute inset-0 bg-gradient-to-r from-[#08090A]/75 via-[#08090A]/45 to-[#08090A]/40 md:from-[#08090A]/85 md:via-[#08090A]/55 md:to-[#08090A]/45" />
          <div className="absolute inset-0 bg-gradient-to-b from-[#08090A]/25 via-transparent to-[#08090A]/92" />
        </div>
      )}

      {/* Floating Liquid Glass Navigation Pill (Iconly "Video App": active tab is
          a filled pill, other tabs icon-only) + red resume-play button that
          replaces the old round + button and resumes the last video watched. */}
      <header
        className={`${
          isAndroid
            ? 'fixed bottom-3 inset-x-3 sm:static sm:pt-5 sm:px-6 pb-[env(safe-area-inset-bottom)] sm:pb-0'
            : 'static pt-4 px-4 sm:pt-5 sm:px-6'
        } items-center justify-center shrink-0 z-30 pointer-events-none ${
          keyboardOpen ? 'hidden sm:flex' : 'flex'
        }`}
      >
        <div
          className={`pointer-events-auto flex items-center gap-2 transition-transform duration-200 ${
            navHidden ? 'translate-y-[140%] sm:translate-y-0 pointer-events-none sm:pointer-events-auto' : ''
          }`}
        >
          <GlassTabs
            aria-label="Main navigation"
            size="lg"
            value={page}
            onValueChange={navigateTo}
            options={navLinks.map((item) => ({
              value: item.id,
              label: page === item.id && !selectedCatalog ? item.label : '',
              icon: item.icon,
              'aria-label': item.label,
            }))}
            className="bg-[#0B0D12]/65! border border-white/16 shadow-[0_14px_40px_rgba(0,0,0,0.55)] max-w-full"
          />
          {/* beUI magnetic button: pulls toward the cursor on desktop
              (off on touch / reduced motion), spring press on tap. */}
          <MagneticButton
            onClick={handleResumeLast}
            disabled={!lastWatched}
            title={lastWatched ? `Resume ${lastWatched.title}` : 'Nothing watched yet'}
            aria-label="Resume last watched"
            magneticClassName="shrink-0"
            className="w-12 h-12 sm:w-14 sm:h-14 bg-[#FF3B30] hover:bg-[#ff5147] disabled:opacity-40 text-white shadow-[0_10px_28px_rgba(255,59,48,0.45)] px-0"
          >
            <Play className="w-6 h-6 fill-current -ml-0.5" />
          </MagneticButton>
        </div>
      </header>

      {/* Main Content Area */}
      <main
        onScroll={(e) => {
          const y = e.currentTarget.scrollTop
          if (page === 'browse' && !selectedCatalog) {
            browseScrollRef.current[browseFilter] = y
          }
          const last = lastMainScrollYRef.current
          if (y < 80) {
            if (navHidden) setNavHidden(false)
          } else if (y > last + 24 && y > 160) {
            if (!navHidden) setNavHidden(true)
          } else if (y < last - 24) {
            if (navHidden) setNavHidden(false)
          }
          lastMainScrollYRef.current = y
        }}
        className={`flex-1 overflow-y-auto overflow-x-clip px-4 sm:px-6 pt-[max(1rem,env(safe-area-inset-top))] sm:pt-0 relative z-10 ${
          mobileSearchActive ? 'pb-3 sm:pb-10' : 'pb-[calc(8.5rem+env(safe-area-inset-bottom))] sm:pb-10'
        }`}
      >
        <AnimatePresence mode="wait" custom={navDir} initial={false}>
          {selectedCatalog && !detailParked ? (
            /* Detail View */
            <motion.div key={viewKey} variants={PAGE_VARIANTS} custom={navDir} initial="enter" animate="center" exit="exit" transition={PAGE_VARIANT_TRANSITION} className="relative max-w-4xl w-full min-w-0 mx-auto pt-8 pb-10 sm:pb-0">
              <div className="sticky top-0 z-30 -mx-4 sm:-mx-6 px-4 sm:px-6 pt-2 pb-3 mb-6 flex items-start justify-between gap-3">
                <ProminentBackButton onBack={closeDetail} />
                <div className="flex flex-col items-center gap-2 shrink-0">
                  <GlassButton
                    material="tinted"
                    size="lg"
                    onClick={() => void handleToggleFavorite()}
                    aria-label={isFavorited ? 'Remove from favourites' : 'Add to favourites'}
                    className={`w-12 !px-0 bg-neutral-900 ${
                      isFavorited ? 'text-rose-300' : 'text-white'
                    }`}
                  >
                    <motion.span
                      key={String(isFavorited)}
                      initial={{ scale: 0.4 }}
                      animate={{ scale: 1 }}
                      transition={{ type: 'spring', stiffness: 500, damping: 18 }}
                      className="flex shrink-0"
                    >
                      <Heart
                        className={`${isFavorited ? 'fill-current text-rose-400' : ''}`}
                      />
                    </motion.span>
                  </GlassButton>

                  <GlassButton
                    material="tinted"
                    size="lg"
                    onClick={() => openDownloadSheet()}
                    aria-label="Download options"
                    className="w-12 !px-0 bg-neutral-900 text-white"
                  >
                    <Download className="shrink-0" />
                  </GlassButton>
                </div>
              </div>

              {/* Detail page is open — no big plate holding everything
                  (item 8). Poster + info sit directly on the page; the
                  small surfaces that remain (picker rows, Play, menu)
                  carry the glass style. */}
              <div className="relative z-10 min-w-0">
                {/* items-stretch (not items-center) on mobile: with a
                    column flex, items-center sizes the text column to
                    its max-content — the unwrapped single-line width of
                    the episode chip row — so many-episode series made
                    the whole page wider than the screen, clipped on
                    both sides. Stretch + w-full keeps it viewport-wide
                    and the chips wrap inside it. */}
                <div className="flex flex-col md:flex-row gap-6 sm:gap-8 items-stretch md:items-start min-w-0">
                  <motion.div
                    initial={{ opacity: 0, scale: 0.94 }}
                    animate={{ opacity: 1, scale: 1 }}
                    transition={SPRING_SOFT}
                    className="w-36 sm:w-44 aspect-2/3 rounded-[20px] poster-specular-frame shrink-0 self-center md:self-auto overflow-hidden shadow-2xl"
                  >
                    <PosterArt
                      title={details?.title ?? selectedCatalog.title}
                      year={details?.year ?? selectedCatalog.year}
                      posterUrl={details?.poster_url ?? selectedCatalog.poster_url}
                      showOverlayText={false}
                    />
                  </motion.div>

                  <div className="flex-1 min-w-0 w-full max-w-full">
                    {/* Refined item 8 order: poster → title → chips →
                        folded description → Play → Sources pill →
                        Download / Favourite row. */}
                    <h1 className="text-3xl font-semibold tracking-tight text-white wrap-break-word">
                      {details?.title ?? selectedCatalog.title}
                    </h1>
                    {details?.tagline && (
                      <p className="text-xs text-zinc-300/90 mt-1">{details.tagline}</p>
                    )}

                    <div className="flex items-center gap-2.5 mt-2.5 mb-2.5">
                      {details?.imdb_rating && (
                        <span className="font-mono text-[11px] px-2.5 py-0.5 rounded-full bg-black/35 text-zinc-100 border border-white/12">
                          ★ {details.imdb_rating}
                        </span>
                      )}
                      <span className="font-mono text-[11px] text-zinc-300/90">
                        {details?.year ?? selectedCatalog.year ?? ''}
                        {details?.duration ? ` · ${details.duration}` : ''}
                      </span>
                      <span className="font-mono text-[10px] uppercase px-2 py-0.5 rounded-full bg-black/35 border border-white/10 text-zinc-300">
                        {selectedCatalog.id.provider}
                      </span>
                    </div>

                    {details?.genres && details.genres.length > 0 && (
                      <div className="flex flex-wrap gap-1.5 mt-3.5">
                        {details.genres.slice(0, 5).map((g) => (
                          <span
                            key={g}
                            className="text-[11px] px-2.5 py-0.5 rounded-full bg-black/35 border border-white/12 text-zinc-200"
                          >
                            {g}
                          </span>
                        ))}
                      </div>
                    )}

                    {detailsLoading ? (
                      <div className="text-xs text-[#8A8F98] mt-5">
                        <PillLoader inline label="Loading…" />
                      </div>
                    ) : (
                      <div className="mt-4 max-w-2xl">
                        <p
                          className={`text-sm text-zinc-300 leading-relaxed wrap-break-word ${
                            descExpanded ? '' : 'line-clamp-2'
                          }`}
                        >
                          {details?.description ?? 'No synopsis available for this title.'}
                        </p>
                        {details?.description && details.description.length > 120 && (
                          <button
                            onClick={() => setDescExpanded((v) => !v)}
                            aria-expanded={descExpanded}
                            className="mt-1.5 inline-flex items-center gap-1 text-xs font-medium text-white/70 hover:text-white transition-colors"
                          >
                            {descExpanded ? 'Show less' : 'Read more'}
                            <ChevronDown
                              className={`w-3.5 h-3.5 transition-transform ${descExpanded ? 'rotate-180' : ''}`}
                            />
                          </button>
                        )}
                      </div>
                    )}

                    {/* Episodes trigger: a compact pill showing the
                        current episode — the list itself lives in a
                        popup (same sheet style as the source picker),
                        so a long series no longer eats the page. */}
                    {activeSeasons.length > 0 && (
                      <div className="mt-5 flex flex-wrap items-center gap-2 min-w-0 max-w-full">
                        <button
                          onClick={() => setEpisodesOpen(true)}
                          className="w-fit max-w-full min-w-0 bg-neutral-900 text-white rounded-[14px] border border-white/12 px-4 py-2.5 flex items-center justify-between gap-3 hover:bg-white/8 transition-colors"
                        >
                          <span className="flex items-center gap-2 min-w-0">
                            <span className="text-xs font-medium shrink-0">Episodes</span>
                            <span className="text-xs text-[#8A8F98] truncate">
                              · S{String(selectedSeason).padStart(2, '0')} · E
                              {String(selectedEpisode).padStart(2, '0')}
                              {currentSeasonObj
                                ? ` · ${currentSeasonObj.episodes.length} episodes`
                                : ''}
                            </span>
                          </span>
                          <ChevronDown className="w-4 h-4 shrink-0 text-[#8A8F98]" />
                        </button>
                      </div>
                    )}

                    {/* Best suggestion, ABOVE Play: which provider and
                        quality to watch, seen first — it used to sit
                        beneath everything and was never noticed. Same
                        row, same behaviour, only the position moved. */}
                    {(() => {
                      const best = bestOverallRelease([
                        releases,
                        ...providerOptions.map((c) => c.releases),
                      ])
                      if (!best || best === selectedRelease) return null
                      const owner = providerOptions.find((c) =>
                        c.releases.includes(best),
                      )
                      return (
                        <button
                          onClick={() => {
                            if (owner) handlePickCandidateRelease(owner, best)
                            else setSelectedRelease(best)
                          }}
                          className="mt-4 w-fit max-w-full text-left rounded-[14px] border border-white/25 bg-white/[0.07] px-4 py-2.5 flex items-center gap-3 hover:bg-white/12 transition-colors"
                        >
                          <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-white/15 text-white shrink-0">
                            Best
                          </span>
                          <span className="flex-1 min-w-0 text-xs text-white/90 truncate">
                            {providerLabel(owner?.provider ?? servedBy)} ·{' '}
                            {best.quality ?? 'Auto'} · {formatBytes(best.size_bytes)}
                            {best.language ? ` · ${best.language}` : ''}
                            {isTorrentRelease(best) ? ' · Torrent' : ''}
                          </span>
                          <span className="text-[11px] text-white shrink-0">Use</span>
                        </button>
                      )
                    })()}

                    {/* Play row: Play directly below the description
                        (refined item 8) — just "Play", nothing about
                        the player. Next Ep stays beside it for series. */}
                    <div className="flex flex-wrap items-center gap-2.5 mt-7 min-w-0 max-w-full">
                      <GlassButton
                        material="tinted"
                        autoFocus={!isAndroid}
                        onClick={() => handlePlay()}
                        disabled={launchingPlayer || detailsLoading || !details}
                        className="bg-white text-[#08090A] hover:bg-zinc-200 shadow-lg"
                      >
                        {launchingPlayer || streamsLoading || detailsLoading ? (
                          <PillLoader />
                        ) : (
                          <Play className="w-3.5 h-3.5 fill-current" />
                        )}
                        {launchingPlayer
                          ? 'Launching…'
                          : detailsLoading
                            ? 'Loading…'
                            : !details
                              ? 'Details unavailable'
                              : streamsLoading
                                ? 'Loading…'
                                : 'Play'}
                      </GlassButton>

                      {activeSeasons.length > 0 && (
                        <GlassButton
                          onClick={handlePlayNextEpisode}
                          disabled={launchingPlayer}
                        >
                          <span>Next Ep →</span>
                        </GlassButton>
                      )}

                      {/* Provenance chip: persistent, not a toast — shows
                          where the streams actually came from after a
                          switch. Tap opens the drawer (alternatives). */}
                      {switchedFrom && (
                        <motion.button
                          whileHover={{ scale: 1.02 }}
                          whileTap={{ scale: 0.97 }}
                          transition={SPRING_SNAPPY}
                          onClick={() => setDrawerOpen(true)}
                          title={`Switched from ${providerLabel(switchedFrom)} — tap for other sources`}
                          className="h-9 px-3 rounded-full bg-white/8 border border-white/12 text-xs text-zinc-100 inline-flex items-center gap-1.5"
                        >
                          <span>
                            Full {details?.media_type === 'series' ? 'episode' : 'movie'} ·{' '}
                            {providerLabel(servedBy)}
                          </span>
                        </motion.button>
                      )}
                    </div>

                    {/* Sources pill: three-dot, labelled Sources,
                        showing the current source + language, with a
                        chevron so it reads as "change the source
                        here". Opens the source picker drawer —
                        providers with their languages, qualities to
                        pick inside. (The old ••• page menu is gone:
                        Download, Favourite and Sources all have their
                        own visible controls now, so it had no work
                        left.) */}
                    <GlassButton
                      material="tinted"
                      onClick={() => setDrawerOpen(true)}
                      className="w-fit max-w-full min-w-0 bg-neutral-900 text-white mt-3"
                    >
                      <MoreHorizontal className="w-4 h-4 shrink-0" />
                      <span className="truncate">
                        Sources
                        {/* The provider is shown only once details
                            loaded — before that it is just the card's
                            provider, unverified, and the pill must not
                            claim a source that was never confirmed. */}
                        {details && (
                          <span className="font-normal text-[#8A8F98]">
                            {' '}
                            · {providerLabel(servedBy)}
                            {currentAudio ? ` · ${currentAudio}` : ''}
                          </span>
                        )}
                      </span>
                      {/* Chevron: it must read at a glance as "change
                          the source here" (final item 8 guardrail) —
                          the pill expands into the source picker. */}
                      <ChevronDown className="w-4 h-4 shrink-0 text-[#8A8F98]" />
                    </GlassButton>

                    {/* Download / Favourite now float at the
                        top-right (heart on top, download below) —
                        this row under the Sources pill is gone. */}

                    {/* Landed switch, in plain words (§4 visibility): the
                        transient "Checking Dramachi…" line is gone by now,
                        so this banner is the persistent proof a switch
                        happened. The provenance chip stays next to it. */}
                    {switchedFrom && !streamsLoading && (
                      <div className="mt-4 rounded-[14px] border border-white/30 bg-white/8 px-4 py-3 flex flex-wrap items-center gap-3">
                        <Check className="w-4 h-4 text-white shrink-0" />
                        <p className="flex-1 min-w-[200px] text-xs text-white/90">
                          Switched to {providerLabel(servedBy)} — full{' '}
                          {details?.media_type === 'series' ? 'episode' : 'movie'} found
                          {switchReason === 'preview_only'
                            ? ` (was only a 15-min preview on ${providerLabel(switchedFrom)})`
                            : switchReason === 'preferred_unreachable'
                              ? ` (${providerLabel(switchedFrom)} couldn't be reached)`
                              : ` (no streams on ${providerLabel(switchedFrom)} for this title)`}
                        </p>
                        <button
                          onClick={() => setDrawerOpen(true)}
                          className="h-8 px-4 rounded-full bg-white text-[#08090A] hover:bg-zinc-200 text-xs font-medium transition-colors"
                        >
                          See other sources
                        </button>
                      </div>
                    )}

                    {selectedRelease && isTorrentRelease(selectedRelease) && !streamsLoading && (
                      <div className="mt-4 rounded-[14px] border border-white/12 bg-white/4 px-4 py-3 flex flex-wrap items-center gap-3">
                        <p className="flex-1 min-w-[200px] text-xs text-zinc-300">
                          Torrent stream — it plays inside Playora. Small files
                          (up to 5 GB) can stream over mobile data; big files
                          need Wi-Fi, and on mobile data they open in a torrent
                          app instead.
                        </p>
                      </div>
                    )}

                    {/* In-app torrent stream status: download progress while
                        it feeds the player, with a Stop button — the stream
                        keeps running (and downloading) until it is stopped,
                        playback ends, or this title is closed. */}
                    {torrentActive && (
                      <div className="mt-4 rounded-[14px] border border-white/12 bg-white/4 px-4 py-3 flex flex-wrap items-center gap-3">
                        <PillLoader />
                        <TorrentActiveSummary formatBytes={formatBytes} />
                        <GlassButton
                          size="sm"
                          material="tinted"
                          onClick={() => void stopTorrentIfActive()}
                          className="bg-white text-[#08090A] hover:bg-zinc-200"
                        >
                          Stop torrent
                        </GlassButton>
                      </div>
                    )}


                    {/* In-window desktop video (Linux/X11): the black
                        box the X11 child window sits over — mpv draws
                        inside it, so the video plays inside the app
                        instead of a separate window. Square corners on
                        purpose: the native window is rectangular. The
                        controls panel below stays plain HTML, always
                        clickable above the video. Hidden until the
                        embed is ready; gone entirely on fallback. */}
                    {!isAndroid && showVideoViewport && (
                      <div
                        ref={videoViewportRef}
                        className="mt-4 aspect-video w-full bg-black"
                        style={{ visibility: embedActive ? 'visible' : 'hidden' }}
                        aria-hidden="true"
                      />
                    )}

                    {/* Desktop player loading: from Play until mpv
                        reports real playback. Before this, tapping Play
                        on desktop showed nothing at all while mpv
                        spawned, connected and buffered — the panel only
                        appears once a snapshot is running. Same card
                        styling as the panel, small pill loader only. */}
                    {!isAndroid && playerPolling && desktopStarting && (
                      <div className="mt-4 rounded-[14px] border border-white/12 bg-white/4 px-4 py-3">
                        <PillLoader label="Starting video…" />
                      </div>
                    )}

                    {/* Desktop player never came up (30 s): plain words
                        + Retry, never a stuck spinner. Retry re-runs the
                        same launch; Dismiss just clears this row. */}
                    {!isAndroid && playerPolling && desktopStartFailed && !desktopStarting && (
                      <div className="mt-4 rounded-[14px] border border-white/12 bg-white/4 px-4 py-3 flex flex-wrap items-center gap-3">
                        <p className="flex-1 min-w-[200px] text-xs text-zinc-300">
                          The player didn’t start — check your connection, then try again.
                        </p>
                        <GlassButton
                          size="sm"
                          material="tinted"
                          onClick={() => void handlePlay()}
                          className="bg-white text-[#08090A] hover:bg-zinc-200"
                        >
                          Retry
                        </GlassButton>
                        <button
                          onClick={() => setDesktopStartFailed(false)}
                          className="h-8 px-4 rounded-full bg-white/[0.07] hover:bg-white/13 text-xs text-white transition-colors"
                        >
                          Dismiss
                        </button>
                      </div>
                    )}

                    {/* Desktop embedded player controls: real mpv track
                        list via IPC (bundled mpv in AppImage/exe, system
                        mpv fallback). Audio/captions switch live. */}
                    {!isAndroid && playerPolling && desktopTracks?.running && (
                      <div className="mt-4 rounded-[14px] border border-white/12 bg-white/4 px-4 py-3 space-y-3">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-xs font-medium text-white">
                            Now playing{desktopTracks.bundled ? ' · built-in player' : ''}
                          </span>
                          <span className="text-xs text-[#8A8F98]">
                            {formatClock(desktopTracks.position_seconds)}
                            {desktopTracks.duration_seconds > 0
                              ? ` / ${formatClock(desktopTracks.duration_seconds)}`
                              : ''}
                          </span>
                          {/* Mid-play stall / seek refill: mpv reports
                              buffering via IPC — show the same small
                              pill instead of a frozen clock. */}
                          {desktopTracks.buffering && (
                            <PillLoader inline label="Loading…" />
                          )}
                          <div className="ml-auto flex items-center gap-1.5">
                            <button
                              onClick={() => void desktopPlayerControl('seek', -10).catch(() => {})}
                              className="h-8 px-3 rounded-full bg-white/[0.07] hover:bg-white/13 text-xs text-white transition-colors"
                            >
                              -10s
                            </button>
                            <GlassButton
                              size="sm"
                              material="tinted"
                              onClick={() => void desktopPlayerControl('toggle-pause').catch(() => {})}
                              className="bg-white text-[#08090A] hover:bg-zinc-200"
                            >
                              {desktopTracks.paused ? 'Play' : 'Pause'}
                            </GlassButton>
                            <button
                              onClick={() => void desktopPlayerControl('seek', 10).catch(() => {})}
                              className="h-8 px-3 rounded-full bg-white/[0.07] hover:bg-white/13 text-xs text-white transition-colors"
                            >
                              +10s
                            </button>
                            <button
                              onClick={() => void desktopPlayerControl('volume-down').catch(() => {})}
                              aria-label="Volume down"
                              className="h-8 px-3 rounded-full bg-white/[0.07] hover:bg-white/13 text-xs text-white transition-colors"
                            >
                              Vol -
                            </button>
                            <span className="text-xs text-[#8A8F98] w-9 text-center">
                              {Math.round(desktopTracks.volume)}%
                            </span>
                            <button
                              onClick={() => void desktopPlayerControl('volume-up').catch(() => {})}
                              aria-label="Volume up"
                              className="h-8 px-3 rounded-full bg-white/[0.07] hover:bg-white/13 text-xs text-white transition-colors"
                            >
                              Vol +
                            </button>
                          </div>
                        </div>
                        {desktopTracks.audio.length > 0 && (
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="text-[11px] uppercase tracking-wide text-[#8A8F98] mr-1">
                              Audio
                            </span>
                            {desktopTracks.audio.map((t) => (
                              <button
                                key={t.id}
                                onClick={() =>
                                  void desktopPlayerControl('set-audio', t.id)
                                    .then(() => getDesktopTracks().then(setDesktopTracks))
                                    .catch((e) => showToast(String(e)))
                                }
                                className={`h-8 px-3 rounded-full text-xs transition-colors ${
                                  t.selected
                                    ? 'bg-white text-[#08090A] font-medium'
                                    : 'bg-white/[0.07] text-white hover:bg-white/13'
                                }`}
                              >
                                {trackLanguageLabel(t)}
                                {t.channels ? ` · ${t.channels >= 6 ? '5.1' : t.channels === 2 ? 'Stereo' : `${t.channels}ch`}` : ''}
                              </button>
                            ))}
                          </div>
                        )}
                        {desktopTracks.subtitles.length > 0 && (
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="text-[11px] uppercase tracking-wide text-[#8A8F98] mr-1">
                              Captions
                            </span>
                            <button
                              onClick={() =>
                                void desktopPlayerControl('set-subtitle', -1)
                                  .then(() => getDesktopTracks().then(setDesktopTracks))
                                  .catch((e) => showToast(String(e)))
                              }
                              className={`h-8 px-3 rounded-full text-xs transition-colors ${
                                desktopTracks.subtitles.every((t) => !t.selected)
                                  ? 'bg-white text-[#08090A] font-medium'
                                  : 'bg-white/[0.07] text-white hover:bg-white/13'
                              }`}
                            >
                              Off
                            </button>
                            {desktopTracks.subtitles.map((t) => (
                              <button
                                key={t.id}
                                onClick={() =>
                                  void desktopPlayerControl('set-subtitle', t.id)
                                    .then(() => getDesktopTracks().then(setDesktopTracks))
                                    .catch((e) => showToast(String(e)))
                                }
                                className={`h-8 px-3 rounded-full text-xs transition-colors ${
                                  t.selected
                                    ? 'bg-white text-[#08090A] font-medium'
                                    : 'bg-white/[0.07] text-white hover:bg-white/13'
                                }`}
                              >
                                {trackLanguageLabel(t)}
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                    )}

                    {previewOnly && !previewAcked && !streamsLoading && (
                      <div className="mt-4 rounded-[14px] border border-amber-400/30 bg-amber-400/8 px-4 py-3 flex flex-wrap items-center gap-3">
                        <AlertTriangle className="w-4 h-4 text-amber-300 shrink-0" />
                        <p className="flex-1 min-w-[200px] text-xs text-amber-100/90">
                          Only a 15-min preview is available for this title on{' '}
                          {providerLabel(servedBy)} — it will stop at 15 minutes.
                        </p>
                        <button
                          onClick={() => {
                            setPreviewAcked(true)
                            void handlePlay(undefined, true)
                          }}
                          className="h-8 px-4 rounded-full bg-amber-300 text-[#08090A] hover:bg-amber-200 text-xs font-medium transition-colors"
                        >
                          Play preview anyway
                        </button>
                      </div>
                    )}

                    {/* Switch status line (§4): "Checking Dramachi…" while the walk runs. */}
                    {switchNote && streamsLoading && (
                      <div className="mt-4 flex items-center gap-2 text-xs text-[#8A8F98]">
                        <PillLoader />
                        <span>{switchNote}</span>
                      </div>
                    )}

                    {/* Ambiguous match (0.70–0.89): ask once, inline — never auto-play. */}
                    {pendingCandidate && !streamsLoading && (
                      <div className="mt-4 rounded-[14px] border border-white/12 bg-white/5 px-4 py-3 flex flex-wrap items-center gap-3">
                        <p className="flex-1 min-w-[200px] text-xs text-zinc-200">
                          Found {pendingCandidate.details.title}
                          {pendingCandidate.details.year
                            ? ` (${pendingCandidate.details.year})`
                            : ''}{' '}
                          on {providerLabel(pendingCandidate.provider)} — is this the same{' '}
                          {details?.media_type === 'series' ? 'show' : 'movie'}?
                        </p>
                        <GlassButton
                          size="sm"
                          material="tinted"
                          onClick={() => {
                            const c = pendingCandidate
                            if (!details) return
                            const siblings = details.dubs.map((x) => x.subject_id)
                            void loadStreams(c.provider, c.details.id.value, selectedSeason, selectedEpisode, siblings, {
                              title: details.title,
                              year: details.year,
                              mediaType: details.media_type,
                              autoSwitch: false,
                            })
                          }}
                          className="bg-white text-[#08090A] hover:bg-zinc-200"
                        >
                          Yes, play
                        </GlassButton>
                        <GlassButton
                          size="sm"
                          onClick={() => {
                            rejectedCandidatesRef.current.add(
                              `${pendingCandidate.provider}:${pendingCandidate.details.id.value}`,
                            )
                            advanceAfterRejection(alternatives)
                          }}
                        >
                          No, keep looking
                        </GlassButton>
                      </div>
                    )}

                    {/* Manual fallback when auto-switch is OFF (§8 step 2 button). */}
                    {!autoSwitch &&
                      !streamsLoading &&
                      details &&
                      !pendingCandidate &&
                      !noProvider &&
                      (previewOnly || releases.length === 0) && (
                        <div className="mt-4">
                          <GlassButton
                            material="tinted"
                            onClick={() => void handleTryAnotherProvider()}
                            className="bg-white text-[#08090A] hover:bg-zinc-200"
                          >
                            Try another provider
                          </GlassButton>
                          <p className="text-[11px] text-[#8A8F98] mt-2">
                            Look for a full-length copy on Dramachi or 4KHDHub.
                          </p>
                        </div>
                      )}

                    {/* §6 empty states, in place of the stream list. */}
                    {noProvider && !streamsLoading && details && (
                      <div className="mt-4 rounded-[14px] border border-white/12 bg-white/4 px-4 py-3 space-y-2">
                        {noProvider.unreachable.length > 0 ? (
                          <p className="text-xs text-zinc-200">
                            Couldn&apos;t reach{' '}
                            {noProvider.unreachable.map(providerLabel).join(', ')} — its
                            results aren&apos;t in this check.
                          </p>
                        ) : noProvider.preview_only ? (
                          <p className="text-xs text-zinc-200">
                            Only a 15-min preview exists for this title.
                          </p>
                        ) : (
                          <p className="text-xs text-zinc-200">
                            Not available on any provider right now.
                          </p>
                        )}
                        <p className="text-[11px] text-[#8A8F98]">
                          Checked: {noProvider.checked.map(providerLabel).join(', ') || '—'}
                          {(noProvider.unchecked ?? []).length > 0
                            ? ` · Not checked (ran out of time): ${(noProvider.unchecked ?? []).map(providerLabel).join(', ')}`
                            : ''}
                        </p>
                        {!noProvider.preview_only && noProvider.unreachable.length === 0 && (
                          <p className="text-[11px] text-[#8A8F98]">
                            Check the spelling or year, or try again later — catalogs change.
                            Installing a Stremio stream addon would widen the search.
                          </p>
                        )}
                        {selectedRelease && !isPreviewRelease(selectedRelease) && (
                          <GlassButton size="sm" onClick={() => openDownloadSheet()}>
                            Download full {selectedRelease.quality ?? 'copy'}
                          </GlassButton>
                        )}
                        <div>
                          <GlassButton
                            size="sm"
                            material="tinted"
                            onClick={() => {
                              if (!details) return
                              // Explicit Retry = fresh source search.
                              if (alternativesKeyRef.current) {
                                alternativesCacheRef.current.delete(
                                  alternativesKeyRef.current,
                                )
                              }
                              const siblings = details.dubs.map((x) => x.subject_id)
                              void loadStreams(details.id.provider, details.id.value, selectedSeason, selectedEpisode, siblings, {
                                title: details.title,
                                year: details.year,
                                mediaType: details.media_type,
                              })
                            }}
                            className="bg-white text-[#08090A] hover:bg-zinc-200"
                          >
                            Retry
                          </GlassButton>
                        </div>
                      </div>
                    )}
                  </div>
                </div>
              </div>
            </motion.div>
          ) : page === 'home' ? (
            /* First Screen: Full Blank Canvas + Big Playora Logo + Centered Glass Search Bar
               (on mobile when keyboard opens, logo collapses and search slides to the top) */
            <motion.div
              key="home"
              variants={PAGE_VARIANTS} custom={navDir} initial="enter" animate="center" exit="exit" transition={PAGE_VARIANT_TRANSITION}
              className={`h-full flex flex-col items-center max-w-2xl mx-auto transition-[padding] duration-300 ${
                mobileSearchActive ? 'justify-start pt-1' : 'justify-center -mt-8'
              }`}
            >
              <motion.div
                initial={{ opacity: 0, y: 12, scale: 0.96 }}
                animate={
                  mobileSearchActive
                    ? { opacity: 0, height: 0, marginBottom: 0, scale: 0.92 }
                    : { opacity: 1, height: 'auto', marginBottom: 36, scale: 1 }
                }
                transition={SPRING_SOFT}
                className="text-center overflow-hidden pointer-events-none shrink-0"
              >
                <h1 className="text-6xl sm:text-7xl font-semibold tracking-[-0.045em] bg-linear-to-b from-white via-white to-zinc-500 bg-clip-text text-transparent pb-1">
                  Playora
                </h1>
              </motion.div>

              <motion.div
                initial={{ opacity: 0, y: 14, scale: 0.97 }}
                animate={{ opacity: 1, y: 0, scale: 1 }}
                transition={{ ...SPRING_SOFT, delay: mobileSearchActive ? 0 : 0.05 }}
                className={`w-full relative ${
                  mobileSearchActive ? 'flex-1 min-h-0 flex flex-col' : ''
                }`}
              >
                <GlassCard className="rounded-[22px] shrink-0">
                  <div className="px-4 h-14 flex items-center gap-3">
                    {homeSearching ? (
                      <PillLoader />
                    ) : (
                      <Search className="w-4 h-4 text-[#8A8F98] shrink-0" />
                    )}
                    <input
                      ref={homeInputRef}
                      autoFocus={!isAndroid}
                      value={homeQuery}
                      onFocus={() => setHomeFocused(true)}
                      onBlur={() => setHomeFocused(false)}
                      onChange={(e) => setHomeQuery(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === 'ArrowDown') {
                          e.preventDefault()
                          setHomeIndex((i) => Math.min(i + 1, Math.max(0, homeResults.length - 1)))
                        } else if (e.key === 'ArrowUp') {
                          e.preventDefault()
                          setHomeIndex((i) => Math.max(i - 1, 0))
                        } else if (e.key === 'Enter') {
                          e.preventDefault()
                          if (homeDebounceRef.current !== null || homeSearching) {
                            if (homeDebounceRef.current !== null) {
                              window.clearTimeout(homeDebounceRef.current)
                              homeDebounceRef.current = null
                            }
                            executeHomeSearch(homeQuery)
                          } else if (homeResults[homeIndex]) {
                            openDetail(homeResults[homeIndex])
                          }
                        } else if (e.key === 'Escape' && homeQuery) {
                          e.preventDefault()
                          setHomeQuery('')
                        }
                      }}
                      placeholder={`Search ${searchProvider === 'all' ? 'all sources' : searchProviderLabel}...`}
                      className="flex-1 min-w-0 bg-transparent text-sm text-white placeholder:text-[#8A8F98] focus:outline-hidden"
                    />
                    {renderSearchProviderPicker('home')}
                    {homeQuery ? (
                      <button
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={() => setHomeQuery('')}
                        aria-label="Clear search"
                        className="text-[#8A8F98] hover:text-white transition-colors"
                      >
                        <X className="w-4 h-4" />
                      </button>
                    ) : mobileSearchActive ? (
                      <button
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={() => {
                          setHomeFocused(false)
                          homeInputRef.current?.blur()
                        }}
                        className="text-xs text-[#8A8F98] hover:text-white transition-colors px-1.5 py-1"
                      >
                        Cancel
                      </button>
                    ) : !isAndroid ? (
                      <kbd className="font-mono text-[10px] px-2 py-1 rounded-[8px] bg-white/6 text-[#8A8F98] border border-white/8">
                        ⌘K
                      </kbd>
                    ) : null}
                  </div>
                </GlassCard>

                <AnimatePresence>
                  {homeQuery.trim() && (
                    <motion.div
                      initial={{ opacity: 0, y: -4 }}
                      animate={{ opacity: 1, y: 0 }}
                      exit={{ opacity: 0, y: -4 }}
                      transition={{ duration: 0.16, ease: 'easeOut' }}
                      className={
                        mobileSearchActive
                          ? 'mt-2.5 flex-1 min-h-0 flex flex-col z-40'
                          : 'absolute left-0 right-0 mt-2.5 z-40'
                      }
                    >
                      <GlassCard className="rounded-[22px] p-2 max-h-full overflow-hidden">
                        <div
                          ref={homeListRef}
                          style={
                            mobileResultsMaxHeight
                              ? { maxHeight: `${mobileResultsMaxHeight}px` }
                              : undefined
                          }
                          className={`space-y-1 overflow-y-auto overscroll-contain ${
                            mobileSearchActive ? '' : 'max-h-72'
                          }`}
                        >
                          {homeResults.map((item, idx) => (
                            <button
                              key={`${item.id.provider}-${item.id.value}`}
                              onMouseDown={(e) => e.preventDefault()}
                              onMouseEnter={() => setHomeIndex(idx)}
                              onClick={() => openDetail(item)}
                              className={`w-full px-3 py-2.5 rounded-[14px] flex items-center justify-between text-left transition-colors ${
                                idx === homeIndex
                                  ? 'bg-white/11 text-white'
                                  : 'hover:bg-white/6'
                              }`}
                            >
                              <div className="flex items-center gap-3 min-w-0">
                                {item.poster_url ? (
                                  <img
                                    src={item.poster_url}
                                    alt=""
                                    loading="lazy"
                                    decoding="async"
                                    className="w-7 h-10 rounded-md object-cover shrink-0"
                                  />
                                ) : null}
                                <span className="font-mono text-[10px] uppercase px-2 py-0.5 rounded-full bg-white/[0.07] text-[#8A8F98] shrink-0">
                                  {item.media_type}
                                </span>
                                <span className="text-xs font-medium text-white truncate">
                                  {item.title}
                                </span>
                              </div>
                              <div className="flex items-center gap-2 text-[#8A8F98] shrink-0 ml-2">
                                <span className="font-mono text-[11px]">{item.year ?? ''}</span>
                                <ArrowUpRight className="w-3.5 h-3.5" />
                              </div>
                            </button>
                          ))}
                          {homeSearching && homeResults.length === 0 && (
                            <div className="py-1">
                              <PillLoader label="Searching…" />
                              <div
                                className="t-skel-skeleton is-pulsing"
                                style={{ '--pulse-count': 'infinite' } as React.CSSProperties}
                              >
                                {Array.from({ length: 4 }).map((_, i) => (
                                  <div
                                    key={i}
                                    className="px-3 py-2.5 flex items-center gap-3"
                                  >
                                    <div className="w-7 h-10 rounded-md bg-white/8 shrink-0" />
                                    <div className="flex-1 min-w-0 space-y-2">
                                      <div className="h-2.5 w-3/4 rounded-sm bg-white/8" />
                                      <div className="h-2 w-1/3 rounded-sm bg-white/6" />
                                    </div>
                                  </div>
                                ))}
                              </div>
                            </div>
                          )}
                          {!homeSearching && homeResults.length === 0 && (
                            <p className="text-xs text-[#8A8F98] text-center py-5">
                              No results for “{homeQuery}”
                            </p>
                          )}
                        </div>
                        {homeResults.length > 0 && !mobileSearchActive && (
                          <div className="px-3 pt-2 pb-1 mt-1 border-t border-white/6 flex items-center justify-between text-[10px] font-mono text-[#8A8F98]">
                            <span>↑↓ Navigate</span>
                            <span>↵ Open · Esc Clear</span>
                          </div>
                        )}
                      </GlassCard>
                    </motion.div>
                  )}
                </AnimatePresence>
              </motion.div>

              <AnimatePresence>
                {!homeQuery.trim() && !mobileSearchActive && (
                  <motion.div
                    initial={{ opacity: 0, y: 10 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0, y: 6 }}
                    transition={SPRING_SNAPPY}
                    className="flex items-center gap-2.5 mt-7"
                  >
                    {(
                      [
                        { id: 'browse', label: 'Browse Library' },
                        { id: 'history', label: 'Watch History' },
                      ] as const
                    ).map((pill) => (
                      <GlassButton
                        key={pill.id}
                        size="sm"
                        onClick={() => {
                          if (isAndroid && pill.id === 'history') {
                            navigateTo('settings')
                          } else {
                            navigateTo(pill.id)
                          }
                        }}
                      >
                        {pill.label}
                      </GlassButton>
                    ))}
                  </motion.div>
                )}
              </AnimatePresence>

            </motion.div>
          ) : page === 'browse' ? (
            /* Browse Page */
            <motion.div
              key="browse"
              variants={PAGE_VARIANTS} custom={navDir} initial="enter" animate="center" exit="exit" transition={PAGE_VARIANT_TRANSITION}
              className="max-w-6xl mx-auto pt-8 space-y-6 [touch-action:pan-y]"
              onTouchStart={(e) => {
                const t = e.touches[0]
                browseTouchStart.current = t
                  ? {
                      x: t.clientX,
                      y: t.clientY,
                      lastX: t.clientX,
                      lastY: t.clientY,
                      t: Date.now(),
                    }
                  : null
              }}
              onTouchMove={(e) => {
                const t = e.touches[0]
                if (t && browseTouchStart.current) {
                  browseTouchStart.current.lastX = t.clientX
                  browseTouchStart.current.lastY = t.clientY
                }
              }}
              onTouchCancel={(e) => {
                // A nested scroller claiming the gesture fires
                // touchcancel instead of touchend — run the same
                // section-turn check from the last tracked position.
                // touch-action: pan-y above keeps horizontal swipes
                // coming to us while vertical scroll stays native.
                const start = browseTouchStart.current
                browseTouchStart.current = null
                if (!start || selectedCatalog) return
                const dx = start.lastX - start.x
                const dy = start.lastY - start.y
                const dt = Date.now() - start.t
                if (
                  dt < 700 &&
                  Math.abs(dx) > 64 &&
                  Math.abs(dx) > Math.abs(dy) * 1.8 &&
                  !(e.target as HTMLElement).closest('input, textarea')
                ) {
                  const sections: BrowseFilter[] = [
                    'all',
                    'movie',
                    'series',
                    'anime',
                  ]
                  const idx = sections.indexOf(browseFilter)
                  const next = idx + (dx < 0 ? 1 : -1)
                  if (idx >= 0 && next >= 0 && next < sections.length) {
                    if (showSwipeHint) dismissSwipeHint()
                    setBrowseSwipeDir(dx < 0 ? 1 : -1)
                    setBrowseFilter(sections[next])
                    setBrowseFilterOpen(false)
                  }
                }
              }}
              onTouchEnd={(e) => {
                // Horizontal intent lock (like the player gestures):
                // a clear sideways thumb swipe turns the section page
                // (All → Movies → Series → Anime, swipe back returns);
                // anything mostly vertical is scroll and never switches.
                // Swipe down at the top still opens search.
                const start = browseTouchStart.current
                browseTouchStart.current = null
                const end = e.changedTouches[0]
                if (!start || !end || selectedCatalog) return
                const dx = end.clientX - start.x
                const dy = end.clientY - start.y
                const dt = Date.now() - start.t
                if (
                  dt < 700 &&
                  Math.abs(dx) > 64 &&
                  Math.abs(dx) > Math.abs(dy) * 1.8 &&
                  !(e.target as HTMLElement).closest('input, textarea')
                ) {
                  const sections: BrowseFilter[] = [
                    'all',
                    'movie',
                    'series',
                    'anime',
                  ]
                  const idx = sections.indexOf(browseFilter)
                  const next = idx + (dx < 0 ? 1 : -1)
                  if (idx >= 0 && next >= 0 && next < sections.length) {
                    if (showSwipeHint) dismissSwipeHint()
                    setBrowseSwipeDir(dx < 0 ? 1 : -1)
                    setBrowseFilter(sections[next])
                    setBrowseFilterOpen(false)
                  }
                  return
                }
                if (browseSearchOpen) return
                const mainEl = document.querySelector('main')
                if (dy > 60 && Math.abs(dy) > Math.abs(dx) && (!mainEl || mainEl.scrollTop <= 0)) {
                  setBrowseSearchOpen(true)
                }
              }}
            >
              {/* Design change: no top bar — a search icon and a folded
                  filter control. The search is a magnifier icon, not a bar;
                  tap it (or swipe down) to expand the bar. Favorites left
                  Browse and will live in the Settings redesign instead. */}
              <div className="flex items-center justify-between gap-3">
                <GlassButton
                  onClick={() => setBrowseSearchOpen((v) => !v)}
                  aria-label="Search browse"
                  material={browseSearchOpen ? 'tinted' : 'clear'}
                  className={browseSearchOpen ? 'w-10 !px-0 bg-white text-[#08090A]' : 'w-10 !px-0'}
                >
                  <Search className="w-4 h-4" />
                </GlassButton>

                {/* Category picker: the SAME popup as the search
                    provider select (item 3) — GlassDropdownMenu, opening
                    downward below its trigger, clear of the status bar.
                    Live TV is gone (item 5): All / Movies / Series /
                    Anime only. */}
                <GlassDropdownMenu
                  tempo="quick"
                  open={browseFilterOpen}
                  onOpenChange={setBrowseFilterOpen}
                >
                  <GlassButtonGroup size="sm" className="bg-neutral-900 text-white">
                    <GlassDropdownMenuTrigger asChild>
                      <GlassButtonGroupItem
                        aria-label="Browse category"
                        onMouseDown={(e) => e.preventDefault()}
                      >
                        <span>
                          {browseFilter === 'movie'
                            ? 'Movies'
                            : browseFilter === 'series'
                              ? 'Series'
                              : browseFilter === 'anime'
                                ? 'Anime'
                                : 'All'}
                        </span>
                        <ChevronDown
                          className={`w-3.5 h-3.5 transition-transform ${browseFilterOpen ? 'rotate-180' : ''}`}
                        />
                      </GlassButtonGroupItem>
                    </GlassDropdownMenuTrigger>
                  </GlassButtonGroup>
                  <GlassDropdownMenuContent>
                    {(
                      [
                        { value: 'all', label: 'All' },
                        { value: 'movie', label: 'Movies' },
                        { value: 'series', label: 'Series' },
                        { value: 'anime', label: 'Anime' },
                      ] as const
                    ).map((opt) => (
                      <GlassDropdownMenuItem
                        key={opt.value}
                        onSelect={() => {
                          const sections: BrowseFilter[] = ['all', 'movie', 'series', 'anime']
                          setBrowseSwipeDir(
                            sections.indexOf(opt.value) >= sections.indexOf(browseFilter) ? 1 : -1,
                          )
                          setBrowseFilter(opt.value)
                          setBrowseFilterOpen(false)
                        }}
                      >
                        {opt.label}
                        {browseFilter === opt.value && <Check className="w-4 h-4 ml-auto" />}
                      </GlassDropdownMenuItem>
                    ))}
                  </GlassDropdownMenuContent>
                </GlassDropdownMenu>
              </div>

              <AnimatePresence>
                {browseSearchOpen && (
                  <motion.div
                    // Zooms out of the magnifier icon: the bar scales
                    // up from a dot at its top-left corner — directly
                    // under the icon in the corner — like the glass
                    // menus grow out of their trigger. Uniform scale,
                    // NOT scaleX: a one-axis stretch reads as a side
                    // slide, which is what the user corrected.
                    style={{ transformOrigin: 'left top' }}
                    initial={{ opacity: 0, scale: 0.2 }}
                    animate={{ opacity: 1, scale: 1 }}
                    exit={{ opacity: 0, scale: 0.2 }}
                    transition={SPRING_SOFT}
                  >
                    <GlassCard className="rounded-[22px] shrink-0">
                      <div className="px-4 h-12 flex items-center gap-3">
                        <Search className="w-4 h-4 text-[#8A8F98] shrink-0" />
                        <input
                          ref={browseInputRef}
                          value={browseQuery}
                          onFocus={() => setBrowseFocused(true)}
                          onBlur={() => setBrowseFocused(false)}
                          onChange={(e) => {
                            const v = e.target.value
                            setBrowseQuery(v)
                            // Searching always searches all sources,
                            // not the Anime section.
                            if (v && browseFilter === 'anime') {
                              setBrowseFilter('all')
                            }
                          }}
                          placeholder={`Search ${searchProvider === 'all' ? 'all sources' : searchProviderLabel}...`}
                          className="flex-1 min-w-0 bg-transparent text-sm text-white placeholder:text-[#8A8F98] focus:outline-hidden"
                        />
                        {renderSearchProviderPicker('browse')}
                        {!browseQuery.trim() && !isAndroid && (
                          <kbd className="font-mono text-[10px] px-2 py-1 rounded-[8px] bg-white/6 text-[#8A8F98] border border-white/8 shrink-0">
                            ⌘K
                          </kbd>
                        )}
                        <button
                          onClick={() => {
                            setBrowseQuery('')
                            setBrowseSearchOpen(false)
                          }}
                          aria-label="Close search"
                          className="text-[#8A8F98] hover:text-white transition-colors"
                        >
                          <X className="w-4 h-4" />
                        </button>
                      </div>
                    </GlassCard>
                  </motion.div>
                )}
              </AnimatePresence>

              <AnimatePresence>
                {showSwipeHint && (
                  <motion.div
                    key="swipe-hint"
                    initial={{ opacity: 0 }}
                    animate={{ opacity: 1 }}
                    exit={{ opacity: 0 }}
                    transition={{ duration: 0.25 }}
                    onClick={dismissSwipeHint}
                    className="fixed inset-0 z-40 flex items-center justify-center px-6 bg-black/65"
                    role="dialog"
                    aria-label="Swipe hint"
                  >
                    <motion.div
                      initial={{ opacity: 0, y: 24, scale: 0.94 }}
                      animate={{ opacity: 1, y: 0, scale: 1 }}
                      exit={{ opacity: 0, y: 14, scale: 0.96 }}
                      transition={SPRING_SOFT}
                      onClick={(e) => e.stopPropagation()}
                      className="w-full max-w-[320px]"
                    >
                      <GlassCard className="rounded-[28px] px-6 pt-7 pb-5 flex flex-col items-center text-center shadow-2xl">
                      <div className="flex items-center gap-4 text-white" aria-hidden>
                        <motion.span
                          animate={{ x: [0, -10, 0], opacity: [0.45, 1, 0.45] }}
                          transition={{ duration: 1.4, repeat: Infinity, ease: 'easeInOut' }}
                          className="text-2xl leading-none"
                        >
                          ←
                        </motion.span>
                        <motion.span
                          animate={{ x: [-14, 14, -14] }}
                          transition={{ duration: 1.4, repeat: Infinity, ease: 'easeInOut' }}
                          className="text-3xl leading-none"
                        >
                          ⇄
                        </motion.span>
                        <motion.span
                          animate={{ x: [0, 10, 0], opacity: [0.45, 1, 0.45] }}
                          transition={{ duration: 1.4, repeat: Infinity, ease: 'easeInOut' }}
                          className="text-2xl leading-none"
                        >
                          →
                        </motion.span>
                      </div>
                      <p className="mt-5 text-base font-semibold text-white">
                        Swipe to see Anime
                      </p>
                      <p className="mt-1.5 text-sm text-white/70">
                        Swipe left or right · Movies · Series · Anime
                      </p>
                      <GlassButton
                        size="lg"
                        material="tinted"
                        onClick={() => {
                          // Demo it: dismiss and actually swipe the
                          // section over to Anime so the user sees
                          // the page turn happen. Chips follow
                          // browseFilter, so they stay in sync.
                          const sections: BrowseFilter[] = [
                            'all',
                            'movie',
                            'series',
                            'anime',
                          ]
                          setBrowseSwipeDir(
                            sections.indexOf('anime') >=
                              sections.indexOf(browseFilter)
                              ? 1
                              : -1,
                          )
                          dismissSwipeHint()
                          setBrowseFilter('anime')
                          setBrowseFilterOpen(false)
                        }}
                        className="mt-6 w-full bg-white text-black font-semibold"
                      >
                        Okay
                      </GlassButton>
                      </GlassCard>
                    </motion.div>
                  </motion.div>
                )}
              </AnimatePresence>

              <motion.div
                key={browseFilter}
                initial={{ opacity: 0, x: browseSwipeDir * 28 }}
                animate={{ opacity: 1, x: 0 }}
                transition={SPRING_SOFT}
              >
              {(browseLoading && browseItems.length === 0) ||
              (animeLoading && animeItems.length === 0) ||
              (browseSearching && browseQuery.trim() && browseSearchResults.length === 0) ? (
              /* Bug 6: a real loading state — skeleton cards + text, so the
                 page never sits blank while the catalog loads. */
              <div className="space-y-4">
                <PillLoader
                  label={
                    browseSearching && browseQuery.trim()
                      ? `Searching ${searchProvider === 'all' ? 'all sources' : searchProviderLabel}…`
                      : 'Loading…'
                  }
                />
                {/* transitions.dev 14 skeleton pulse: the grid itself is
                    the pulsing skeleton layer; --pulse-count is infinite
                    here because the load has no known end (the snippet's
                    default of 1 pulse is for a reveal that follows at
                    once). */}
                <div
                  className="t-skel-skeleton is-pulsing grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 gap-4"
                  style={{ '--pulse-count': 'infinite' } as React.CSSProperties}
                >
                  {Array.from({ length: 10 }).map((_, i) => (
                    <div
                      key={i}
                      className="aspect-2/3 rounded-[22px] bg-white/6"
                    />
                  ))}
                </div>
              </div>
              ) : filteredBrowseItems.length === 0 ? (
              <div className="flex flex-col items-center justify-center text-center py-20 px-4 gap-3">
                <Film className="w-7 h-7 text-white/20" />
                <p className="text-sm text-[#8A8F98]">
                  {browseQuery.trim()
                    ? `No results for “${browseQuery.trim()}”.`
                    : browseFilter === 'favorites'
                      ? 'No favorites yet.'
                      : browseFilter === 'anime'
                        ? (animeNotice ?? 'No anime found right now.')
                        : (browseNotice ?? 'No catalog items available.')}
                </p>
              </div>
              ) : (
              <>
              <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 gap-4 sm:gap-5">
                {browseGridCards}
              </div>
              {!browseQuery.trim() &&
                (browseFilter === 'all' ||
                  browseFilter === 'movie' ||
                  browseFilter === 'series' ||
                  browseFilter === 'anime') &&
                (browseFilter === 'anime' ? animeHasMore : browseHasMore) && (
                  <div className="flex justify-center pt-2">
                    <GlassButton
                      size="sm"
                      onClick={loadMoreBrowse}
                      disabled={browseLoadingMore}
                    >
                      {browseLoadingMore && (
                        <PillLoader />
                      )}
                      {browseLoadingMore ? 'Loading…' : 'Load more'}
                    </GlassButton>
                  </div>
                )}
              </>
              )}

              </motion.div>
            </motion.div>
          ) : page === 'history' ? (
            /* History Page */
            <motion.div
              key="history"
              variants={PAGE_VARIANTS} custom={navDir} initial="enter" animate="center" exit="exit" transition={PAGE_VARIANT_TRANSITION}
              /* pb-24: the last grid row must end fully above the floating
                 bottom nav at max scroll — on top of main's own bottom
                 padding, so it can never slide under the nav pill. */
              className="max-w-5xl mx-auto pt-8 pb-24 sm:pb-10 space-y-5"
            >
              {selectedHistoryKeys.length > 0 ? (
                /* Selection-mode header: three clean zones, no crowding —
                   Cancel left, count centred, red Delete right. Each
                   button is 44px tall with breathing room, so nothing
                   overlaps even at 360px wide. */
                <div className="grid grid-cols-[1fr_auto_1fr] items-center gap-2 min-h-11">
                  <div className="flex justify-start">
                    <GlassButton
                      onClick={() => setSelectedHistoryKeys([])}
                    >
                      Cancel
                    </GlassButton>
                  </div>
                  <span className="text-xs font-normal text-[#8A8F98] whitespace-nowrap">
                    <PopInNumber value={selectedHistoryKeys.length} /> selected
                  </span>
                  <div className="flex justify-end">
                    <GlassButton
                      material="tinted"
                      onClick={deleteSelectedHistory}
                      title="Delete selected history"
                      aria-label="Delete selected history"
                      className="bg-rose-500/80 text-white hover:bg-rose-500"
                    >
                      <Trash2 className="w-4 h-4" />
                      Delete
                    </GlassButton>
                  </div>
                </div>
              ) : (
                <div className="flex items-center gap-3 min-w-0">
                  {/* Prominent icon-only back button (global rule) — no
                      "Settings" label next to it. */}
                  <ProminentBackButton onBack={() => setPage('settings')} />
                  <h2 className="text-lg font-medium tracking-tight text-white truncate">
                    Watch History
                  </h2>
                </div>
              )}

              {historyLoading && historyItems.length === 0 ? (
                <PillLoader label="Loading…" />
              ) : historyItems.length === 0 ? (
                <div className="flex flex-col items-center justify-center text-center py-20 px-4 gap-3">
                  <Clock className="w-7 h-7 text-white/20" />
                  <p className="text-sm text-[#8A8F98]">
                    No watch history recorded yet.
                  </p>
                </div>
              ) : (
                <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 gap-4">
                  {historyItems.map((item, idx) => {
                    const k = historyKeyOf(item)
                    return (
                      <HistoryCard
                        key={k}
                        item={item}
                        index={idx}
                        selectionMode={selectedHistoryKeys.length > 0}
                        selected={selectedHistoryKeys.includes(k)}
                        onOpen={() => openHistoryEntry(item)}
                        onPlay={() => openHistoryEntry(item, 'play')}
                        onLongPress={() => startHistorySelection(item)}
                        onToggleSelect={() => toggleHistorySelection(item)}
                        onSwipeDelete={() => deleteSingleHistory(item)}
                      />
                    )
                  })}
                </div>
              )}
            </motion.div>
          ) : page === 'downloads' ? (
            /* Downloads Queue & Offline Library Page */
            <motion.div
              key="downloads"
              variants={PAGE_VARIANTS} custom={navDir} initial="enter" animate="center" exit="exit" transition={PAGE_VARIANT_TRANSITION}
              className="max-w-5xl mx-auto pt-8 pb-24 sm:pb-10 space-y-8"
            >
              {/* Active Queue: completed rows live in the library
                  below, so the queue shows only Downloading / Paused /
                  Failed — the same file is never listed twice and the
                  count is honest. */}
              {(() => {
                const activeDownloads = downloads.filter((d) => d.status !== 'Completed')
                if (activeDownloads.length === 0) return null
                return (
                <section className="space-y-3">
                  <div className="flex items-center justify-between">
                    <h2 className="text-sm font-mono uppercase tracking-wider text-[#8A8F98]">
                      Active Queue ({activeDownloads.length})
                    </h2>
                  </div>
                  <div className="divide-y divide-white/6">
                      {activeDownloads.map((dl) => {
                        const isDownloading = dl.status === 'Downloading'
                        const isPausedOrFailed =
                          dl.status === 'Paused' || dl.status.startsWith('Failed')
                        const clean = cleanDownloadTitle(dl.title)
                        // Display status: old builds stored raw OS errors;
                        // never show "(os error N)". Short label for the
                        // tight spots, reason once on a full-width line.
                        const displayStatus = displayDownloadStatus(dl.status)
                        const shortStatus = shortDownloadStatus(displayStatus)
                        const failureReason = downloadFailureReason(displayStatus)
                        const subtitleParts = dl.subtitle.split('·').map((p) => p.trim())
                        const quality = subtitleParts[0] || ''
                        // Middle line is quality · size only — audio
                        // stays on the library card below, not here.
                        const detailLine = [quality, dl.total ? formatBytes(dl.total) : null]
                          .filter(Boolean)
                          .join(' · ')
                        return (
                          <div key={dl.id} className="p-4">
                            {/* Top line: tile + text + actions. On phone
                                width the progress block below is full
                                width, so this line never squeezes the
                                text into a one-word column. */}
                            <div className="flex items-center gap-4">
                              <DownloadTile coverUrl={dl.cover_url} title={clean.title} />
                            <div className="min-w-0 flex-1">
                              <p className="text-sm font-medium text-white leading-snug">
                                {clean.title}
                                {clean.year ? ` (${clean.year})` : ''}
                              </p>
                              {detailLine && (
                                <p className="font-mono text-[11px] text-[#8A8F98] mt-0.5">
                                  {detailLine}
                                </p>
                              )}
                              <p className="font-mono text-[11px] text-[#8A8F98] mt-0.5">
                                {formatBytes(dl.downloaded)}
                                {dl.total ? ` / ${formatBytes(dl.total)}` : ''} ·{' '}
                                {dl.bytes_per_second > 0
                                  ? `${formatBytes(dl.bytes_per_second)}/s`
                                  : shortStatus}
                              </p>
                            </div>

                            {/* Desktop progress column (sm+ only): the
                                short one-word label only — never a
                                sentence, it wraps one word per line
                                in 144px. Phones use the full-width
                                block below instead. */}
                            <div className="hidden sm:block w-36 shrink-0">
                              <div className="flex justify-between font-mono text-[10px] text-[#8A8F98] mb-1">
                                <span>{Math.max(0, Math.min(100, dl.percent)).toFixed(0)}%</span>
                                <span className="ml-2 text-right">{shortStatus}</span>
                              </div>
                              <div className="h-1 rounded-full bg-white/8 overflow-hidden">
                                <div
                                  className="h-full w-full origin-left rounded-full bg-white transition-transform duration-300"
                                  style={{ transform: `scaleX(${Math.max(0, Math.min(100, dl.percent)) / 100})` }}
                                />
                              </div>
                            </div>

                            <div className="flex items-center gap-2 shrink-0">
                              {isDownloading && (
                                <GlassButton
                                  size="sm"
                                  title="Pause"
                                  aria-label="Pause"
                                  onClick={() =>
                                    pauseDownload(dl.id)
                                      .then(() => getDownloads().then(setDownloads))
                                      .catch((e) => showToast(String(e)))
                                  }
                                  className="w-9 !px-0"
                                >
                                  <Pause className="w-3.5 h-3.5" />
                                </GlassButton>
                              )}
                              {isPausedOrFailed && (
                                <GlassButton
                                  size="sm"
                                  title={dl.status === 'Paused' ? 'Resume' : 'Retry'}
                                  aria-label={dl.status === 'Paused' ? 'Resume' : 'Retry'}
                                  onClick={() =>
                                    retryDownload(dl.id)
                                      .then(() => getDownloads().then(setDownloads))
                                      .catch((e) => showToast(String(e)))
                                  }
                                  className="w-9 !px-0"
                                >
                                  {dl.status === 'Paused' ? (
                                    <Play className="w-3.5 h-3.5 fill-current ml-0.5" />
                                  ) : (
                                    <RotateCw className="w-3.5 h-3.5" />
                                  )}
                                </GlassButton>
                              )}
                              <GlassButton
                                size="sm"
                                material="tinted"
                                title="Delete"
                                aria-label={`Delete ${dl.title}`}
                                onClick={() =>
                                  setConfirmAction({
                                    title: 'Delete this download?',
                                    body: `“${clean.title}${clean.year ? ` (${clean.year})` : ''}” and its file will be deleted from this device.`,
                                    confirmLabel: 'Delete',
                                    destructive: true,
                                    onConfirm: () =>
                                      deleteDownload(dl.id, true)
                                        .then(() => {
                                          getDownloads().then(setDownloads)
                                          getDownloadedLibrary().then(setLocalLibrary)
                                        })
                                        .catch((e) => showToast(String(e))),
                                  })
                                }
                                className="w-9 !px-0 bg-rose-500/15 text-rose-300 hover:bg-rose-500/30 hover:text-white"
                              >
                                <Trash2 className="w-3.5 h-3.5" />
                              </GlassButton>
                            </div>
                            </div>
                            {/* Phone progress block (sm+ uses the column
                                above): full width, so the bar and the
                                one-word label never squeeze the text. */}
                            <div className="sm:hidden mt-3">
                              <div className="flex justify-between font-mono text-[10px] text-[#8A8F98] mb-1">
                                <span>{Math.max(0, Math.min(100, dl.percent)).toFixed(0)}%</span>
                                <span>{shortStatus}</span>
                              </div>
                              <div className="h-1 rounded-full bg-white/8 overflow-hidden">
                                <div
                                  className="h-full w-full origin-left rounded-full bg-white transition-transform duration-300"
                                  style={{ transform: `scaleX(${Math.max(0, Math.min(100, dl.percent)) / 100})` }}
                                />
                              </div>
                            </div>
                            {/* Failure reason, once, on a full-width line
                                that wraps normally — never inside a narrow
                                column, never a raw OS error. */}
                            {failureReason && (
                              <p className="mt-2 text-[11px] leading-snug text-rose-300/90">
                                {failureReason}
                              </p>
                            )}
                          </div>
                        )
                      })}
                    </div>
                </section>
                )
              })()}

              {/* Offline Downloaded Library */}
              <section className="space-y-4">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <h2 className="text-lg font-medium tracking-tight text-white">
                      Downloaded Library
                    </h2>
                  </div>

                  <GlassTabs
                    size="sm"
                    aria-label="Library filter"
                    options={[
                      { value: 'all', label: 'All' },
                      { value: 'Movie', label: 'Movies' },
                      { value: 'Series', label: 'Series' },
                    ]}
                    value={libFilter}
                    onValueChange={setLibFilter}
                  />
                </div>

                {localLibrary.filter((f) => libFilter === 'all' || f.category === libFilter)
                  .length > 0 ? (
                  <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
                    {localLibrary
                      .filter((f) => libFilter === 'all' || f.category === libFilter)
                      .map((file) => (
                        <div
                          key={file.path}
                          className="rounded-[22px] bg-white/3 p-4 flex flex-col justify-between gap-4"
                        >
                          <div className="flex items-start gap-3.5">
                            {/* Poster from the download record: the
                                library is scanned from disk by
                                filename, so it has no cover of its
                                own — match the file to its download
                                entry by exact path and use the cover
                                saved when the download started
                                (details.poster_url). Old entries
                                without one fall back to the neutral
                                tile, never an invented poster. */}
                            <DownloadTile
                              coverUrl={
                                downloads.find((d) => d.path === file.path)?.cover_url ?? null
                              }
                              title={file.group || file.title}
                            />
                            <div className="min-w-0 flex-1">
                              <div className="flex items-center gap-1.5 mb-1">
                                <span className="font-mono text-[10px] uppercase px-2 py-0.5 rounded-full bg-white/[0.07] text-[#8A8F98] inline-flex items-center gap-1">
                                  {file.category === 'Series' ? (
                                    <Tv className="w-2.5 h-2.5" />
                                  ) : (
                                    <Film className="w-2.5 h-2.5" />
                                  )}
                                  {file.category}
                                </span>
                                <span className="font-mono text-[10px] text-[#8A8F98]">
                                  {formatBytes(file.size_bytes)}
                                </span>
                              </div>
                              <p className="text-xs font-medium text-white leading-snug">
                                {(() => {
                                  const clean = cleanDownloadTitle(file.title)
                                  return `${clean.title}${clean.year ? ` (${clean.year})` : ''}`
                                })()}
                              </p>
                            </div>
                          </div>

                          <div className="flex items-center justify-between pt-2 border-t border-white/6">
                            <GlassButton
                              size="sm"
                              material="tinted"
                              onClick={() =>
                                playMedia({
                                  player,
                                  provider: 'moviebox',
                                  subject_id: '',
                                  title: file.title,
                                  cover_url: null,
                                  media_type: file.category === 'Series' ? 'series' : 'movie',
                                  year: null,
                                  season: 0,
                                  episode: 0,
                                  release: null,
                                  direct_url: file.path,
                                  subtitle_url: null,
                                })
                                  .then(showToast)
                                  .catch((e) => showToast(String(e)))
                              }
                              className="bg-white text-[#08090A] hover:bg-zinc-200 text-xs font-medium"
                            >
                              <Play className="w-3 h-3 fill-current" /> Play
                            </GlassButton>

                            <div className="flex items-center gap-1.5">
                              <GlassButton
                                size="sm"
                                material="tinted"
                                title="Open folder"
                                aria-label="Open folder"
                                onClick={() =>
                                  openInFolder(file.path).catch((e) => showToast(String(e)))
                                }
                                className="w-8 !px-0 bg-neutral-900 text-[#8A8F98] hover:text-white"
                              >
                                <FolderOpen className="w-3.5 h-3.5" />
                              </GlassButton>
                              <GlassButton
                                size="sm"
                                material="tinted"
                                title="Delete file"
                                aria-label={`Delete ${file.title}`}
                                onClick={() =>
                                  setConfirmAction({
                                    title: 'Delete this file?',
                                    body: `“${file.title}” will be deleted from this device.`,
                                    confirmLabel: 'Delete',
                                    destructive: true,
                                    onConfirm: () =>
                                      deleteLocalFile(file.path)
                                        .then(() => {
                                          showToast(`Deleted ${file.title}`)
                                          getDownloadedLibrary().then(setLocalLibrary)
                                        })
                                        .catch((e) => showToast(String(e))),
                                  })
                                }
                                className="w-9 !px-0 bg-rose-500/15 text-rose-300 hover:bg-rose-500/30 hover:text-white"
                              >
                                <Trash2 className="w-3.5 h-3.5" />
                              </GlassButton>
                            </div>
                          </div>
                        </div>
                      ))}
                  </div>
                ) : (
                  <div className="p-10 text-center">
                    <p className="text-xs text-[#8A8F98]">
                      No downloaded movies or series yet.
                    </p>
                  </div>
                )}
              </section>
            </motion.div>
          ) : (
            /* Settings Page — flat Material 3 list (Track 1 redesign).
               Top level: 11 rows in 6 sections. Details live one tap away
               in sub-screens driven by settingsView (local state — the Page
               type and bottom nav are untouched), except Watch History,
               which navigates to the existing 'history' page. */
            <motion.div
              key="settings"
              variants={PAGE_VARIANTS} custom={navDir} initial="enter" animate="center" exit="exit" transition={PAGE_VARIANT_TRANSITION}
              className="max-w-2xl mx-auto pt-8 space-y-6"
            >
              {settingsView === 'main' ? (
                <>
                  <h2 className="text-lg font-medium tracking-tight text-white px-2">Settings</h2>

                  <SettingsSection title="Playback & Experience">
                    <SettingsRow
                      label="Player"
                      icon={<Play className="w-4 h-4" />}
                      value={formatPlayerName(player)}
                      hint="Default player, audio, captions & gestures"
                      chevron
                      onClick={() => setSettingsView('player')}
                    />
                    <SettingsRow
                      label="Stream addons"
                      icon={<Layers className="w-4 h-4" />}
                      value={`${addons.length} installed`}
                      hint="Torrentio, Peerflix & custom addons"
                      chevron
                      onClick={() => setSettingsView('addons')}
                    />
                    <SettingsRow
                      label="Hide Home screen"
                      icon={<Compass className="w-4 h-4" />}
                      value={hideHomeScreen ? 'On' : 'Off'}
                      hint="Start on Browse and show History in the nav bar"
                      right={
                        <SettingsSwitch
                          checked={hideHomeScreen}
                          onToggle={() => {
                            const next = !hideHomeScreen
                            setHideHomeScreen(next)
                            try {
                              localStorage.setItem('playora_hide_home', next ? '1' : '0')
                            } catch {
                              // Ignore storage errors
                            }
                          }}
                          label="Hide Home screen"
                        />
                      }
                    />
                  </SettingsSection>

                  <SettingsSection title="Your Library">
                    <SettingsRow
                      label="Watch history"
                      icon={<Clock className="w-4 h-4" />}
                      value={`${historyItems.length} ${historyItems.length === 1 ? 'item' : 'items'}`}
                      chevron
                      onClick={() => setPage('history')}
                    />
                    <SettingsRow
                      label="Favorites"
                      icon={<Heart className="w-4 h-4" />}
                      value={`${favorites.length} saved`}
                      chevron
                      onClick={() => setSettingsView('favorites')}
                    />
                  </SettingsSection>

                  <SettingsSection title="Storage, Updates & System">
                    <SettingsRow
                      label="Storage & downloads"
                      icon={<HardDrive className="w-4 h-4" />}
                      value={storageInfo ? formatBytes(storageInfo.bytes) : '…'}
                      hint={isAndroid ? 'Saved in Download/Playora' : 'Manage downloaded files & storage'}
                      chevron
                      onClick={() => setSettingsView('storage')}
                    />
                    <SettingsRow
                      label="App updates"
                      icon={<RotateCw className="w-4 h-4" />}
                      value={
                        IS_PREVIEW_BUILD
                          ? 'Preview build'
                          : updateInfo?.update_available && updateInfo.latest_version
                            ? `v${updateInfo.latest_version} available`
                            : updateInfo?.latest_version &&
                                updateInfo.latest_version !== currentVersion
                              ? `v${updateInfo.latest_version} out`
                              : updateInfo
                                ? "You're up to date"
                                : `v${currentVersion}`
                      }
                      chevron
                      onClick={() => setSettingsView('updates')}
                    />
                    <SettingsRow
                      label="Update notifications"
                      icon={<Bell className="w-4 h-4" />}
                      hint="Notify when a new release is available"
                      right={
                        <SettingsSwitch
                          checked={updateNotifications}
                          onToggle={() => handleToggleUpdateNotifications(!updateNotifications)}
                          label="Update notifications"
                        />
                      }
                    />
                    <SettingsRow
                      label="Advanced"
                      icon={<Sliders className="w-4 h-4" />}
                      hint={IS_PREVIEW_BUILD ? 'Smooth scrolling, tester previews' : 'Smooth scrolling'}
                      chevron
                      onClick={() => setSettingsView('advanced')}
                    />
                    <SettingsRow
                      label="About Playora"
                      icon={<Info className="w-4 h-4" />}
                      value={`v${currentVersion}`}
                      chevron
                      onClick={() => setSettingsView('about')}
                    />
                  </SettingsSection>
                </>
              ) : (
                <>
                  {settingsView === 'player' && (
                    <>
                      <SettingsSubHeader title="Player" onBack={backFromSettingsView} />

                      {/* Everything player-related in ONE place — no
                          hunting across Settings / Advanced / the player. */}
                      <SettingsSection title="Player">
                        {(isAndroid ? (['builtin'] as const) : (['builtin', 'mpv', 'vlc'] as const)).map(
                          (p) => (
                            <SettingsOptionRow
                              key={p}
                              label={formatPlayerName(p)}
                              hint={
                                isAndroid
                                  ? 'Built-in Android Media3 player'
                                  : p === 'builtin'
                                    ? 'Built-in player — plays inside Playora with customisable controls'
                                    : p === 'mpv'
                                    ? 'MPV player — in-window on X11, separate window otherwise'
                                    : 'External VLC player'
                              }
                              selected={player === p}
                              onSelect={() => persistSettings(p, provider, downloadDir)}
                            />
                          ),
                        )}
                      </SettingsSection>
                      {!isAndroid && (
                        <SettingsNote>
                          Detected:{' '}
                          {detectedPlayers.length > 0
                            ? detectedPlayers.map(formatPlayerName).join(', ')
                            : 'none — install MPV or VLC'}
                          .
                        </SettingsNote>
                      )}

                      {/* Post-1.1.0 cleanup: the Provider picker row
                          is gone from app Settings (the default
                          provider is now auto-chosen only — the
                          per-title Sources pill + auto-switcher
                          below still work). Only the auto-switch
                          toggle stays here. */}
                      <SettingsSection title="Provider switching">
                        <SettingsRow
                          label="Switch provider automatically"
                          info="When the current provider only has a 15-min preview — or nothing at all — try another provider for the same title"
                          right={
                            <SettingsSwitch
                              checked={autoSwitch}
                              onToggle={() =>
                                persistSettings(player, provider, downloadDir, !autoSwitch)
                              }
                              label="Switch provider automatically"
                            />
                          }
                        />
                      </SettingsSection>

                      <SettingsSection title="Audio & captions">
                        <SettingsRow
                          label="Audio language"
                          info="Hindi by default — pick another track in the player and it remembers your choice"
                        />
                        <SettingsRow
                          label="Captions"
                          right={
                            <SettingsSwitch
                              checked={playerPrefs.captions_enabled}
                              onToggle={() =>
                                updatePlayerPrefs({
                                  captions_enabled: !playerPrefs.captions_enabled,
                                })
                              }
                              label="Captions"
                            />
                          }
                        />
                        <SettingsRow
                          label="Subtitle language"
                          hint="Comes with each stream — pick it in the player when a title has more than one"
                        />
                      </SettingsSection>
                    </>
                  )}

                  {/* Post-1.1.0 cleanup: the 'provider', 'speed'
                      and 'quality' drill-in screens were removed
                      with their rows — those options live only in
                      the video player's own settings panel now. */}

                  {settingsView === 'addons' && (() => {
                    const missingPresets = [
                      {
                        id: 'torrentio',
                        label: 'Torrentio',
                        hint: 'Full-length torrent streams.',
                        installed: torrentioAddon !== null,
                      },
                      {
                        id: 'peerflix',
                        label: 'Peerflix',
                        hint: 'Fast torrent backup.',
                        installed: peerflixAddon !== null,
                      },
                    ].filter((p) => !p.installed)
                    return (
                    <>
                      <SettingsSubHeader title="Stream addons" onBack={backFromSettingsView} />
                      {missingPresets.length > 0 && (
                        <SettingsSection title="Available presets">
                          {missingPresets.map((p) => (
                            <div
                              key={p.id}
                              className="min-h-[56px] px-1 py-3 flex items-center justify-between gap-3"
                            >
                              <span className="min-w-0">
                                <span className="block text-sm text-white truncate">
                                  {p.label}
                                </span>
                                <span className="block text-xs text-[#8A8F98] truncate">
                                  {p.hint}
                                </span>
                              </span>
                              <button
                                type="button"
                                onClick={() => void handleToggleAddonPreset(p.id, p.label, null)}
                                className="text-xs font-medium text-white bg-white/10 hover:bg-white/20 px-3 py-1.5 rounded-full transition-colors shrink-0"
                              >
                                Add
                              </button>
                            </div>
                          ))}
                        </SettingsSection>
                      )}
                      <SettingsSection title="Installed addons">
                        {addonsLoading && (
                          <div className="px-1 text-xs text-[#8A8F98]">
                            <PillLoader inline label="Loading…" />
                          </div>
                        )}
                        {!addonsLoading && addons.length === 0 && (
                          <SettingsNote>
                            No addons installed yet — add a preset above to get started.
                          </SettingsNote>
                        )}
                        {addons.map((addon) => (
                          <div
                            key={addon.manifest_url}
                            className="min-h-[56px] px-1 py-3 flex items-center justify-between gap-3"
                          >
                            <span className="min-w-0">
                              <span className="block text-sm text-white truncate">
                                {addon.name}
                                {addon.provides_stream ? '' : ' · no streams'}
                              </span>
                              <span className="block font-mono text-[11px] text-[#8A8F98] truncate">
                                {addon.manifest_url}
                              </span>
                            </span>
                            {!addon.is_core && (
                              <button
                                type="button"
                                onClick={() => void handleRemoveAddon(addon)}
                                className="text-xs text-[#8A8F98] hover:text-rose-300 transition-colors shrink-0"
                              >
                                Remove
                              </button>
                            )}
                          </div>
                        ))}
                      </SettingsSection>
                    </>
                    )
                  })()}

                  {settingsView === 'favorites' && (
                    <>
                      <SettingsSubHeader title="Favorites" onBack={backFromSettingsView} />
                      {favorites.length === 0 ? (
                        <SettingsNote>
                          No favorites yet — tap the heart on any title to save it here.
                        </SettingsNote>
                      ) : (
                        <div className="space-y-1">
                          {favorites.map((f) => (
                            <div
                              key={`${f.provider}:${f.subject_id}`}
                              className="min-h-[56px] px-1 py-2 flex items-center gap-3 rounded-xl hover:bg-white/4 transition-colors"
                            >
                              <button
                                type="button"
                                onClick={() => void openDetail(favoriteToCatalog(f))}
                                className="flex items-center gap-3 min-w-0 flex-1 text-left"
                              >
                                {f.cover_url ? (
                                  <img
                                    src={f.cover_url}
                                    alt=""
                                    loading="lazy"
                                    decoding="async"
                                    className="w-8 h-12 rounded-md object-cover shrink-0"
                                  />
                                ) : (
                                  <span className="w-8 h-12 rounded-md bg-white/6 flex items-center justify-center shrink-0">
                                    <Heart className="w-3.5 h-3.5 text-[#8A8F98]" />
                                  </span>
                                )}
                                <span className="min-w-0">
                                  <span className="block text-sm text-white truncate">
                                    {f.title}
                                  </span>
                                  <span className="block text-xs text-[#8A8F98]">
                                    {f.stype === 2 ? 'Series' : 'Movie'}
                                    {f.release_year ? ` · ${f.release_year}` : ''}
                                  </span>
                                </span>
                              </button>
                              <button
                                type="button"
                                onClick={() => void handleRemoveFavorite(f)}
                                aria-label={`Remove ${f.title} from favorites`}
                                title="Remove from favorites"
                                className="p-2 text-white shrink-0"
                              >
                                <Heart className="w-4 h-4 fill-current" />
                              </button>
                            </div>
                          ))}
                        </div>
                      )}
                    </>
                  )}

                  {settingsView === 'storage' && (
                    <>
                      <SettingsSubHeader title="Storage" onBack={backFromSettingsView} />
                      <SettingsSection title="Storage">
                        <SettingsRow
                          label="Storage used"
                          value={storageInfo ? formatBytes(storageInfo.bytes) : 'Unknown'}
                        />
                        <SettingsRow
                          label="Downloaded files"
                          value={
                            storageInfo
                              ? `${storageInfo.files} ${storageInfo.files === 1 ? 'file' : 'files'}`
                              : 'Unknown'
                          }
                        />
                        <SettingsRow label="Download location" value={isAndroid ? 'Download/Playora' : downloadDir} />
                        <SettingsRow
                          label="Clear cache"
                          value="Not available yet"
                          disabled
                        />
                      </SettingsSection>
                      <SettingsNote>
                        There is no cache-clearing command yet — downloaded movies and
                        series in the folder above are the only storage Playora uses.
                      </SettingsNote>
                    </>
                  )}

                  {settingsView === 'updates' && (
                    <>
                      <SettingsSubHeader title="Updates" onBack={backFromSettingsView} />
                      <AppUpdateCard {...updateCardProps} />
                    </>
                  )}

                  {settingsView === 'tester' && IS_PREVIEW_BUILD && (
                    <>
                      <SettingsSubHeader title="Tester previews" onBack={backFromSettingsView} />
                      <SettingsSection title="Test only">
                        <SettingsNote>
                          Test only features — unstable preview builds, for testing
                          only. These builds come from the muse branch: unfinished,
                          untested, and they can break. Never share this screen —
                          regular users don&apos;t have it.
                        </SettingsNote>
                      </SettingsSection>
                      <SettingsSection title="Update popup">
                        <SettingsRow
                          label="Test update popup"
                          value="Sample only"
                          hint="Shows the update popup with sample data — nothing installs"
                          chevron
                          onClick={() => setTestUpdatePopup(true)}
                        />
                      </SettingsSection>
                      <SettingsSection title="GitHub token">
                        {previewToken && !showTokenInput ? (
                          <>
                            <SettingsRow
                              label="Token saved"
                              value="On this phone only"
                              hint="GitHub needs a token to download preview builds, even though the repo is public"
                            />
                            <div className="flex gap-2 px-1 pt-2">
                              <GlassButton onClick={() => setShowTokenInput(true)}>
                                Replace token
                              </GlassButton>
                              <GlassButton onClick={() => void handleRemovePreviewToken()}>
                                Remove token
                              </GlassButton>
                            </div>
                          </>
                        ) : (
                          <>
                            <div className="px-1 pt-1">
                              <input
                                type="password"
                                value={previewTokenInput}
                                onChange={(e) => setPreviewTokenInput(e.target.value)}
                                placeholder="Paste your GitHub token here"
                                autoCapitalize="off"
                                autoCorrect="off"
                                className="w-full h-11 px-3.5 rounded-[14px] bg-white/6 border border-white/10 text-sm text-white placeholder:text-[#8A8F98] focus:outline-hidden"
                              />
                            </div>
                            <div className="flex gap-2 px-1 pt-2">
                              <GlassButton
                                material="tinted"
                                onClick={() => void handleSavePreviewToken()}
                                disabled={previewTokenSaving || !previewTokenInput.trim()}
                                className="bg-white text-[#08090A] hover:bg-zinc-200"
                              >
                                {previewTokenSaving ? (
                                  <PillLoader />
                                ) : (
                                  'Save token'
                                )}
                              </GlassButton>
                              {previewToken && (
                                <GlassButton
                                  onClick={() => {
                                    setShowTokenInput(false)
                                    setPreviewTokenInput('')
                                  }}
                                >
                                  Cancel
                                </GlassButton>
                              )}
                            </div>
                            <SettingsNote>
                              Create one at github.com → Settings → Developer
                              settings → Personal access tokens → Fine-grained
                              tokens. Pick only this repo
                              (AsifXdroid/Playora-App) and allow Actions:
                              Read. The token stays on this phone only — it is
                              never shared or sent anywhere except GitHub.
                            </SettingsNote>
                            <SettingsRow
                              label="Create a token on GitHub"
                              chevron
                              onClick={() =>
                                void openLink('https://github.com/settings/tokens?type=beta')
                              }
                            />
                          </>
                        )}
                      </SettingsSection>
                      <SettingsSection title="Latest preview">
                        <SettingsRow
                          label="Check for preview"
                          value={
                            previewInfo
                              ? `#${previewInfo.run_number} · ${previewInfo.head_sha}`
                              : 'Not checked yet'
                          }
                          chevron
                          onClick={() => void handleCheckPreview()}
                        />
                        {previewChecking && (
                          <div className="flex items-center gap-2 px-1 pt-2 text-xs text-[#8A8F98]">
                            <PillLoader />
                            Checking GitHub…
                          </div>
                        )}
                        {previewInfo && (
                          <div className="rounded-[16px] bg-white/6 border border-white/10 p-3.5 space-y-2.5 mt-2">
                            <p className="text-xs font-medium text-white min-w-0">
                              Preview #{previewInfo.run_number} · {previewInfo.head_sha}
                              {previewInfo.artifact_size_bytes
                                ? ` · ${formatBytes(previewInfo.artifact_size_bytes)}`
                                : ''}
                            </p>
                            <p className="text-[11px] text-[#8A8F98]">
                              Built{' '}
                              {previewInfo.created_at
                                ? new Date(previewInfo.created_at).toLocaleString()
                                : 'recently'}
                            </p>
                            {previewDownloading && (
                              <div>
                                <div className="flex justify-between font-mono text-[10px] text-[#8A8F98] mb-1">
                                  <span>Downloading…</span>
                                  <span>
                                    {previewProgress >= 0
                                      ? `${Math.round(previewProgress * 100)}%`
                                      : ''}
                                  </span>
                                </div>
                                <div className="h-1 rounded-full bg-white/8 overflow-hidden">
                                  <div
                                    className="h-full bg-white rounded-full transition-all duration-300"
                                    style={{
                                      width: `${Math.max(0, Math.min(1, previewProgress)) * 100}%`,
                                    }}
                                  />
                                </div>
                              </div>
                            )}
                            <div className="flex flex-wrap gap-2">
                              {!downloadedPreviewPath ? (
                                <GlassButton
                                  material="tinted"
                                  onClick={() => void handleDownloadPreview()}
                                  disabled={previewDownloading || !previewInfo.artifact_id}
                                  className="bg-white text-[#08090A] hover:bg-zinc-200"
                                >
                                  {previewDownloading ? (
                                    <PillLoader />
                                  ) : (
                                    <Download className="w-3.5 h-3.5" />
                                  )}
                                  Download preview
                                </GlassButton>
                              ) : (
                                <GlassButton
                                  material="tinted"
                                  onClick={() => void handleInstallPreview()}
                                  disabled={previewInstalling}
                                  className="bg-white text-[#08090A] hover:bg-zinc-200"
                                >
                                  {previewInstalling ? (
                                    <PillLoader />
                                  ) : (
                                    <Download className="w-3.5 h-3.5" />
                                  )}
                                  Install preview
                                </GlassButton>
                              )}
                              {needsInstallPermission && (
                                <GlassButton onClick={() => void handleOpenInstallSettings()}>
                                  Allow installs from Playora
                                </GlassButton>
                              )}
                            </div>
                            <p className="text-[10px] text-[#8A8F98] leading-relaxed">
                              Android opens the system installer — tap Install
                              there. The preview installs over this app and
                              keeps your data.
                            </p>
                          </div>
                        )}
                        {previewError && (
                          <p className="text-[11px] text-amber-300 px-1 pt-2">{previewError}</p>
                        )}
                        {previewStatus && !previewError && (
                          <p className="text-[11px] text-zinc-300 px-1 pt-2">{previewStatus}</p>
                        )}
                      </SettingsSection>
                    </>
                  )}

                  {settingsView === 'advanced' && (
                    <>
                      <SettingsSubHeader title="Advanced" onBack={backFromSettingsView} />
                      {refreshRateSupported && (
                        <>
                          <SettingsSection title="Smooth scrolling">
                            {(
                              [
                                { value: 'auto', label: 'Auto', hint: 'Let the system decide' },
                                { value: '60', label: '60 Hz', hint: 'Cap at 60 Hz' },
                                { value: 'max', label: 'Max', hint: 'Highest the phone allows' },
                              ] as { value: RefreshRateMode; label: string; hint: string }[]
                            ).map((opt) => (
                              <SettingsOptionRow
                                key={opt.value}
                                label={opt.label}
                                hint={opt.hint}
                                selected={refreshRate === opt.value}
                                onSelect={() => void handleSetRefreshRate(opt.value)}
                              />
                            ))}
                          </SettingsSection>
                          <SettingsNote>
                            If this phone can&apos;t do a higher refresh rate, Auto stays
                            selected.
                          </SettingsNote>
                        </>
                      )}
                      <SettingsSection title="Updates">
                        <SettingsRow
                          label="Update channel"
                          value="Stable"
                          onClick={() =>
                            showToast('Only the stable channel is available for now')
                          }
                        />
                      </SettingsSection>
                      {/* Tester previews: preview builds ONLY (build-time gate
                          — IS_PREVIEW_BUILD). Release installs never see this
                          section. The disclaimer is part of the row, not fine
                          print: these builds are unfinished and can break. */}
                      {IS_PREVIEW_BUILD && (
                        <SettingsSection title="Tester previews">
                          <SettingsRow
                            label="Tester previews"
                            value={previewInfo ? `#${previewInfo.run_number}` : 'Check for builds'}
                            hint="Test only features — unstable preview builds, for testing only"
                            chevron
                            onClick={() => setSettingsView('tester')}
                          />
                          <SettingsNote>
                            Test only features — preview builds from the muse branch are
                            unfinished and can break. Only install them on this test phone.
                          </SettingsNote>
                        </SettingsSection>
                      )}

                      <SettingsSection title="Torrents">
                        <SettingsNote>
                          Torrents play inside Playora. Small files (up to 5 GB)
                          can stream over mobile data; big files need Wi-Fi and
                          open in a torrent app on mobile data instead.
                        </SettingsNote>
                      </SettingsSection>
                    </>
                  )}

                  {/* Post-1.1.0 cleanup: the 'subtitles' drill-in
                      screen was removed with its Caption appearance
                      row — caption style/size live only in the video
                      player's own settings panel now. */}

                  {settingsView === 'about' && (
                    <>
                      <SettingsSubHeader title="About" onBack={backFromSettingsView} />
                      <SettingsSection title="About">
                        <SettingsRow label="Version" value={`v${currentVersion}`} />
                        <SettingsRow
                          label="Open source"
                          value="GitHub"
                          chevron
                          onClick={() => void openLink('https://github.com/AsifXdroid/Playora-App')}
                        />
                        <SettingsRow
                          label="Help & feedback"
                          chevron
                          onClick={() =>
                            void openLink('https://github.com/AsifXdroid/Playora-App/issues')
                          }
                        />
                        <SettingsRow
                          label="Licences"
                          value="Open source"
                          chevron
                          onClick={() => setSettingsView('licences')}
                        />
                      </SettingsSection>
                      <SettingsSection title="Privacy">
                        <SettingsNote>
                          No account, no tracking. Settings, history and favorites stay
                          on this device.
                        </SettingsNote>
                      </SettingsSection>
                      <SettingsSection title="Sources & subtitles">
                        <SettingsNote>
                          Sources: MovieBox, 4KHDHub, Dramachi and Stremio addons such as
                          Torrentio. Streams marked Preview play the first ~15 minutes
                          only. Subtitles come with each stream when the provider has
                          them; on providers other than MovieBox they may be unavailable.
                        </SettingsNote>
                      </SettingsSection>
                    </>
                  )}

                  {settingsView === 'licences' && (
                    <>
                      <SettingsSubHeader title="Licences" onBack={backFromSettingsView} />
                      <SettingsSection title="Torrent streaming">
                        <SettingsNote>
                          In-app torrent streaming uses rqbit (librqbit 9.1.0) by Igor
                          Katson, under the Apache License 2.0 (full text below).
                        </SettingsNote>
                      </SettingsSection>
                      <SettingsSection title="Desktop player">
                        <SettingsNote>
                          The Linux and Windows apps bundle the mpv media
                          player (mpv.io) as a separate program, controlled
                          by Playora. mpv is licensed under the GNU General
                          Public License v2 or later (with parts under the
                          LGPL v2.1 or later); its bundled FFmpeg libraries
                          are under the LGPL v2.1 or later (some builds GPL
                          v3). Source code: github.com/mpv-player/mpv and
                          ffmpeg.org — a written offer for the corresponding
                          source of the bundled binaries is available from
                          the Playora project page. The Android app does
                          not include mpv.
                        </SettingsNote>
                      </SettingsSection>
                      <SettingsSection title="Audio decoding">
                        <SettingsNote>
                          Sound formats many phones cannot decode in hardware (DTS,
                          AC-3, E-AC-3, TrueHD) are decoded by the FFmpeg audio
                          decoder for Media3, prebuilt by the Jellyfin project
                          (org.jellyfin.media3:media3-ffmpeg-decoder). FFmpeg is
                          licensed under the LGPL v2.1 or later; the Jellyfin
                          Media3 decoder artifact is distributed under the GPL
                          v3.0. Source: github.com/jellyfin/jellyfin-androidx-media3
                          and ffmpeg.org.
                        </SettingsNote>
                      </SettingsSection>
                      <pre className="mt-2 max-h-[60vh] overflow-y-auto whitespace-pre-wrap wrap-break-word rounded-xl bg-white/4 border border-white/8 p-3 text-[10px] leading-relaxed text-[#8A8F98]">
                        {apacheLicenseText}
                      </pre>
                    </>
                  )}
                </>
              )}
            </motion.div>
          )}
        </AnimatePresence>
      </main>

      {/* Slide-Over Apple Liquid Glass Source & Subtitle Drawer */}
      <AnimatePresence>
        {drawerOpen && selectedCatalog && (
          <>
            <motion.div
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              onClick={() => setDrawerOpen(false)}
              className="fixed inset-0 z-30 bg-black/55"
            />
            <motion.div
              initial={{ opacity: 0, y: 24, scale: 0.96 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 24, scale: 0.96 }}
              transition={SPRING_SOFT}
              // Definite height on mobile (h-[70vh], not max-h): with a
              // content-driven height the flex/overflow chain below never
              // gets a bound, the scroll area overshoots, and rows below
              // the cut are unreachable (the "stuck" quality list).
              className="fixed inset-x-3 bottom-20 top-auto h-[70vh] sm:inset-y-4 sm:right-4 sm:left-auto sm:w-80 sm:h-auto z-40"
            >
              <GlassCard className="h-full p-5 flex flex-col rounded-[30px]">
                <div className="flex flex-col h-full min-h-0">
                  <div className="flex items-center justify-between pb-3 border-b border-white/8">
                    <span className="text-xs font-medium text-white">Sources & Subtitles</span>
                    <button
                      onClick={() => setDrawerOpen(false)}
                      className="text-[#8A8F98] hover:text-white transition-colors"
                    >
                      <X className="w-4 h-4" />
                    </button>
                  </div>

                  {/* Landed switch, in plain words — the drawer states
                      where playback moved from, not just where it is. */}
                  {switchedFrom && (
                    <p className="pt-3 text-xs text-[#8A8F98]">
                      Switched from {providerLabel(switchedFrom)} — playing from{' '}
                      {providerLabel(servedBy)} instead.
                    </p>
                  )}

                  <div className="flex-1 min-h-0 overflow-y-auto py-4 space-y-5">
                    <div>
                      <p className="font-mono text-[10px] uppercase tracking-wider text-[#8A8F98] mb-2">
                        Sources
                      </p>
                      <AllSourcesCompare
                        currentProvider={servedBy}
                        currentReleases={releases}
                        currentDetails={details}
                        candidates={providerOptions}
                        selectedRelease={selectedRelease}
                        pinnedProvider={pinnedProvider}
                        loading={drawerAltLoading}
                        onPickCurrent={setSelectedRelease}
                        onPickCandidate={handlePickCandidateRelease}
                        onTogglePin={(cand) => void handleTogglePin(cand)}
                      />
                    </div>

                    <div>
                      <p className="font-mono text-[10px] uppercase tracking-wider text-[#8A8F98] mb-2 flex items-center gap-1.5">
                        <Subtitles className="w-3 h-3" /> Subtitles ({subtitles.length})
                      </p>
                      <div className="space-y-1">
                        <button
                          onClick={() => setSelectedSubtitle(null)}
                          className={`w-full text-left px-3 py-2 rounded-[12px] text-xs flex items-center justify-between transition-colors ${
                            selectedSubtitle === null
                              ? 'bg-white/12 text-white'
                              : 'text-[#8A8F98] hover:bg-white/5 hover:text-white'
                          }`}
                        >
                          <span>Off</span>
                          {selectedSubtitle === null && <Check className="w-3.5 h-3.5 text-white" />}
                        </button>
                        {subtitles.map((sub) => (
                          <button
                            key={sub.url}
                            onClick={() => {
                              setSelectedSubtitle(sub)
                              // Remember this subtitle's language, so
                              // the next title opens with the same
                              // language instead of the first subtitle.
                              updatePlayerPrefs({
                                caption_language: normalizeSubtitleLang(sub.name),
                              })
                            }}
                            className={`w-full text-left px-3 py-2 rounded-[12px] text-xs flex items-center justify-between transition-colors ${
                              selectedSubtitle?.url === sub.url
                                ? 'bg-white/12 text-white'
                                : 'text-[#8A8F98] hover:bg-white/5 hover:text-white'
                            }`}
                          >
                            <span className="truncate">{sub.name}</span>
                            {selectedSubtitle?.url === sub.url && (
                              <Check className="w-3.5 h-3.5 text-white shrink-0" />
                            )}
                          </button>
                        ))}
                      </div>
                      {/* Switched titles get no subtitles in v1 — disclosed, not hidden. */}
                      {servedBy !== 'moviebox' && (
                        <p className="text-[11px] text-[#8A8F98] mt-2">
                          Subtitles unavailable on {providerLabel(servedBy)}.
                        </p>
                      )}
                    </div>
                  </div>
                </div>
              </GlassCard>
            </motion.div>
          </>
        )}

        {/* Episodes popup: same sheet style as the source picker
            (backdrop + glass card, h-[70vh] on mobile). Seasons on
            top, episodes of the current season below; the current
            episode is marked, and picking one selects it exactly
            as the old inline grid did — then the sheet closes. */}
        {episodesOpen && selectedCatalog && (
          <>
            <motion.div
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              onClick={() => setEpisodesOpen(false)}
              className="fixed inset-0 z-30 bg-black/55"
            />
            <motion.div
              initial={{ opacity: 0, y: 24, scale: 0.96 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 24, scale: 0.96 }}
              transition={SPRING_SOFT}
              className="fixed inset-x-3 bottom-20 top-auto h-[70vh] sm:inset-y-4 sm:right-4 sm:left-auto sm:w-80 sm:h-auto z-40"
            >
              <GlassCard className="h-full p-5 flex flex-col rounded-[30px]">
                <div className="flex flex-col h-full min-h-0">
                  <div className="flex items-center justify-between pb-3 border-b border-white/8">
                    <span className="text-xs font-medium text-white">Episodes</span>
                    <button
                      onClick={() => setEpisodesOpen(false)}
                      aria-label="Close episodes"
                      className="text-[#8A8F98] hover:text-white transition-colors"
                    >
                      <X className="w-4 h-4" />
                    </button>
                  </div>

                  <div className="flex-1 min-h-0 overflow-y-auto py-4 space-y-5">
                    <div>
                      <p className="font-mono text-[10px] uppercase tracking-wider text-[#8A8F98] mb-2">
                        Season
                      </p>
                      <div className="flex flex-wrap gap-1.5 min-w-0 max-w-full">
                        {activeSeasons.map((s) => (
                          <button
                            key={s.number}
                            onClick={() =>
                              handleEpisodeSelect(s.number, s.episodes[0]?.number ?? 1)
                            }
                            className={`px-3 py-1 rounded-full text-xs font-mono transition-colors ${
                              selectedSeason === s.number
                                ? 'bg-white text-[#08090A] font-medium'
                                : 'bg-white/6 text-[#8A8F98] hover:text-white'
                            }`}
                          >
                            S{String(s.number).padStart(2, '0')}
                          </button>
                        ))}
                      </div>
                    </div>

                    {currentSeasonObj && (
                      <div>
                        <p className="font-mono text-[10px] uppercase tracking-wider text-[#8A8F98] mb-2">
                          S{String(currentSeasonObj.number).padStart(2, '0')} ·{' '}
                          {currentSeasonObj.episodes.length} episodes
                        </p>
                        <div className="flex flex-wrap gap-1.5 min-w-0 max-w-full">
                          {currentSeasonObj.episodes.map((ep) => {
                            const isCurrent =
                              selectedSeason === currentSeasonObj.number &&
                              selectedEpisode === ep.number
                            return (
                              <button
                                key={ep.number}
                                onClick={() => {
                                  handleEpisodeSelect(currentSeasonObj.number, ep.number)
                                  setEpisodesOpen(false)
                                }}
                                title={ep.title ?? `Episode ${ep.number}`}
                                className={`px-2.5 py-1 rounded-[10px] text-[11px] font-mono transition-colors inline-flex items-center gap-1 ${
                                  isCurrent
                                    ? 'bg-white/20 text-white border border-white/[0.28]'
                                    : 'bg-white/4 text-[#8A8F98] hover:text-white border border-transparent'
                                }`}
                              >
                                E{String(ep.number).padStart(2, '0')}
                              </button>
                            )
                          })}
                        </div>
                      </div>
                    )}
                  </div>
                </div>
              </GlassCard>
            </motion.div>
          </>
        )}
      </AnimatePresence>

      {/* Kit toasts: one host, top centre — a phone-notification
          banner that slides down from the top, clear of the status
          bar and the page header, and never covers the bottom of
          the screen. showToast() feeds it. */}
      <SileoToaster />

      {/* Slide-to-download flight (item 2): the download icon rises
          from the slide's end, flies to the Downloads nav icon and lands
          there — the toast pops only once it has landed. */}
      <AnimatePresence>
        {flyIcon && (
          <motion.div
            key={flyIcon.key}
            className="fixed left-0 top-0 z-[90] pointer-events-none"
            initial={{ x: flyIcon.x - 22, y: flyIcon.y - 22, scale: 1, opacity: 1 }}
            animate={{
              x: [flyIcon.x - 22, flyIcon.x - 22, flyIcon.tx - 22, flyIcon.tx - 22],
              y: [flyIcon.y - 22, flyIcon.y - 110, flyIcon.ty - 22, flyIcon.ty - 22],
              scale: [1, 1.15, 0.9, 1.05],
            }}
            transition={{ duration: 0.9, times: [0, 0.25, 0.85, 1], ease: 'easeInOut' }}
            onAnimationComplete={() => {
              const toast = flyIcon.toast
              setFlyIcon(null)
              showToast(toast)
            }}
          >
            <span className="w-11 h-11 rounded-full bg-white text-[#08090A] flex items-center justify-center shadow-2xl">
              <Download className="w-5 h-5" />
            </span>
          </motion.div>
        )}
      </AnimatePresence>

      {showUpdatePopup && updateInfo && (
        <UpdateNotificationPopup
          currentVersion={currentVersion}
          info={updateInfo}
          downloading={updateDownloading}
          downloadProgress={updateProgress}
          installing={updateInstalling}
          needsInstallPermission={needsInstallPermission}
          onIgnore={handleDismissUpdate}
          onUpdate={() => void handlePopupUpdate()}
          onOpenInstallSettings={() => void handleOpenInstallSettings()}
        />
      )}

      {/* Preview-only test render of the update popup (sample data,
          clearly marked TEST). Ignore dismisses; Update never installs. */}
      {IS_PREVIEW_BUILD && testUpdatePopup && (
        <UpdateNotificationPopup
          testMode
          currentVersion={currentVersion}
          info={{
            current_version: currentVersion,
            latest_version: '9.9.9',
            tag: 'test',
            notes: [
              '- TEST popup — sample only, not a real release',
              '- Playora loading',
              '- Download options sheet',
              '- History as video cards',
            ].join('\n'),
            apk_url: null,
            apk_size: null,
            update_available: true,
            throttled: false,
            checked_at: 0,
          }}
          downloading={false}
          downloadProgress={0}
          installing={false}
          needsInstallPermission={false}
          onIgnore={() => setTestUpdatePopup(false)}
          onUpdate={() => {
            setTestUpdatePopup(false)
            showToast('Test only — no install')
          }}
          onOpenInstallSettings={() => {}}
        />
      )}

      {/* Torrent start: clean countdown page (user design
          2026-12-12). Big 15 → 0, no progress bar, no peer/network
          numbers. Ready sooner = plays at once; countdown over =
          sorry page with Try again. */}
      <AnimatePresence>
        {((torrentStarting && !torrentBackground) || torrentStartFailed) && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.18 }}
            className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 px-6"
            onClick={() => {
              // Backdrop tap closes the plate; buffering continues
              // in the background behind the mini pill.
              if (!torrentStartFailed) setTorrentBackgroundBoth(true)
              else cancelTorrentStart()
            }}
          >
            <motion.div
              initial={{ opacity: 0, y: 14, scale: 0.97 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 10, scale: 0.97 }}
              transition={SPRING_SNAPPY}
              className="w-full max-w-[300px]"
              onClick={(e) => e.stopPropagation()}
            >
              <GlassCard className="w-full rounded-[24px] px-5 py-5 text-center">
              {torrentStartFailed || torrentWaitExpired ? (
                <>
                  <p className="text-sm font-medium text-white leading-relaxed">
                    {torrentStartFailed
                      ? "Couldn't start this torrent."
                      : 'No active peers found yet.'}
                  </p>
                  <p className="mt-1 text-xs text-[#8A8F98]">
                    {torrentStartFailed
                      ? 'Try again or pick another source.'
                      : 'This torrent may have few seeders, or trackers are slow.'}
                  </p>
                  {torrentWaitExpired && !torrentStartFailed && (
                    <GlassButton
                      size="lg"
                      material="tinted"
                      onClick={() => {
                        setTorrentWaitExpired(false)
                        setTorrentCountdownRound((r) => r + 1)
                      }}
                      className="mt-4 w-full bg-white text-[#08090A] hover:bg-zinc-200"
                    >
                      Keep waiting
                    </GlassButton>
                  )}
                  <button
                    onClick={() => {
                      setTorrentStartFailed(false)
                      setTorrentWaitExpired(false)
                      cancelTorrentStart()
                      window.setTimeout(() => torrentRetryRef.current?.(), 600)
                    }}
                    className="mt-2.5 w-full h-11 rounded-full border border-white/[0.14] text-sm text-white hover:bg-white/6 active:scale-[0.98] transition"
                  >
                    Try again
                  </button>
                  {torrentNextSource && (
                    <button
                      onClick={() => {
                        setTorrentStartFailed(false)
                        setTorrentWaitExpired(false)
                        cancelTorrentStart()
                        torrentTryAnotherRef.current?.()
                      }}
                      className="mt-2.5 w-full h-11 rounded-full border border-white/[0.14] text-sm text-white hover:bg-white/6 active:scale-[0.98] transition"
                    >
                      Try another source · {torrentNextSource}
                    </button>
                  )}
                  <button
                    onClick={() => {
                      setTorrentStartFailed(false)
                      cancelTorrentStart()
                    }}
                    className="mt-2 w-full h-9 rounded-full text-xs text-[#8A8F98] hover:text-white transition-colors"
                  >
                    Cancel torrent
                  </button>
                </>
              ) : (
                <>
                  <TorrentModalProgress formatBytes={formatBytes} />
                  <GlassButton
                    size="lg"
                    material="tinted"
                    onClick={() => setTorrentBackgroundBoth(true)}
                    className="mt-4 w-full bg-white text-[#08090A] hover:bg-zinc-200"
                  >
                    Browse while waiting
                  </GlassButton>
                  <button
                    onClick={cancelTorrentStart}
                    className="mt-2 w-full h-9 rounded-full text-sm text-[#8A8F98] hover:text-white transition-colors"
                  >
                    Cancel
                  </button>
                </>
              )}
              </GlassCard>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Background buffering: floating glass circle (play + spinning
          ring) while buffering; expands into a "Ready to play" pill
          when the stream is ready. Tap while buffering reopens the
          countdown plate (Cancel/Stop live there); tap when ready
          plays instantly. */}
      <AnimatePresence>
        {torrentBackground && torrentStarting && (
          <motion.div
            key="torrent-float"
            initial={{ opacity: 0, y: 16, scale: 0.9 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 12, scale: 0.92 }}
            transition={SPRING_SOFT}
            className="fixed right-4 bottom-24 sm:right-6 sm:bottom-6 z-40"
          >
            {torrentReady && (
              <motion.span
                aria-hidden
                initial={{ opacity: 0 }}
                animate={{ opacity: [0.55, 0.95, 0.55], scale: [1, 1.05, 1] }}
                transition={{ duration: 1.8, repeat: Infinity, ease: 'easeInOut' }}
                className="absolute -inset-1.5 rounded-full bg-white/25 blur-md pointer-events-none"
              />
            )}
            <GlassButton
              size="lg"
              onClick={() => {
                if (torrentReady) {
                  torrentPlayGateRef.current?.()
                } else {
                  setTorrentBackgroundBoth(false)
                }
              }}
              title={
                torrentReady
                  ? `Ready to play${torrentTitle ? ` · ${torrentTitle}` : ''}`
                  : `Buffering${torrentTitle ? ` · ${torrentTitle}` : ''} — tap for options`
              }
              aria-label={
                torrentReady
                  ? `Ready to play${torrentTitle ? ` ${torrentTitle}` : ''}`
                  : 'Buffering in background — tap for options'
              }
              className="relative !h-[60px] !min-w-[60px] max-w-[calc(100vw-2rem)] !rounded-full shadow-2xl !pl-2 !pr-5"
            >
              {/* Buffering ring around the circle. */}
              <AnimatePresence initial={false}>
                {!torrentReady && (
                  <motion.svg
                    key="buffer-ring"
                    aria-hidden
                    viewBox="0 0 60 60"
                    initial={{ opacity: 0 }}
                    animate={{ opacity: 1 }}
                    exit={{ opacity: 0 }}
                    transition={{ duration: 0.25 }}
                    className="absolute inset-0 w-[60px] h-[60px] animate-spin [animation-duration:1.4s] pointer-events-none"
                  >
                    <circle
                      cx="30"
                      cy="30"
                      r="27"
                      fill="none"
                      stroke="rgba(255,255,255,0.12)"
                      strokeWidth="2.5"
                    />
                    <circle
                      cx="30"
                      cy="30"
                      r="27"
                      fill="none"
                      stroke="rgba(255,255,255,0.85)"
                      strokeWidth="2.5"
                      strokeLinecap="round"
                      strokeDasharray="42 128"
                    />
                  </motion.svg>
                )}
              </AnimatePresence>
              <span
                className={`relative z-10 w-11 h-11 rounded-full flex items-center justify-center shrink-0 transition-colors duration-300 ${
                  torrentReady
                    ? 'bg-white text-[#08090A] shadow-[0_6px_20px_rgba(255,255,255,0.45)]'
                    : 'text-white'
                }`}
              >
                <Play className="w-5 h-5 fill-current ml-0.5" />
              </span>
              <TorrentPillProgress
                torrentReady={torrentReady}
                torrentTitle={torrentTitle}
                formatBytes={formatBytes}
              />
            </GlassButton>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Bug 4: no torrent app — one-tap install instead of a dead end. */}
      <AnimatePresence>
        {magnetNoApp && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.18 }}
            className="fixed inset-0 z-50 flex items-end sm:items-center justify-center bg-black/60 px-4 pb-8"
            onClick={() => setMagnetNoApp(false)}
          >
            <motion.div
              initial={{ opacity: 0, y: 16, scale: 0.97 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 12, scale: 0.97 }}
              transition={SPRING_SNAPPY}
              className="w-full max-w-sm rounded-[22px] bg-[#141518] border border-white/10 p-5 space-y-3 shadow-2xl"
              onClick={(e) => e.stopPropagation()}
            >
              <p className="text-sm font-medium text-white">No torrent app installed</p>
              <p className="text-xs text-[#8A8F98] leading-relaxed">
                Torrent streams need a torrent app on this phone. LibreTorrent is
                free with no ads — one tap installs it from Google Play.
              </p>
              <div className="flex flex-col gap-2 pt-1">
                <GlassButton
                  material="tinted"
                  onClick={async () => {
                    setMagnetNoApp(false)
                    try {
                      await openExternalUrl(
                        'https://play.google.com/store/apps/details?id=org.proniny.libretorrent',
                      )
                    } catch (e) {
                      showToast(String(e))
                    }
                  }}
                  className="bg-white text-[#08090A]"
                >
                  Get LibreTorrent (free)
                </GlassButton>
                <button
                  onClick={() => setMagnetNoApp(false)}
                  className="h-9 rounded-full text-xs text-[#8A8F98] hover:text-white transition-colors"
                >
                  Not now
                </button>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>


      {/* Download options: nothing starts until the user picks
          provider / quality / language / size / captions here and
          slides to download. On a series the episodes to download
          are ticked in this same sheet (default: current episode
          only). Blocked sources are folded and disabled with their
          reason — never selectable. */}
      <AnimatePresence>
        {downloadSheetOpen && details && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.18 }}
            className="fixed inset-0 z-50 flex items-end sm:items-center justify-center bg-black/60 px-3 pb-3 sm:px-4 sm:pb-8"
            onClick={() => {
              // Closing mid-batch stops adding more episodes; ones
              // already queued keep downloading.
              batchCancelRef.current = true
              setDownloadSheetOpen(false)
            }}
          >
            <motion.div
              {...MODAL_TRANSITION}
              className="w-full max-w-md"
              onClick={(e) => e.stopPropagation()}
              role="dialog"
              aria-label="Download options"
            >
              <GlassCard className="w-full max-h-[86dvh] rounded-[26px] flex flex-col">
              <div className="px-5 pt-5 pb-3 flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <p className="text-base font-semibold text-white">
                    {sheetEpCount > 1 ? `Download ${sheetEpCount} episodes` : 'Download'}
                  </p>
                  <p className="text-xs text-[#8A8F98] truncate mt-0.5">
                    {details.title}
                    {downloadEpCount > 1
                      ? ' · quality and language below are used for each episode'
                      : downloadEpCount === 1
                        ? ` · S${downloadEps[0].season} E${downloadEps[0].episode}`
                        : details.seasons.length > 0
                          ? ` · S${selectedSeason} E${selectedEpisode}`
                          : ''}
                  </p>
                </div>
                <button
                  onClick={() => {
                    batchCancelRef.current = true
                    setDownloadSheetOpen(false)
                  }}
                  aria-label="Close download options"
                  className="w-8 h-8 rounded-full bg-white/6 border border-white/10 flex items-center justify-center text-zinc-300 hover:text-white shrink-0"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>

              {downloadLanguages.length > 0 && (
                <div className="px-5 pb-3 flex flex-nowrap gap-1.5 overflow-x-auto">
                  {[null, ...downloadLanguages].map((lang) => (
                    <button
                      key={lang ?? 'any'}
                      onClick={() => {
                        setDownloadLang(lang)
                        const pool = lang
                          ? downloadableOptions.filter((o) => o.rel.language === lang)
                          : downloadableOptions
                        if (pool.length > 0 && !pool.some((o) => o.key === downloadPick?.key)) {
                          const best = pool[0]
                          setDownloadPick({ key: best.key, cand: best.cand, rel: best.rel })
                        }
                      }}
                      className={`h-8 px-3.5 rounded-full text-xs font-medium whitespace-nowrap shrink-0 transition-colors ${
                        downloadLang === lang
                          ? 'bg-white text-[#08090A]'
                          : 'bg-white/6 border border-white/10 text-zinc-300 hover:bg-white/10'
                      }`}
                    >
                      {lang ?? 'Any language'}
                    </button>
                  ))}
                </div>
              )}

              <div
                className={`px-3 pb-2 overflow-y-auto min-h-0 ${batchProgress ? 'pointer-events-none opacity-60' : ''}`}
              >
                {downloadableOptions.length === 0 ? (
                  <p className="px-2 py-4 text-sm text-zinc-200 leading-relaxed">
                    {downloadIsBatch
                      ? 'No downloadable source for the current episode. Each selected episode will be checked on its own — episodes with no downloadable source will be skipped.'
                      : showEpisodePicker
                        ? 'No downloadable source for this episode. Tick other episodes below — each will be checked on its own, and ones with no downloadable source will be skipped.'
                        : `Download not available for this title right now.${
                            blockedOptions.length > 0
                              ? ' The sources found can only be streamed — see why below.'
                              : ' No sources were found yet.'
                          }`}
                  </p>
                ) : (
                  (() => {
                    const filtered = downloadLang
                      ? downloadableOptions.filter((o) => o.rel.language === downloadLang)
                      : downloadableOptions
                    // Best suggestion always on top, clearly marked;
                    // everything else folded behind one clean toggle.
                    const bestOpt = filtered[0] ?? null
                    const otherOpts = filtered.slice(1)
                    const pickedOther = otherOpts.find(
                      (o) => o.key === downloadPick?.key,
                    )
                    const visibleOthers = downloadShowAll
                      ? otherOpts
                      : pickedOther
                        ? [pickedOther]
                        : []
                    const row = (o: (typeof filtered)[number], isBest: boolean) => {
                      const active = downloadPick?.key === o.key
                      return (
                        <button
                          key={o.key}
                          onClick={() =>
                            setDownloadPick({ key: o.key, cand: o.cand, rel: o.rel })
                          }
                          aria-pressed={active}
                          className={`w-full text-left p-3.5 rounded-[16px] border transition-colors flex items-start gap-3 min-w-0 ${
                            active
                              ? 'bg-white/12 border-white/50 shadow-[0_0_0_1px_rgba(255,255,255,0.35),0_0_18px_rgba(255,255,255,0.15)]'
                              : 'bg-white/3 border-white/[0.07] hover:bg-white/6'
                          }`}
                        >
                          <span
                            className={`mt-0.5 w-5 h-5 rounded-full flex items-center justify-center shrink-0 border ${
                              active
                                ? 'bg-white border-white'
                                : 'border-white/25'
                            }`}
                          >
                            {active && <Check className="w-3.5 h-3.5 text-black" />}
                          </span>
                          {/* One field per line — provider, quality/size,
                              audio, captions never share a crowded line. */}
                          <span className="min-w-0 flex-1">
                            <span className="flex items-center gap-2 min-w-0">
                              <span className="text-sm font-bold text-white truncate min-w-0">
                                {providerLabel(o.provider)}
                              </span>
                              {isBest && (
                                <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-white text-black font-semibold shrink-0">
                                  Best
                                </span>
                              )}
                            </span>
                            <span className="block text-xs text-zinc-200 truncate mt-1">
                              {o.rel.quality ?? 'Auto'}
                              {' · '}
                              {o.rel.size_bytes
                                ? formatBytes(o.rel.size_bytes)
                                : 'Size unknown'}
                              {isTorrentRelease(o.rel) ? ' · Torrent' : ''}
                              {o.rel.seeders !== null && o.rel.seeders !== undefined
                                ? o.rel.seeders === 0
                                  ? ' · 0 seeds — may not start'
                                  : ` · ${o.rel.seeders} seeds`
                                : ''}
                            </span>
                            <span className="block text-[11px] text-[#8A8F98] truncate mt-0.5">
                              Audio: {o.rel.language ?? 'unknown'}
                            </span>
                            <span className="block text-[11px] text-[#8A8F98] truncate mt-0.5">
                              Captions:{' '}
                              {o.captions === null
                                ? 'unknown'
                                : o.captions.length > 0
                                  ? o.captions.join(', ')
                                  : 'none'}
                            </span>
                          </span>
                        </button>
                      )
                    }
                    return (
                      <div className="space-y-1.5">
                        {bestOpt && row(bestOpt, true)}
                        {otherOpts.length > 0 && (
                          <button
                            onClick={() => setDownloadShowAll((v) => !v)}
                            aria-expanded={downloadShowAll}
                            className="w-full text-left px-3 py-2.5 rounded-[14px] text-xs text-[#8A8F98] hover:text-white hover:bg-white/4 transition-colors flex items-center justify-between gap-2 min-w-0"
                          >
                            <span className="truncate">
                              {downloadShowAll
                                ? 'Hide other options'
                                : `Other options (${otherOpts.length})`}
                            </span>
                            <ChevronDown
                              className={`w-3.5 h-3.5 shrink-0 transition-transform ${downloadShowAll ? 'rotate-180' : ''}`}
                            />
                          </button>
                        )}
                        {visibleOthers.map((o) => row(o, false))}
                      </div>
                    )
                  })()
                )}

                {drawerAltLoading && (
                  <p className="px-2 py-2 text-[11px] text-[#8A8F98]">
                    Checking other sources…
                  </p>
                )}

                {/* Episodes to download, ticked in this same sheet
                    (user, 2026-12-17 evening — inside the download
                    menu, not outside it). Default tick is the
                    current episode only. The chip grid caps its own
                    height and scrolls, so the slide below stays
                    pinned and reachable however many episodes the
                    season has. Browsing seasons here never changes
                    the playing episode. */}
                {showEpisodePicker && (
                  <div className="mt-4 px-2">
                    <div className="flex items-center justify-between gap-2 mb-2">
                      <p className="font-mono text-[10px] uppercase tracking-wider text-[#8A8F98]">
                        Episodes
                      </p>
                      <span className="text-[11px] text-[#8A8F98]">
                        {downloadEpCount} selected
                      </span>
                    </div>
                    {activeSeasons.length > 1 && (
                      <div className="flex flex-wrap gap-1.5 min-w-0 max-w-full mb-2.5">
                        {activeSeasons.map((s) => {
                          const tickedInSeason = s.episodes.filter((ep) =>
                            downloadEpisodeSelection.has(`${s.number}:${ep.number}`),
                          ).length
                          return (
                            <button
                              key={s.number}
                              onClick={() => setSelectSeason(s.number)}
                              className={`px-3 py-1 rounded-full text-xs font-mono transition-colors ${
                                downloadSeasonObj?.number === s.number
                                  ? 'bg-white text-[#08090A] font-medium'
                                  : 'bg-white/6 text-[#8A8F98] hover:text-white'
                              }`}
                            >
                              S{String(s.number).padStart(2, '0')}
                              {tickedInSeason > 0 ? ` · ${tickedInSeason}✓` : ''}
                            </button>
                          )
                        })}
                      </div>
                    )}
                    {downloadSeasonObj && (
                      <>
                        <p className="font-mono text-[10px] uppercase tracking-wider text-[#8A8F98] mb-2">
                          S{String(downloadSeasonObj.number).padStart(2, '0')} ·{' '}
                          {downloadSeasonObj.episodes.length} episodes
                        </p>
                        <div className="flex flex-wrap gap-1.5 min-w-0 max-w-full max-h-36 overflow-y-auto pr-0.5">
                          {downloadSeasonObj.episodes.map((ep) => {
                            const key = `${downloadSeasonObj.number}:${ep.number}`
                            const ticked = downloadEpisodeSelection.has(key)
                            const isCurrent =
                              selectedSeason === downloadSeasonObj.number &&
                              selectedEpisode === ep.number
                            return (
                              <button
                                key={ep.number}
                                onClick={() =>
                                  setDownloadEpisodeSelection((prev) => {
                                    const next = new Set(prev)
                                    if (next.has(key)) next.delete(key)
                                    else next.add(key)
                                    return next
                                  })
                                }
                                aria-pressed={ticked}
                                title={ep.title ?? `Episode ${ep.number}`}
                                className={`px-2.5 py-1 rounded-[10px] text-[11px] font-mono transition-colors inline-flex items-center gap-1 ${
                                  ticked
                                    ? 'bg-white text-[#08090A] font-semibold border border-white'
                                    : isCurrent
                                      ? 'bg-white/20 text-white border border-white/[0.28]'
                                      : 'bg-white/4 text-[#8A8F98] hover:text-white border border-transparent'
                                }`}
                              >
                                {ticked && <Check className="w-3 h-3 shrink-0" />}
                                E{String(ep.number).padStart(2, '0')}
                              </button>
                            )
                          })}
                        </div>
                      </>
                    )}
                    <div className="flex flex-wrap items-center gap-1.5 mt-2.5">
                      <button
                        onClick={() => {
                          if (!downloadSeasonObj) return
                          setDownloadEpisodeSelection((prev) => {
                            const next = new Set(prev)
                            for (const ep of downloadSeasonObj.episodes) {
                              next.add(`${downloadSeasonObj.number}:${ep.number}`)
                            }
                            return next
                          })
                        }}
                        className="h-8 px-3 rounded-full bg-white/6 border border-white/10 text-[11px] text-zinc-200 hover:bg-white/10 transition-colors"
                      >
                        Select season
                      </button>
                      {activeSeasons.length > 1 && (
                        <button
                          onClick={() =>
                            setDownloadEpisodeSelection(
                              new Set(
                                activeSeasons.flatMap((s) =>
                                  s.episodes.map((ep) => `${s.number}:${ep.number}`),
                                ),
                              ),
                            )
                          }
                          className="h-8 px-3 rounded-full bg-white/6 border border-white/10 text-[11px] text-zinc-200 hover:bg-white/10 transition-colors"
                        >
                          Select all seasons
                        </button>
                      )}
                      <button
                        onClick={() => setDownloadEpisodeSelection(new Set())}
                        disabled={downloadEpCount === 0}
                        className="h-8 px-3 rounded-full bg-white/6 border border-white/10 text-[11px] text-zinc-200 hover:bg-white/10 transition-colors disabled:opacity-40"
                      >
                        Clear
                      </button>
                    </div>
                  </div>
                )}

                {blockedOptions.length > 0 && (
                  <div className="mt-2">
                    <button
                      onClick={() => setDownloadShowBlocked((v) => !v)}
                      aria-expanded={downloadShowBlocked}
                      className="w-full text-left px-3 py-2 rounded-[14px] text-[11px] text-[#8A8F98] hover:text-white hover:bg-white/4 transition-colors flex items-center justify-between"
                    >
                      <span>Not downloadable ({blockedOptions.length})</span>
                      <ChevronDown
                        className={`w-3.5 h-3.5 shrink-0 transition-transform ${downloadShowBlocked ? 'rotate-180' : ''}`}
                      />
                    </button>
                    {downloadShowBlocked && (
                      <div className="space-y-1.5 mt-1">
                        {blockedOptions.map((o) => (
                          <div
                            key={o.key}
                            aria-disabled="true"
                            className="w-full text-left p-3.5 rounded-[16px] border border-white/5 bg-white/1.5 opacity-55 flex items-start gap-3 min-w-0"
                          >
                            <span className="w-5 h-5 rounded-full border border-white/15 shrink-0" />
                            <span className="min-w-0 flex-1">
                              <span className="block text-sm font-bold text-zinc-400 truncate">
                                {providerLabel(o.provider)}
                              </span>
                              <span className="block text-xs text-zinc-500 truncate mt-1">
                                {o.rel.quality ?? 'Auto'}
                                {' · '}
                                {o.rel.size_bytes
                                  ? formatBytes(o.rel.size_bytes)
                                  : 'Size unknown'}
                              </span>
                              <span className="block text-[11px] text-zinc-500 mt-0.5 leading-relaxed">
                                Download not available for this source — {o.blockReason}
                              </span>
                            </span>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                )}
              </div>

              <div className="px-5 pt-2 pb-5 border-t border-white/[0.07]">
                {downloadPick && (
                  <p className="text-[11px] text-[#8A8F98] text-center truncate mb-2.5">
                    {providerLabel(downloadPick.cand?.provider ?? servedBy)} ·{' '}
                    {downloadPick.rel.quality ?? 'Auto'} ·{' '}
                    {downloadPick.rel.size_bytes
                      ? downloadEpCount > 1
                        ? `${formatBytes(downloadPick.rel.size_bytes)} per episode`
                        : formatBytes(downloadPick.rel.size_bytes)
                      : 'Size unknown'}
                    {downloadPick.rel.language
                      ? ` · ${downloadPick.rel.language}`
                      : ''}
                  </p>
                )}
                {downloadEpCount > 1 && !batchProgress && (
                  <p className="text-[11px] text-[#8A8F98] text-center leading-relaxed mb-2.5">
                    Episodes with no downloadable source are skipped and named
                    at the end.
                  </p>
                )}
                {/* beUI magnetic button: the sheet's primary action. */}
                <p className="text-[11px] text-[#8A8F98] text-center mb-2.5">
                  Saves to {isAndroid ? 'Download/Playora' : downloadDir}
                </p>
                {/* Slide-to-download: the same drag-across gesture as
                    slide-to-delete — the handle has to be dragged all
                    the way across, so a stray tap can't start a
                    download. The icon flies from the slide's end to
                    the Downloads nav icon when it lands. */}
                {batchProgress ? (
                  <div className="flex flex-col items-center gap-2 py-1">
                    <PillLoader
                      inline
                      label={`Adding episodes… ${batchProgress.done} of ${batchProgress.total} checked`}
                    />
                    <p className="text-[11px] text-[#8A8F98] text-center">
                      {batchProgress.started} started
                      {batchProgress.skipped > 0
                        ? ` · ${batchProgress.skipped} skipped`
                        : ''}
                    </p>
                  </div>
                ) : showEpisodePicker && downloadEpCount === 0 ? (
                  <p className="text-[11px] text-[#8A8F98] text-center">
                    Select at least one episode to download.
                  </p>
                ) : downloadPick || downloadIsBatch ? (
                  <div ref={slideDownloadRef} className="flex justify-center">
                    <SlideConfirm
                      width={340}
                      label={
                        downloadEpCount > 1
                          ? `Slide to download ${downloadEpCount} episodes`
                          : 'Slide to download'
                      }
                      doneLabel="Downloading"
                      onConfirm={() => {
                        const r = slideDownloadRef.current?.getBoundingClientRect()
                        if (r) {
                          holdPointRef.current = { x: r.right - 28, y: r.top + r.height / 2 }
                        }
                        confirmDownloadPick()
                      }}
                    />
                  </div>
                ) : (
                  <p className="text-[11px] text-[#8A8F98] text-center">
                    Pick a quality above to download.
                  </p>
                )}
                <button
                  onClick={() => {
                    batchCancelRef.current = true
                    setDownloadSheetOpen(false)
                  }}
                  className="mt-1.5 w-full h-9 rounded-full text-xs text-[#8A8F98] hover:text-white transition-colors"
                >
                  {batchProgress ? 'Stop adding episodes' : 'Cancel'}
                </button>
              </div>
              </GlassCard>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Shared confirmation (delete / preview download): the kit's
          alert dialog. The destructive variant keeps the Bencho slide
          to confirm inside it — only the pane itself is glass now.
          An alert does not close on a backdrop press, so Cancel is
          explicit: onCancel only runs from the Cancel button. */}
      <GlassDialog
        alert
        open={!!confirmAction}
        onOpenChange={(open) => {
          if (!open) setConfirmAction(null)
        }}
      >
        <GlassDialogContent tint={0.88} dim={0.68}>
          <GlassDialogTitle>{confirmAction?.title}</GlassDialogTitle>
          <GlassDialogDescription>{confirmAction?.body}</GlassDialogDescription>
          <GlassDialogFooter>
            <GlassDialogClose
              onClick={() => {
                confirmAction?.onCancel?.()
                setConfirmAction(null)
              }}
            >
              Cancel
            </GlassDialogClose>
            <GlassDialogClose
              variant="solid"
              onClick={() => {
                const action = confirmAction?.onConfirm
                setConfirmAction(null)
                action?.()
              }}
              className={
                confirmAction?.destructive
                  ? 'bg-rose-500/85! text-white! hover:bg-rose-500!'
                  : undefined
              }
            >
              {confirmAction?.confirmLabel ?? 'Confirm'}
            </GlassDialogClose>
          </GlassDialogFooter>
        </GlassDialogContent>
      </GlassDialog>

      {/* Full-window Built-in WebView video player (Desktop + browser preview) */}
      {(!isAndroid || !inTauri) && builtinSession && (
        <Suspense fallback={null}>
          <BuiltinVideoPlayer
            key={builtinSession.session_id}
            session={builtinSession}
            playerPrefs={playerPrefs}
            hasMpvFallback={detectedPlayers.includes('mpv')}
            onClose={() => {
              if (builtinSession.backend === 'libmpv') {
                void builtinMpvStop().catch(() => {})
              }
              setBuiltinSession(null)
              void stopTorrentIfActive()
            }}
            onNextEpisode={
              builtinSession.next_season &&
              builtinSession.next_episode &&
              selectedCatalog &&
              !builtinSession.is_live
                ? () => void handlePlayNextEpisode()
                : undefined
            }
            onPrevEpisode={
              builtinSession.prev_season &&
              builtinSession.prev_episode &&
              selectedCatalog &&
              !builtinSession.is_live
                ? () => void handlePlayPrevEpisode()
                : undefined
            }
            onFallbackMpv={() => {
              const s = builtinSession
              if (s.backend === 'libmpv') {
                void builtinMpvStop().catch(() => {})
              }
              setBuiltinSession(null)
              const useRelease = Boolean(selectedCatalog && !s.is_live && selectedRelease)
              // Same in-window prepare handlePlay does for mpv, so the
              // fallback embeds instead of opening a separate window.
              void prepareEmbedForPlayback()
                .catch(() => {})
                .then(() =>
                  playMedia({
                    player: 'mpv',
                    provider: s.provider,
                    subject_id: s.subject_id,
                    title: s.title,
                    cover_url: s.cover_url,
                    media_type: s.media_type,
                    year: s.year,
                    season: s.season,
                    episode: s.episode,
                    release: useRelease ? selectedRelease : null,
                    direct_url: useRelease ? null : s.stream_url,
                    subtitle_url: useRelease ? (selectedSubtitle?.url ?? null) : null,
                    resume_seconds: s.resume_seconds || null,
                  }),
                )
                .then((msg) => {
                  showToast(msg)
                  if (selectedCatalog && !s.is_live) setPlayerPolling(true)
                })
                .catch((err) => showToast(String(err)))
            }}
            onUpdatePrefs={updatePlayerPrefs}
            onProgressSaved={() => {
              getHistory().then(setHistoryItems).catch(() => {})
            }}
          />
        </Suspense>
      )}
    </div>
    </MotionConfig>
  )
}
