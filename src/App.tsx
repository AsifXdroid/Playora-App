// Playora Mobile — Minimal Dark Redesign
// Built around 21ar/open-ui interaction patterns:
//   - SqueezingDock (Family 1975833472 / Neuecast 1817742964 / Family 1842126978):
//     scrolls squeeze the navbar LEFT into a compact single-icon pill instead of
//     hiding it off-screen; scroll back up or tap to expand.
//   - FilterPill (JioHotstar 1060482617): compact expanding filter pill.
//   - DetailScreen: dynamic 16×16 poster tint (zero live blur) + Suno/Neuecast
//     collapsing top bar + Apple TV +/✓ morph + Must collapsible episodes accordion
//     + lazy Sources bottom sheet.
//   - Low-Spec Mode: auto-detects low-RAM/low-core devices and strips all blurs.

import { listen } from '@tauri-apps/api/event'
import { Search, X } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  checkAppUpdate,
  deleteDownload,
  deleteLocalFile,
  downloadAppUpdate,
  episodeLoadFailed,
  findAlternatives,
  getAddons,
  getDownloadedLibrary,
  getDownloads,
  getEpisodeStreams,
  getFavorites,
  getHistory,
  getMediaDetails,
  getMergedBrowseCatalog,
  getPlayerPrefs,
  getSettings,
  getSourceHealth,
  getTorrentStreamStatus,
  installAddonPreset,
  installAppUpdate,
  isTauriRuntime,
  isWifiConnected,
  pauseDownload,
  playMedia,
  removeAddon,
  removeHistoryItem,
  retryDownload,
  getPlayerState,
  savePlayerPrefs,
  saveSettings,
  searchMedia,
  startDownload,
  startTorrentStream,
  stopTorrentStream,
  toggleFavorite,
  type AppUpdateInfo,
  type CatalogItem,
  type FavoriteItem,
  type LocalMediaFile,
  type MediaDetails,
  type PlayerPrefs,
  type ProviderKind,
  type Release,
  type SourceHealthSnapshot,
  type StreamsResponse,
  type SwitchCandidate,
  type TorrentStreamStatus,
  type UiAddon,
  type UiDownloadItem,
  type UiHistoryItem,
  type UiSettings,
} from './api/moviebox'
import {
  getMaxRefreshRate,
  getRefreshRateMode,
  setRefreshRate,
  type RefreshRateInfo,
  type RefreshRateMode,
} from './api/refreshRate'
import {
  TorrentFloatingPill,
  torrentProgressStore,
} from './components/TorrentStatusWidgets'
import { ConfirmDelete, type ConfirmDeleteRequest } from './redesign/components/ConfirmDelete'
import {
  DownloadSheet,
  type DownloadChoice,
} from './redesign/components/DownloadSheet'
import { PosterGrid } from './redesign/components/PosterGrid'
import { SqueezingDock } from './redesign/components/SqueezingDock'
import { DetailScreen } from './redesign/screens/DetailScreen'
import { HomeScreen } from './redesign/screens/HomeScreen'
import { LibraryScreen } from './redesign/screens/LibraryScreen'
import { SavedScreen } from './redesign/screens/SavedScreen'
import { SettingsScreen } from './redesign/screens/SettingsScreen'
import { bestRelease, isHindi, parseRuntimeMinutes, qualityRank, rankReleases, runtimeScoreOpts, withoutPreviews } from './redesign/smartPick'
import {
  loadSourcePrefs,
  prefOfRelease,
  preferredSource,
  saveSourcePrefs,
  sourcePrefKey,
  type SourcePrefs,
} from './redesign/sourcePref'
import { providerLabel } from './redesign/types'
import {
  ANIME_SNAPSHOT_KEY,
  BROWSE_SNAPSHOT_KEY,
  SNAPSHOT_MAX_AGE_MS,
  isMagnetUrl,
  isSeriesMedia,
  releaseBestUrl,
  type BrowseFilter,
  type LibraryTab,
  type NavTab,
} from './redesign/types'
import {
  applyPerfMode,
  getPerfModePref,
  setPerfModePref,
  type PerfModePref,
} from './utils/perfMode'

function loadSnapshot(key: string): CatalogItem[] {
  try {
    const raw = window.localStorage.getItem(key)
    if (!raw) return []
    const parsed = JSON.parse(raw) as { at?: unknown; items?: unknown }
    if (typeof parsed.at !== 'number' || Date.now() - parsed.at > SNAPSHOT_MAX_AGE_MS) return []
    if (!Array.isArray(parsed.items)) return []
    return parsed.items.filter(
      (i): i is CatalogItem =>
        Boolean(i && typeof i === 'object' && (i as CatalogItem).id?.value && (i as CatalogItem).title),
    )
  } catch {
    return []
  }
}

// Dead titles: proven no full-length copy on any provider (every
// provider answered, none had it — never on timeout/network failure).
// Hidden from every list for 7 days, then retried: a CAM-only title
// may get a real release within the week.
const DEAD_TITLES_KEY = 'playora-dead-titles-v1'
const DEAD_TITLES_TTL_MS = 7 * 24 * 60 * 60 * 1000

function deadTitleKey(item: CatalogItem): string {
  return `${item.id.provider}:${item.id.value}`
}

function loadDeadTitles(): Record<string, number> {
  try {
    const raw = window.localStorage.getItem(DEAD_TITLES_KEY)
    if (!raw) return {}
    const parsed = JSON.parse(raw) as Record<string, unknown>
    const now = Date.now()
    const out: Record<string, number> = {}
    for (const [k, v] of Object.entries(parsed)) {
      if (typeof v === 'number' && now - v < DEAD_TITLES_TTL_MS) out[k] = v
    }
    return out
  } catch {
    return {}
  }
}

function saveDeadTitles(map: Record<string, number>) {
  try {
    window.localStorage.setItem(DEAD_TITLES_KEY, JSON.stringify(map))
  } catch {
    // ignore quota errors
  }
}

function saveSnapshot(key: string, items: CatalogItem[]) {
  try {
    if (items.length === 0) return
    window.localStorage.setItem(key, JSON.stringify({ at: Date.now(), items: items.slice(0, 60) }))
  } catch {
    // ignore quota errors
  }
}

/** Stable identity of a source row, shared with SourceFolding's spinner. */
function releaseKeyOf(rel: Release): string {
  return `${rel.provider}:${rel.filename}:${rel.size_bytes ?? 0}`
}

/** Plain progress words shown on Play the instant it is tapped. */
function preparingLabel(rel: Release | null | undefined): string {
  if (!rel) return 'Finding best source…'
  if (rel.provider === 'fourkhdhub') return 'Checking 4KHDHub mirrors…'
  if (isMagnetUrl(releaseBestUrl(rel))) return 'Finding peers…'
  return 'Preparing…'
}

/**
 * Next/prev episode in the order episodes are listed (season by
 * season, crossing boundaries). Season 0 specials keep their listed
 * place: if the current episode is S0, next is whatever follows it.
 */
function episodeNeighbours(
  details: MediaDetails | null,
  season: number,
  episode: number,
): { next: { season: number; episode: number } | null; prev: { season: number; episode: number } | null } {
  const flat = (details?.seasons ?? []).flatMap((s) =>
    s.episodes.map((e) => ({ season: e.season ?? s.number, episode: e.number })),
  )
  const i = flat.findIndex((e) => e.season === season && e.episode === episode)
  if (i < 0) return { next: null, prev: null }
  return { next: flat[i + 1] ?? null, prev: flat[i - 1] ?? null }
}

/**
 * One streaming playback session: the player is open (or loading) for
 * this title/episode and the frontend poll resolves next/prev/
 * auto-next and playback failures inside the player. Mutable by
 * design — the poll reads/writes it without re-rendering the app.
 */
interface PlaybackSession {
  gen: number
  season: number
  episode: number
  /** Last launch time; stale player flags are ignored right after it. */
  startedAt: number
  seenActive: boolean
  resolving: boolean
  /** Target that failed to load; in-player Retry re-runs exactly this. */
  pendingTarget: { season: number; episode: number } | null
  /** Retry counts only after the request flag was seen cleared. */
  retryArmed: boolean
  /** Playback-failure auto-fallbacks used for this episode (cap 5). */
  failureAttempts: number
  handledNextKey: string | null
  handledPrevKey: string | null
  handledEndedKey: string | null
  handledFailedKey: string | null
  handledRetryKey: string | null
}

interface PlayInternalOpts {
  season?: number
  episode?: number
  /** Explicit streams for a target episode (null = load already failed). */
  streamsOverride?: StreamsResponse | null
  alternativesOverride?: SwitchCandidate[]
  subtitleOverride?: string | null
  /** Launch swaps inside the open player: torrent awaited, no bg pill. */
  inPlayer?: boolean
  /** Release was auto-chosen (Best), not tapped: instant-start
   *  upgrade may still apply. In-player Next passes its Best here —
   *  treating it as a manual tap silently disabled instant-start
   *  and made Next wait on torrent peers (2026-12-30). */
  autoPicked?: boolean
  /** Release came from his manual source preference: never
   *  instant-upgrade away from what he chose. */
  manualPick?: boolean
  /** new/advance = fresh session; fallback = same episode, keep attempts. */
  sessionMode?: 'new' | 'advance' | 'fallback'
}

export default function App() {
  const inTauri = isTauriRuntime()

  // Navigation & scroll-squeeze state
  const [activeTab, setActiveTab] = useState<NavTab>('home')
  const [libraryTab, setLibraryTab] = useState<LibraryTab>('history')
  const [dockSqueezed, setDockSqueezed] = useState(false)
  const [detailScrolled, setDetailScrolled] = useState(false)
  const scrollRef = useRef<HTMLDivElement | null>(null)
  const lastScrollYRef = useRef(0)

  // Toast feedback
  const [toast, setToast] = useState<string | null>(null)
  const toastTimerRef = useRef<number | null>(null)
  const showToast = useCallback((msg: string) => {
    setToast(msg)
    if (toastTimerRef.current !== null) window.clearTimeout(toastTimerRef.current)
    toastTimerRef.current = window.setTimeout(() => setToast(null), 2800)
  }, [])

  // Performance mode
  const [perfPref, setPerfPref] = useState<PerfModePref>(() => getPerfModePref())
  const [activePerfTier, setActivePerfTier] = useState<'low' | 'balanced'>(() => applyPerfMode())
  const handlePerfChange = useCallback((pref: PerfModePref) => {
    setPerfPref(pref)
    const tier = setPerfModePref(pref)
    setActivePerfTier(tier)
    showToast(tier === 'low' ? 'Low-Spec Mode on (0 blur)' : 'Balanced Mode active')
  }, [showToast])

  // Catalog & Browse state (seeded from localStorage snapshots for instant first frame)
  const [browseItems, setBrowseItems] = useState<CatalogItem[]>(() =>
    loadSnapshot(BROWSE_SNAPSHOT_KEY).filter((i) => !loadDeadTitles()[deadTitleKey(i)]),
  )
  const [animeItems, setAnimeItems] = useState<CatalogItem[]>(() =>
    loadSnapshot(ANIME_SNAPSHOT_KEY).filter((i) => !loadDeadTitles()[deadTitleKey(i)]),
  )
  const [browseFilter, setBrowseFilter] = useState<BrowseFilter>('all')
  const [browsePage, setBrowsePage] = useState(1)
  const [animePage, setAnimePage] = useState(1)
  const [browseLoading, setBrowseLoading] = useState(false)
  const [browseLoadingMore, setBrowseLoadingMore] = useState(false)
  const [browseHasMore, setBrowseHasMore] = useState(true)
  const [browseNotice, setBrowseNotice] = useState<string | null>(null)
  const browseFetchedRef = useRef(false)
  const animeFetchedRef = useRef(false)

  // Home & Browse search
  const [query, setQuery] = useState('')
  // Search source: 'all' (default, unified) or one provider key.
  const [searchSource, setSearchSource] = useState<SearchSource>('all')
  const [searchResults, setSearchResults] = useState<CatalogItem[]>([])
  const [searching, setSearching] = useState(false)
  const [searchError, setSearchError] = useState<string | null>(null)
  const searchSeqRef = useRef(0)

  const [switchNote, setSwitchNote] = useState<string | null>(null)

  const [sourceHealth, setSourceHealth] = useState<SourceHealthSnapshot[]>([])
  const backTrapRef = useRef(false)
  const programmaticBackRef = useRef(false)
  const [searchOpen, setSearchOpen] = useState(false)
  const [savedOpen, setSavedOpen] = useState(false)
  const [downloadSheet, setDownloadSheet] = useState<{
    preselected: Release | null
    season: number
    episode: number
  } | null>(null)
  const [confirmReq, setConfirmReq] = useState<ConfirmDeleteRequest | null>(null)
  const torrentGenRef = useRef(0)
  // Instant-start upgrade generation: any new play/cancel invalidates
  // a pending background upgrade so it can never swap a stale source in.
  const upgradeGenRef = useRef(0)

  // Library & Settings state
  const [favorites, setFavorites] = useState<FavoriteItem[]>([])
  const [history, setHistory] = useState<UiHistoryItem[]>([])
  const [downloads, setDownloads] = useState<UiDownloadItem[]>([])
  // Deleted download ids: polls/refreshes must never resurrect them.
  const deletedDownloadIdsRef = useRef<Set<string>>(new Set())
  const applyDownloads = useCallback((dls: UiDownloadItem[]) => {
    setDownloads(dls.filter((d) => !deletedDownloadIdsRef.current.has(d.id)))
  }, [])
  const [localFiles, setLocalFiles] = useState<LocalMediaFile[]>([])
  // Downloaded-episode playback queue (auto-next through a bunch).
  const [localQueue, setLocalQueue] = useState<{
    items: UiDownloadItem[]
    index: number
    startedAt: number
  } | null>(null)
  const localQueueGenRef = useRef(0)
  const localQueueSeenActiveRef = useRef(false)
  const clearLocalQueue = useCallback(() => {
    localQueueGenRef.current++
    localQueueSeenActiveRef.current = false
    setLocalQueue(null)
  }, [])
  const [settings, setSettings] = useState<UiSettings | null>(null)
  const [playerPrefs, setPlayerPrefs] = useState<PlayerPrefs | null>(null)
  const [addons, setAddons] = useState<UiAddon[]>([])
  const [refreshInfo, setRefreshInfo] = useState<RefreshRateInfo | null>(null)
  const [refreshMode, setRefreshMode] = useState<RefreshRateMode | null>(null)
  const [updateInfo, setUpdateInfo] = useState<AppUpdateInfo | null>(null)
  const [checkingUpdate, setCheckingUpdate] = useState(false)

  // Active Detail state
  const [selectedItem, setSelectedItem] = useState<CatalogItem | null>(null)
  const [details, setDetails] = useState<MediaDetails | null>(null)
  const [detailsLoading, setDetailsLoading] = useState(false)
  const [selectedSeason, setSelectedSeason] = useState(1)
  const [selectedEpisode, setSelectedEpisode] = useState(1)
  const [streams, setStreams] = useState<StreamsResponse | null>(null)
  const [streamsLoading, setStreamsLoading] = useState(false)
  const [streamsError, setStreamsError] = useState<string | null>(null)
  const [alternatives, setAlternatives] = useState<SwitchCandidate[]>([])
  const [alternativesLoading, setAlternativesLoading] = useState(false)
  const [alternativesUnreachable, setAlternativesUnreachable] = useState<string[]>([])
  const [deadTitles, setDeadTitles] = useState<Record<string, number>>(() => loadDeadTitles())
  const deadTitlesRef = useRef(deadTitles)
  deadTitlesRef.current = deadTitles
  const markDeadTitle = useCallback((item: CatalogItem) => {
    const key = deadTitleKey(item)
    if (deadTitlesRef.current[key]) return
    const next = { ...deadTitlesRef.current, [key]: Date.now() }
    deadTitlesRef.current = next
    setDeadTitles(next)
    saveDeadTitles(next)
    const drop = (items: CatalogItem[]) => items.filter((i) => deadTitleKey(i) !== key)
    setBrowseItems(drop)
    setAnimeItems(drop)
    setSearchResults(drop)
    // Saved row hides too; the favourite itself is not deleted.
    setFavorites((favs) =>
      favs.filter((f) => !(f.provider === item.id.provider && f.subject_id === item.id.value)),
    )
  }, [])
  const withoutDead = useCallback(
    (items: CatalogItem[]) => items.filter((i) => !deadTitlesRef.current[deadTitleKey(i)]),
    [],
  )
  const withoutDeadFavs = useCallback(
    (favs: FavoriteItem[]) =>
      favs.filter((f) => !deadTitlesRef.current[`${f.provider}:${f.subject_id}`]),
    [],
  )
  // Manual source preference (2026-12-29): his own provider/quality/
  // size pick sticks across sheet/detail reopen; Best is auto only
  // when he has made no manual choice.
  const [sourcePrefs, setSourcePrefs] = useState<SourcePrefs>(() => loadSourcePrefs())
  const updateSourcePrefs = useCallback((next: SourcePrefs) => {
    setSourcePrefs(next)
    saveSourcePrefs(next)
  }, [])
  const [selectedSubtitleUrl, setSelectedSubtitleUrl] = useState<string | null>(null)
  const [sourcesSheetOpen, setSourcesSheetOpen] = useState(false)
  const [torrentStatus, setTorrentStatus] = useState<TorrentStreamStatus | null>(null)
  const [bgTorrent, setBgTorrent] = useState<{
    title: string
    ready: boolean
    streamUrl: string | null
    subtitleUrl: string | null
    provider: string
    subjectId: string
    coverUrl: string | null
    mediaType: string
    year: string | null
    season: number
    episode: number
    resumeSeconds: number | null
    nextSeason: number | null
    nextEpisode: number | null
    prevSeason: number | null
    prevEpisode: number | null
  } | null>(null)
  const bgTorrentRef = useRef<typeof bgTorrent>(null)
  bgTorrentRef.current = bgTorrent
  // Clear every torrent UI surface together: floating pill, progress
  // store, and the detail-page speed strip. Clearing only the pill
  // left the strip showing stale peers/speed on the next title
  // (user report 2026-12-29). Generation bump makes late poll/start
  // results no-ops. stopBackend=false when the torrent itself is
  // about to play (stream must stay alive).
  const clearTorrentUi = useCallback((stopBackend: boolean) => {
    torrentGenRef.current++
    setBgTorrent(null)
    torrentProgressStore.setStatus(null)
    setTorrentStatus(null)
    if (stopBackend) void stopTorrentStream().catch(() => {})
  }, [])
  // Instant Play feedback: set synchronously on the first tap, before
  // any await, so Play/episode/source rows spin at once and duplicate
  // taps are ignored while a launch is preparing.
  const [playPreparing, setPlayPreparing] = useState<{
    label: string
    releaseKey: string | null
  } | null>(null)
  const playPreparingRef = useRef(false)

  // Streaming playback session (next/prev/auto-next/failure fallback
  // resolved inside the player). Refs + a generation state to run the
  // poll effect; the session object itself is mutated by the poll.
  // Next-episode source pool prefetched during playback (metadata
  // only — no media/torrent download, so mobile-data cost is a few
  // small API calls). Detail Play felt faster than in-player Next
  // because detail preloads sources while he browses; Next started
  // the whole search from zero on tap (2026-12-30).
  const episodePoolCacheRef = useRef<
    Map<
      string,
      {
        at: number
        promise: Promise<{
          res: StreamsResponse | null
          alts: SwitchCandidate[]
          pool: Release[]
        }>
      }
    >
  >(new Map())
  const sessionRef = useRef<PlaybackSession | null>(null)
  const sessionGenRef = useRef(0)
  const [sessionGen, setSessionGen] = useState(0)
  const endSession = useCallback(() => {
    upgradeGenRef.current++
    if (!sessionRef.current) return
    sessionRef.current = null
    setSessionGen(++sessionGenRef.current)
  }, [])
  const startSession = useCallback((season: number, episode: number) => {
    const gen = ++sessionGenRef.current
    sessionRef.current = {
      gen,
      season,
      episode,
      startedAt: Date.now(),
      seenActive: false,
      resolving: false,
      pendingTarget: null,
      retryArmed: false,
      failureAttempts: 0,
      handledNextKey: null,
      handledPrevKey: null,
      handledEndedKey: null,
      handledFailedKey: null,
      handledRetryKey: null,
    }
    setSessionGen(gen)
  }, [])
  // Same-episode relaunch (failure fallback): keep the session and its
  // attempt count, just restart the stale-flag clock.
  const touchSession = useCallback(
    (season: number, episode: number) => {
      const s = sessionRef.current
      if (!s) {
        startSession(season, episode)
        return
      }
      s.season = season
      s.episode = episode
      s.startedAt = Date.now()
      s.pendingTarget = null
      s.retryArmed = false
      s.handledNextKey = null
      s.handledPrevKey = null
      s.handledEndedKey = null
      s.handledFailedKey = null
      s.handledRetryKey = null
    },
    [startSession],
  )

  const detailSeqRef = useRef(0)
  const playTriedRef = useRef<Set<string>>(new Set())
  const handlePlayRef = useRef<((rel?: Release) => Promise<void>) | null>(null)
  const streamSeqRef = useRef(0)
  const prefetchMapRef = useRef<Map<string, Promise<MediaDetails>>>(new Map())
  const prefetchTimerRef = useRef<number | null>(null)
  const loadStreamsRef = useRef<
    ((
      itemOverride?: CatalogItem,
      detailsOverride?: MediaDetails | null,
      seasonOverride?: number,
      episodeOverride?: number,
      withAlternatives?: boolean,
    ) => Promise<StreamsResponse | null>) | null
  >(null)

  // Initial backend hydration
  const refreshLibrary = useCallback(async () => {
    if (!inTauri) return
    const [favs, hist, dls, locals] = await Promise.all([
      getFavorites().catch(() => [] as FavoriteItem[]),
      getHistory().catch(() => [] as UiHistoryItem[]),
      getDownloads().catch(() => [] as UiDownloadItem[]),
      getDownloadedLibrary().catch(() => [] as LocalMediaFile[]),
    ])
    setFavorites(withoutDeadFavs(favs))
    setHistory(hist)
    applyDownloads(dls)
    setLocalFiles(locals)
  }, [inTauri, applyDownloads, withoutDeadFavs])

  useEffect(() => {
    if (!inTauri) return
    void refreshLibrary()
    void getSettings().then(setSettings).catch(() => {})
    void getPlayerPrefs().then(setPlayerPrefs).catch(() => {})
    void getAddons().then(setAddons).catch(() => {})
    void getMaxRefreshRate().then(setRefreshInfo).catch(() => {})
    void getRefreshRateMode().then(setRefreshMode).catch(() => {})
    void checkAppUpdate(false).then(setUpdateInfo).catch(() => {})
  }, [inTauri, refreshLibrary])

  // Load Browse catalog (cache-first via playora-core)
  const loadBrowse = useCallback(
    async (page: number, anime: boolean, append: boolean) => {
      if (!inTauri) return
      if (append) setBrowseLoadingMore(true)
      else setBrowseLoading(true)
      setBrowseNotice(null)
      try {
        const fetched = withoutDead(await getMergedBrowseCatalog(page, anime))
        if (anime) {
          setAnimeItems((prev) => {
            const next = append ? dedupeCatalog([...prev, ...fetched]) : fetched
            if (page === 1) saveSnapshot(ANIME_SNAPSHOT_KEY, next)
            return next
          })
          setAnimePage(page)
        } else {
          setBrowseItems((prev) => {
            const next = append ? dedupeCatalog([...prev, ...fetched]) : fetched
            if (page === 1) saveSnapshot(BROWSE_SNAPSHOT_KEY, next)
            return next
          })
          setBrowsePage(page)
        }
        setBrowseHasMore(fetched.length > 0)
      } catch (e) {
        setBrowseNotice(String(e))
      } finally {
        setBrowseLoading(false)
        setBrowseLoadingMore(false)
      }
    },
    [inTauri, withoutDead],
  )

  // Fetch initial catalog on launch (background-refreshes over localStorage snapshot)
  useEffect(() => {
    if (!inTauri || browseFetchedRef.current) return
    browseFetchedRef.current = true
    void loadBrowse(1, false, false)
  }, [inTauri, loadBrowse])

  // Anime row lives on Home now — fetch it on launch too
  useEffect(() => {
    if (!inTauri || animeFetchedRef.current) return
    animeFetchedRef.current = true
    void loadBrowse(1, true, false)
  }, [inTauri, loadBrowse])

  // Debounced global search (keeps previous results visible while fetching)
  useEffect(() => {
    const q = query.trim()
    if (!q) {
      setSearchResults([])
      setSearchError(null)
      setSearching(false)
      return
    }
    if (!inTauri) return
    const seq = ++searchSeqRef.current
    setSearching(true)
    setSearchError(null)
    const timer = window.setTimeout(() => {
      searchMedia(q, searchSource === 'all' ? undefined : searchSource)
        .then((res) => {
          if (seq === searchSeqRef.current) setSearchResults(withoutDead(res))
        })
        .catch((e) => {
          if (seq === searchSeqRef.current) setSearchError(String(e))
        })
        .finally(() => {
          if (seq === searchSeqRef.current) setSearching(false)
        })
    }, 280)
    return () => window.clearTimeout(timer)
  }, [query, searchSource, inTauri, withoutDead])

  // Listen to backend provider-switch events so background source search shows live status
  useEffect(() => {
    if (!inTauri) return
    let offSwitched: (() => void) | undefined
    let offProgress: (() => void) | undefined
    void listen<{ from: string; to: string; reason: string }>('provider-switched', (ev) => {
      setSwitchNote(`Switched ${ev.payload.from} → ${ev.payload.to}`)
    }).then((fn) => {
      offSwitched = fn
    })
    void listen<string>('provider-switch-progress', (ev) => {
      setSwitchNote(`Checking ${ev.payload}…`)
    }).then((fn) => {
      offProgress = fn
    })
    return () => {
      offSwitched?.()
      offProgress?.()
    }
  }, [inTauri])

  // Poll downloads while any are active (Library badge) or Downloads is open
  const hasActiveDownloads = downloads.some((d) =>
    /^(download|prepar|wait)/.test(d.status.toLowerCase()),
  )
  useEffect(() => {
    if (!inTauri) return
    if (!hasActiveDownloads && !(activeTab === 'library' && libraryTab === 'downloads')) return
    const id = window.setInterval(() => {
      void getDownloads().then(applyDownloads).catch(() => {})
    }, 2000)
    return () => window.clearInterval(id)
  }, [inTauri, activeTab, libraryTab, hasActiveDownloads, applyDownloads])

  // Fresh library (downloads + on-device files) whenever Library opens,
  // so bunching/dedupe never runs on stale lists.
  useEffect(() => {
    if (inTauri && activeTab === 'library') void refreshLibrary()
  }, [inTauri, activeTab, refreshLibrary])

  // Failed downloads auto-remove after 7 days ignored (first-seen tracked
  // locally; backend entries carry no timestamp).
  useEffect(() => {
    if (!inTauri || downloads.length === 0) return
    const KEY = 'playora.failed_downloads_seen_v1'
    let seen: Record<string, number> = {}
    try {
      seen = JSON.parse(window.localStorage.getItem(KEY) ?? '{}') as Record<string, number>
    } catch {
      seen = {}
    }
    const now = Date.now()
    const failed = downloads.filter((d) => d.status.toLowerCase().startsWith('fail'))
    let changed = false
    for (const d of failed) {
      if (!seen[d.id]) {
        seen[d.id] = now
        changed = true
      } else if (now - seen[d.id] > 7 * 24 * 60 * 60 * 1000) {
        delete seen[d.id]
        changed = true
        void deleteDownload(d.id, true)
          .then(() => getDownloads().then(applyDownloads))
          .catch(() => {})
      }
    }
    for (const id of Object.keys(seen)) {
      if (!failed.some((d) => d.id === id)) {
        delete seen[id]
        changed = true
      }
    }
    if (changed) {
      try {
        window.localStorage.setItem(KEY, JSON.stringify(seen))
      } catch {
        // ignore quota errors
      }
    }
  }, [inTauri, downloads])

  // In-player choices (speed 1.5x, fit, captions, quality, brightness)
  // must stay preferred for every other video and after restart: poll
  // the native player's reported prefs and save any change. Android
  // only — desktop reports defaults and persists its own changes.
  useEffect(() => {
    if (!inTauri || !/android/i.test(navigator.userAgent)) return
    const id = window.setInterval(() => {
      void getPlayerState()
        .then((st) => {
          setPlayerPrefs((prev) => {
            if (!prev) return prev
            const next = {
              ...prev,
              speed: st.speed || prev.speed,
              captions_enabled: st.captions_enabled,
              caption_theme: st.caption_theme || prev.caption_theme,
              quality: st.quality || prev.quality,
              brightness: st.brightness,
              aspect: st.aspect || prev.aspect || 'fit',
            }
            const changed =
              next.speed !== prev.speed ||
              next.captions_enabled !== prev.captions_enabled ||
              next.caption_theme !== prev.caption_theme ||
              next.quality !== prev.quality ||
              next.brightness !== prev.brightness ||
              next.aspect !== prev.aspect
            if (changed) void savePlayerPrefs(next).catch(() => {})
            return changed ? next : prev
          })
        })
        .catch(() => {})
    }, 3000)
    return () => window.clearInterval(id)
  }, [inTauri])

  // Poll torrent stream status into external store (zero full-app re-renders)
  useEffect(() => {
    if (!inTauri || !bgTorrent) return
    let cancelled = false
    const startedAt = Date.now()
    torrentProgressStore.setElapsed(0)
    const tick = window.setInterval(() => {
      torrentProgressStore.setElapsed(Math.floor((Date.now() - startedAt) / 1000))
      void getTorrentStreamStatus()
        .then((s) => {
          if (cancelled) return
          torrentProgressStore.setStatus(s.active ? s : null)
          setTorrentStatus(s.active ? s : null)
        })
        .catch(() => {})
    }, 1000)
    return () => {
      cancelled = true
      window.clearInterval(tick)
    }
  }, [inTauri, bgTorrent?.title, bgTorrent?.subjectId, bgTorrent?.season, bgTorrent?.episode])

  // Touch-down detail prefetch
  const handlePrefetch = useCallback(
    (item: CatalogItem) => {
      if (!inTauri) return
      if (prefetchTimerRef.current !== null) window.clearTimeout(prefetchTimerRef.current)
      prefetchTimerRef.current = window.setTimeout(() => {
        prefetchTimerRef.current = null
        const key = `${item.id.provider}:${item.id.value}`
        if (!prefetchMapRef.current.has(key)) {
          const p = getMediaDetails(item.id.provider, item.id.value)
          p.catch(() => prefetchMapRef.current.delete(key))
          prefetchMapRef.current.set(key, p)
        }
      }, 90)
    },
    [inTauri],
  )

  const handleCancelPrefetch = useCallback(() => {
    if (prefetchTimerRef.current !== null) {
      window.clearTimeout(prefetchTimerRef.current)
      prefetchTimerRef.current = null
    }
  }, [])

  // Open Detail (consumes prefetch if started; lazy-loads sources only on demand)
  const openDetail = useCallback(
    async (item: CatalogItem, initialSeason?: number, initialEpisode?: number) => {
      endSession()
      const seq = ++detailSeqRef.current
      setSelectedItem(item)
      setDetails(null)
      setStreams(null)
      setStreamsError(null)
      setAlternatives([])
      setAlternativesUnreachable([])
      playTriedRef.current = new Set()
      setSelectedSubtitleUrl(null)
      setSourcesSheetOpen(false)
      setDetailScrolled(false)
      setDockSqueezed(false)
      setSelectedSeason(initialSeason ?? 1)
      setSelectedEpisode(initialEpisode ?? 1)
      if (scrollRef.current) scrollRef.current.scrollTop = 0

      if (!inTauri) return
      setDetailsLoading(true)
      try {
        const key = `${item.id.provider}:${item.id.value}`
        const prefetched = prefetchMapRef.current.get(key)
        prefetchMapRef.current.delete(key)
        const d = await (prefetched ?? getMediaDetails(item.id.provider, item.id.value))
        if (seq !== detailSeqRef.current) return
        setDetails(d)
        const isSeries = isSeriesMedia(d, item)
        if (isSeries) {
          const se =
            d.seasons.length === 0
              ? Math.max(1, initialSeason ?? 1)
              : initialSeason !== undefined && d.seasons.some((s) => s.number === initialSeason)
                ? initialSeason
                : (d.seasons[0]?.number ?? 1)
          const seasonObj = d.seasons.find((s) => s.number === se) ?? d.seasons[0]
          const ep =
            d.seasons.length === 0
              ? Math.max(1, initialEpisode ?? 1)
              : initialEpisode !== undefined &&
                  seasonObj?.episodes.some((e) => e.number === initialEpisode)
                ? initialEpisode
                : (seasonObj?.episodes[0]?.number ?? 1)
          setSelectedSeason(se)
          setSelectedEpisode(ep)
          // Auto-start stream & alternatives search immediately so Play/Sources is instant!
          void loadStreamsRef.current?.(item, d, se, ep, true)
        } else {
          setSelectedSeason(0)
          setSelectedEpisode(0)
          void loadStreamsRef.current?.(item, d, 0, 0, true)
        }
      } catch (e) {
        if (seq !== detailSeqRef.current) return
        // Details failed (e.g. AniList metadata card with no addon
        // meta): still search every provider by title/alt titles —
        // the sheet must not show all-"none" without ever asking.
        const isSeries = isSeriesMedia(null, item)
        const se = isSeries ? Math.max(1, initialSeason ?? 1) : 0
        const ep = isSeries ? Math.max(1, initialEpisode ?? 1) : 0
        setSelectedSeason(se)
        setSelectedEpisode(ep)
        void loadStreamsRef.current?.(item, null, se, ep, true)
      } finally {
        if (seq === detailSeqRef.current) setDetailsLoading(false)
      }
    },
    [inTauri, showToast, endSession],
  )

  const closeDetail = useCallback(() => {
    endSession()
    detailSeqRef.current++
    setSelectedItem(null)
    setSourcesSheetOpen(false)
    setDetailScrolled(false)
    setDockSqueezed(false)
  }, [endSession])

  // Fetch streams on demand (Play / Sources sheet)
  const loadStreams = useCallback(
    async (
      itemOverride?: CatalogItem,
      detailsOverride?: MediaDetails | null,
      seasonOverride?: number,
      episodeOverride?: number,
      withAlternatives = false,
    ): Promise<StreamsResponse | null> => {
      const target = itemOverride ?? selectedItem
      const det = detailsOverride !== undefined ? detailsOverride : details
      if (!target || !inTauri) return null
      const se = seasonOverride ?? selectedSeason
      const ep = episodeOverride ?? selectedEpisode
      const seq = ++streamSeqRef.current
      // Dead only when BOTH walks answered everywhere and found
      // nothing; any unreachable/error keeps the title visible.
      let streamsVerdict: 'pending' | 'dead' | 'alive' | 'unknown' = 'pending'
      let altsVerdict: 'pending' | 'dead' | 'alive' | 'unknown' = withAlternatives
        ? 'pending'
        : 'unknown'
      const evaluateDead = () => {
        if (seq !== streamSeqRef.current) return
        // Movie / first episode only: a missing later episode must
        // never hide the whole series.
        if (streamsVerdict === 'dead' && altsVerdict === 'dead' && se <= 1 && ep <= 1)
          markDeadTitle(target)
      }
      setStreamsLoading(true)
      setStreamsError(null)
      setSwitchNote(null)
      // Alternatives run IN PARALLEL with streams (not after), so every
      // provider is accounted for in the folding without extra waiting.
      if (withAlternatives) {
        setAlternativesLoading(true)
        findAlternatives(
          det?.title ?? target.title,
          det?.year ?? target.year,
          det?.media_type ?? target.media_type,
          se,
          ep,
          det?.alt_titles ?? target.alt_titles ?? [],
        )
          .then((result) => {
            if (seq !== streamSeqRef.current) return
            setAlternativesUnreachable(result.unreachable)
            const alts = result.candidates
            altsVerdict =
              alts.some((a) => withoutPreviews(a.releases).length > 0)
                ? 'alive'
                : result.checked.length > 0 && result.unreachable.length === 0
                  ? 'dead'
                  : 'unknown'
            evaluateDead()
            setAlternatives((prev) => {
              const merged = [...prev]
              for (const a of alts) {
                const clean = { ...a, releases: withoutPreviews(a.releases) }
                if (clean.releases.length === 0) continue
                const i = merged.findIndex((x) => x.provider === clean.provider)
                if (i >= 0) merged[i] = clean
                else merged.push(clean)
              }
              return merged
            })
          })
          .catch(() => {
            altsVerdict = 'unknown'
          })
          .finally(() => {
            if (seq === streamSeqRef.current) setAlternativesLoading(false)
          })
      }
      try {
        const siblings = det?.dubs?.map((x) => x.subject_id) ?? []
        const res = await getEpisodeStreams(
          det?.id.provider ?? target.id.provider,
          det?.id.value ?? target.id.value,
          se,
          ep,
          siblings,
          {
            title: det?.title ?? target.title,
            year: det?.year ?? target.year,
            mediaType: det?.media_type ?? target.media_type,
            autoSwitch: settings?.auto_switch ?? true,
            altTitles: det?.alt_titles ?? target.alt_titles ?? [],
          },
        )
        if (seq !== streamSeqRef.current) return null
        // Previews never show; preview-only title with no full option
        // anywhere is removed from browse lists entirely.
        const cleanRes = { ...res, releases: withoutPreviews(res.releases) }
        streamsVerdict =
          cleanRes.releases.length > 0 ||
          (res.alternatives ?? []).some((a) => withoutPreviews(a.releases).length > 0)
            ? 'alive'
            : res.no_provider &&
                res.no_provider.unreachable.length === 0 &&
                (res.no_provider.unchecked ?? []).length === 0
              ? 'dead'
              : 'unknown'
        evaluateDead()
        setStreams(cleanRes)
        if (res.alternatives?.length) {
          setAlternatives((prev) => {
            const merged = [...prev]
            for (const a of res.alternatives) {
              if (a.provider === res.served_by) continue
              const clean = { ...a, releases: withoutPreviews(a.releases) }
              if (clean.releases.length === 0) continue
              if (!merged.some((x) => x.provider === clean.provider)) merged.push(clean)
            }
            return merged
          })
        }
        setSwitchNote(null)
        if (res.subtitles.length > 0 && !selectedSubtitleUrl) {
          setSelectedSubtitleUrl(res.subtitles[0].url)
        }
        return cleanRes
      } catch (e) {
        streamsVerdict = 'unknown'
        if (seq === streamSeqRef.current) setStreamsError(String(e))
        return null
      } finally {
        if (seq === streamSeqRef.current) setStreamsLoading(false)
      }
    },
    [
      selectedItem,
      details,
      selectedSeason,
      selectedEpisode,
      settings?.auto_switch,
      selectedSubtitleUrl,
      inTauri,
      markDeadTitle,
    ],
  )

  loadStreamsRef.current = loadStreams

  // His manual preference resolved against a release pool for one
  // title/episode; null means no manual choice — Best decides.
  const preferredFor = useCallback(
    (pool: Release[], season: number, episode: number) => {
      if (!selectedItem) return null
      const isSeries = isSeriesMedia(details, selectedItem)
      return preferredSource(
        pool,
        sourcePrefs,
        selectedItem.id.value,
        isSeries ? season : 0,
        isSeries ? Math.max(1, episode) : 0,
      )
    },
    [selectedItem, details, sourcePrefs],
  )
  const currentPreferred = preferredFor(
    [...(streams?.releases ?? []), ...alternatives.flatMap((a) => a.releases)],
    selectedSeason,
    selectedEpisode,
  )

  const handleOpenSourcesSheet = useCallback(() => {
    setSourcesSheetOpen(true)
    // Already loaded on detail open — opening the sheet must not reload.
    if (!streams) void loadStreams(undefined, undefined, undefined, undefined, true)
  }, [loadStreams, streams])

  // Internal launch path. The guarded handlePlay entry below owns the
  // instant-feedback state; the fallback cascade recurses in here so
  // retries are never blocked by the duplicate-tap guard. In-player
  // launches (next/prev/auto-next/failure fallback) reuse this with
  // inPlayer: torrents are awaited and swapped inside the player
  // instead of going to the background pill. Returns true when the
  // player (or the torrent background pill) took over.
  const playInternalRef = useRef<
    ((picked?: Release, opts?: PlayInternalOpts) => Promise<boolean>) | null
  >(null)
  const playInternal = useCallback(
    async (pickedRelease?: Release, opts: PlayInternalOpts = {}): Promise<boolean> => {
      if (!selectedItem || !inTauri) return false
      const inPlayer = opts.inPlayer ?? false
      let activeStreams =
        opts.streamsOverride !== undefined ? opts.streamsOverride : streams
      const activeAlternatives = opts.alternativesOverride ?? alternatives
      const allReleases = () => [
        ...(activeStreams?.releases ?? []),
        ...activeAlternatives.flatMap((a) => a.releases),
      ]
      let preferred = pickedRelease
        ? null
        : preferredFor(allReleases(), opts.season ?? selectedSeason, opts.episode ?? selectedEpisode)
      let release =
        pickedRelease ??
        preferred?.release ??
        (activeStreams
          ? (bestRelease(allReleases(), {
              hasCaptions: activeStreams.subtitles.length > 0,
              ...runtimeScoreOpts(details?.duration, isSeriesMedia(details, selectedItem)),
            }) ?? undefined)
          : undefined)
      if (!release && opts.streamsOverride === undefined) {
        activeStreams = await loadStreams(
          undefined,
          undefined,
          opts.season,
          opts.episode,
          true,
        )
        preferred = preferredFor(
          allReleases(),
          opts.season ?? selectedSeason,
          opts.episode ?? selectedEpisode,
        )
        release =
          preferred?.release ??
          (activeStreams
            ? (bestRelease(allReleases(), {
                hasCaptions: activeStreams.subtitles.length > 0,
                ...runtimeScoreOpts(details?.duration, isSeriesMedia(details, selectedItem)),
              }) ?? undefined)
            : undefined)
      }
      if (!release) {
        if (!inPlayer) {
          showToast('No playable stream found')
          setSourcesSheetOpen(true)
        }
        return false
      }
      playTriedRef.current.add(`${release.provider}:${release.filename}`)
      if (!inPlayer) {
        setPlayPreparing({
          label: preparingLabel(release),
          releaseKey: releaseKeyOf(release),
        })
      }
      const rawUrl = releaseBestUrl(release)
      const isSeries = isSeriesMedia(details, selectedItem)
      // Season 0 specials are real episodes; only movies are 0/0.
      const se = isSeries ? (opts.season ?? selectedSeason) : 0
      const ep = isSeries ? Math.max(1, opts.episode ?? selectedEpisode) : 0
      const neighbours = isSeries
        ? episodeNeighbours(details, se, ep)
        : { next: null, prev: null }
      const hist = history.find(
        (h) =>
          h.subject_id === selectedItem.id.value &&
          h.season === se &&
          h.episode === ep,
      )
      const altCand = activeAlternatives.find((a) => a.provider === release.provider)
      const subUrl =
        opts.subtitleOverride !== undefined ? opts.subtitleOverride : selectedSubtitleUrl
      const baseReq = {
        player: settings?.default_player ?? 'builtin',
        provider: release.provider,
        subject_id:
          altCand?.details.id.value ??
          activeStreams?.served_id ??
          details?.id.value ??
          selectedItem.id.value,
        title: details?.title ?? selectedItem.title,
        cover_url: details?.poster_url ?? selectedItem.poster_url,
        media_type: isSeries
          ? details?.media_type === 'anime' || selectedItem.media_type === 'anime'
            ? 'anime'
            : 'series'
          : (details?.media_type ?? selectedItem.media_type),
        year: details?.year ?? selectedItem.year,
        season: se,
        episode: ep,
        resume_seconds: hist?.progress_seconds ?? null,
        // Next/prev always passed: without them the player disables
        // its next/previous buttons.
        next_season: neighbours.next?.season ?? null,
        next_episode: neighbours.next?.episode ?? null,
        prev_season: neighbours.prev?.season ?? null,
        prev_episode: neighbours.prev?.episode ?? null,
        auto_next: playerPrefs?.auto_next ?? true,
        captions_enabled: playerPrefs?.captions_enabled ?? true,
        caption_theme: playerPrefs?.caption_theme ?? 'default',
        caption_size: playerPrefs?.caption_size ?? 100,
        brightness: playerPrefs?.brightness ?? -1,
        volume: playerPrefs?.volume ?? 1,
        speed: playerPrefs?.speed ?? 1,
        aspect: playerPrefs?.aspect ?? 'fit',
        quality: playerPrefs?.quality ?? 'auto',
        all_releases: allReleases(),
      }
      const onLaunched = () => {
        if (!inPlayer) setSourcesSheetOpen(false)
        const mode = opts.sessionMode ?? (inPlayer ? 'advance' : 'new')
        if (mode === 'fallback') touchSession(se, ep)
        else startSession(se, ep)
        void refreshLibrary()
      }
      // Instant-start upgrade (user, 2026-12-29): Best is a torrent
      // (slow start) but a direct copy exists — play the direct copy
      // NOW, buffer the torrent behind it, swap at position when
      // deep. Manual pick/preference overrides: never upgrade away
      // from what he chose. Wi-Fi only (double-streaming on mobile
      // data costs real money); dead torrent = stay on instant.
      const tryInstantUpgrade = async (): Promise<boolean> => {
        if ((pickedRelease && !opts.autoPicked) || opts.manualPick || preferred || !rawUrl)
          return false
        const magnetUrl = rawUrl
        const bestQ = qualityRank(release.quality)
        const instant = rankReleases(allReleases(), {
          hasCaptions: (activeStreams?.subtitles.length ?? 0) > 0,
          ...runtimeScoreOpts(details?.duration, isSeries),
        })
          .map((r) => r.release)
          .find(
            (r) =>
              !playTriedRef.current.has(`${r.provider}:${r.filename}`) &&
              !isMagnetUrl(releaseBestUrl(r)) &&
              qualityRank(r.quality) > 0 &&
              qualityRank(r.quality) < bestQ &&
              // Same language: never silently jump Hindi -> English.
              isHindi(r) === isHindi(release),
          )
        if (!instant) return false
        const onWifi = await isWifiConnected().catch(() => false)
        if (!onWifi) return false
        const gen = ++upgradeGenRef.current
        const instantAlt = activeAlternatives.find((a) => a.provider === instant.provider)
        await playMedia({
          ...baseReq,
          provider: instant.provider,
          subject_id:
            instantAlt?.details.id.value ?? activeStreams?.served_id ?? baseReq.subject_id,
          release: instant,
          direct_url: null,
          subtitle_url: subUrl,
          notice: `${instant.quality ?? 'Auto'} · upgrading…`,
        })
        playTriedRef.current.add(`${instant.provider}:${instant.filename}`)
        onLaunched()
        const sessionAtStart = sessionRef.current
        const bestReleaseRef = release
        void (async () => {
          const alive = () =>
            gen === upgradeGenRef.current && sessionRef.current === sessionAtStart
          try {
            const info = await startTorrentStream(magnetUrl, {
              fileIdx: bestReleaseRef.file_idx ?? null,
              season: se || null,
              episode: ep || null,
              resumeSeconds: hist?.progress_seconds ?? null,
            })
            // Wait for a deep buffer: bytes for position + ~25s at
            // the file's average bitrate, or 4 minutes, whichever
            // first. Player closed / new play / next episode aborts.
            const deadline = Date.now() + 4 * 60 * 1000
            let instantDuration = 0
            let position = hist?.progress_seconds ?? 0
            while (Date.now() < deadline) {
              if (!alive()) return
              const st = await getPlayerState().catch(() => null)
              if (!st || st.closed || st.ended || st.next_requested || st.prev_requested || st.playback_failed) {
                void stopTorrentStream().catch(() => {})
                return
              }
              position = st.position_seconds
              if (st.duration_seconds > 0) instantDuration = st.duration_seconds
              const status = await getTorrentStreamStatus().catch(() => null)
              if (status?.state === 'error') return // stay on instant
              const fileSize = info.file_size_bytes || status?.file_size_bytes || 0
              const dur = instantDuration || (parseRuntimeMinutes(details?.duration) ?? 0) * 60
              if (fileSize > 0 && dur > 0 && status) {
                const needBytes = (fileSize / dur) * (position + 25)
                if (status.downloaded_bytes >= needBytes) break
              } else if (status && status.downloaded_bytes > 8 * 1024 * 1024) {
                break
              }
              await new Promise((r) => window.setTimeout(r, 2000))
            }
            if (!alive()) return
            const st = await getPlayerState().catch(() => null)
            if (!st || st.closed || st.ended) return
            position = st.position_seconds
            if (st.duration_seconds > 0) instantDuration = st.duration_seconds
            await playMedia({
              ...baseReq,
              release: null,
              direct_url: info.stream_url,
              subtitle_url: subUrl ?? info.subtitle_url,
              resume_seconds: Math.floor(position),
              notice: `Upgraded · ${bestReleaseRef.quality ?? 'Best'}`,
            })
            // Duration guard: different cut (CAM vs WEB, recap,
            // logos) would land seconds off — swap back to the
            // instant copy at position and stay there.
            if (instantDuration > 0) {
              for (let i = 0; i < 8; i++) {
                await new Promise((r) => window.setTimeout(r, 1000))
                if (!alive()) return
                const now = await getPlayerState().catch(() => null)
                if (!now || now.closed) return
                if (now.duration_seconds > 0) {
                  if (Math.abs(now.duration_seconds - instantDuration) > 3) {
                    await playMedia({
                      ...baseReq,
                      provider: instant.provider,
                      subject_id:
                        instantAlt?.details.id.value ??
                        activeStreams?.served_id ??
                        baseReq.subject_id,
                      release: instant,
                      direct_url: null,
                      subtitle_url: subUrl,
                      resume_seconds: Math.floor(now.position_seconds),
                      notice: `${instant.quality ?? 'Auto'}`,
                    }).catch(() => {})
                    void stopTorrentStream().catch(() => {})
                  }
                  break
                }
              }
            }
          } catch {
            // Torrent never became ready: nothing bad happens, the
            // instant copy keeps playing.
          }
        })()
        return true
      }
      try {
        if (isMagnetUrl(rawUrl) && rawUrl) {
          if (await tryInstantUpgrade()) return true
          if (inPlayer) {
            // Torrent best inside the player: wait for peers here
            // (player already shows loading), then swap the stream
            // in place — no background pill, stays landscape.
            const info = await startTorrentStream(rawUrl, {
              fileIdx: release.file_idx ?? null,
              season: se || null,
              episode: ep || null,
              resumeSeconds: hist?.progress_seconds ?? null,
            })
            await playMedia({
              ...baseReq,
              release: null,
              direct_url: info.stream_url,
              subtitle_url: subUrl ?? info.subtitle_url,
            })
            onLaunched()
            return true
          }
          // Torrent play is inbuilt, Wi-Fi or mobile data (user,
          // 2026-12-29): tapping a torrent source must never dump
          // him into an external torrent app. A large file on
          // mobile data gets a plain warning, then plays here.
          const onWifi = await isWifiConnected().catch(() => true)
          if (!onWifi && (release.size_bytes ?? 0) > 3 * 1024 * 1024 * 1024) {
            showToast('Large file on mobile data — playing in Playora')
          }
          // Move torrent startup into background pill immediately so user can keep browsing!
          setBgTorrent({
            title: baseReq.title,
            ready: false,
            streamUrl: null,
            subtitleUrl: subUrl,
            provider: release.provider,
            subjectId: baseReq.subject_id,
            coverUrl: baseReq.cover_url,
            mediaType: baseReq.media_type,
            year: baseReq.year,
            season: se,
            episode: ep,
            resumeSeconds: hist?.progress_seconds ?? null,
            nextSeason: neighbours.next?.season ?? null,
            nextEpisode: neighbours.next?.episode ?? null,
            prevSeason: neighbours.prev?.season ?? null,
            prevEpisode: neighbours.prev?.episode ?? null,
          })
          setSourcesSheetOpen(false)
          showToast('Searching in the background…')
          const gen = ++torrentGenRef.current
          const tSubjectId = baseReq.subject_id
          void startTorrentStream(rawUrl, {
            fileIdx: release.file_idx ?? null,
            season: se || null,
            episode: ep || null,
            resumeSeconds: hist?.progress_seconds ?? null,
          })
            .then((info) => {
              if (gen !== torrentGenRef.current) return
              setBgTorrent((cur) =>
                cur && cur.subjectId === tSubjectId && cur.season === se && cur.episode === ep
                  ? {
                      ...cur,
                      ready: true,
                      streamUrl: info.stream_url,
                      subtitleUrl: cur.subtitleUrl ?? info.subtitle_url,
                    }
                  : cur,
              )
              showToast('Torrent ready — tap Play')
            })
            .catch((err) => {
              if (gen !== torrentGenRef.current) return
              clearTorrentUi(false)
              const next = rankReleases(allReleases(), {
                hasCaptions: (activeStreams?.subtitles.length ?? 0) > 0,
                ...runtimeScoreOpts(details?.duration, isSeriesMedia(details, selectedItem)),
              }).find((r) => !playTriedRef.current.has(`${r.release.provider}:${r.release.filename}`))
              if (next) {
                showToast(`Switched to ${providerLabel(next.release.provider)}`)
                void handlePlayRef.current?.(next.release)
              } else {
                showToast(String(err))
              }
            })
          return true
        }
        // Non-torrent play: any background torrent pill/strip from a
        // previous title is stale — clear it and stop its stream.
        // In-player next to a direct source must also stop the old
        // episode's torrent promptly: left running it keeps eating
        // bandwidth while the new episode buffers (2026-12-30).
        if (bgTorrentRef.current) clearTorrentUi(true)
        else if (inPlayer) void stopTorrentStream().catch(() => {})
        await playMedia({
          ...baseReq,
          release,
          direct_url: null,
          subtitle_url: subUrl,
        })
        onLaunched()
        return true
      } catch (e) {
        // Never a dead error: fall back to the next working source.
        const next = rankReleases(allReleases(), {
          hasCaptions: (activeStreams?.subtitles.length ?? 0) > 0,
          ...runtimeScoreOpts(details?.duration, isSeriesMedia(details, selectedItem)),
        }).find((r) => !playTriedRef.current.has(`${r.release.provider}:${r.release.filename}`))
        if (next && playTriedRef.current.size < 5) {
          if (!inPlayer) {
            showToast(`Switched to ${providerLabel(next.release.provider)}`)
            setSwitchNote(`Switched to ${providerLabel(next.release.provider)}`)
          }
          return (await playInternalRef.current?.(next.release, opts)) ?? false
        }
        if (!inPlayer) showToast(String(e))
        return false
      }
    },
    [
      selectedItem,
      details,
      streams,
      alternatives,
      selectedSeason,
      selectedEpisode,
      selectedSubtitleUrl,
      history,
      playerPrefs,
      inTauri,
      loadStreams,
      showToast,
      refreshLibrary,
      startSession,
      touchSession,
      preferredFor,
    ],
  )
  playInternalRef.current = playInternal

  // Play entry (direct streams and magnet torrents). The preparing
  // guard + label are set synchronously on the first tap, before any
  // await: Play spins instantly and duplicate taps do nothing. The
  // sources sheet stays open while preparing; playInternal closes it
  // on a successful launch and leaves it open on final failure.
  const handlePlay = useCallback(
    async (pickedRelease?: Release) => {
      if (!selectedItem || !inTauri) return
      if (playPreparingRef.current) return
      playPreparingRef.current = true
      clearLocalQueue()
      endSession()
      const initial =
        pickedRelease ??
        currentPreferred?.release ??
        (streams
          ? (bestRelease(
              [...streams.releases, ...alternatives.flatMap((a) => a.releases)],
              { hasCaptions: streams.subtitles.length > 0, ...runtimeScoreOpts(details?.duration, isSeriesMedia(details, selectedItem)) },
            ) ?? undefined)
          : undefined)
      setPlayPreparing({
        label: preparingLabel(initial),
        releaseKey: initial ? releaseKeyOf(initial) : null,
      })
      try {
        await playInternal(pickedRelease, { sessionMode: 'new' })
      } finally {
        playPreparingRef.current = false
        setPlayPreparing(null)
      }
    },
    [
      selectedItem,
      inTauri,
      streams,
      alternatives,
      playInternal,
      clearLocalQueue,
      endSession,
      currentPreferred,
    ],
  )

  handlePlayRef.current = handlePlay

  // Manual source pick from the sheet: record it as his preference
  // (exact title/episode + general shape), then play it inbuilt.
  // Tapping the pinned Best row clears the exact preference instead.
  const handlePickSource = useCallback(
    (rel: Release, isBest: boolean) => {
      if (!selectedItem) return
      const isSeries = isSeriesMedia(details, selectedItem)
      const key = sourcePrefKey(
        selectedItem.id.value,
        isSeries ? selectedSeason : 0,
        isSeries ? Math.max(1, selectedEpisode) : 0,
      )
      if (isBest) {
        if (sourcePrefs.exact[key]) {
          const exact = { ...sourcePrefs.exact }
          delete exact[key]
          updateSourcePrefs({ ...sourcePrefs, exact })
        }
      } else {
        const pref = prefOfRelease(rel)
        updateSourcePrefs({
          exact: { ...sourcePrefs.exact, [key]: pref },
          general: pref,
        })
        showToast('Saved as your pick')
      }
      void handlePlay(rel)
    },
    [
      selectedItem,
      details,
      selectedSeason,
      selectedEpisode,
      sourcePrefs,
      updateSourcePrefs,
      showToast,
      handlePlay,
    ],
  )

  // Back to auto Best: clear the exact pick for this title/episode,
  // and the general shape too when that is what is being applied.
  const handleUseBest = useCallback(() => {
    if (!selectedItem) return
    const isSeries = isSeriesMedia(details, selectedItem)
    const key = sourcePrefKey(
      selectedItem.id.value,
      isSeries ? selectedSeason : 0,
      isSeries ? Math.max(1, selectedEpisode) : 0,
    )
    const exact = { ...sourcePrefs.exact }
    const hadExact = Boolean(exact[key])
    delete exact[key]
    updateSourcePrefs({
      exact,
      general: hadExact ? sourcePrefs.general : null,
    })
    showToast('Back to Best')
  }, [
    selectedItem,
    details,
    selectedSeason,
    selectedEpisode,
    sourcePrefs,
    updateSourcePrefs,
    showToast,
  ])

  // Streams + alternatives for one episode. Alternatives get only a
  // short grace once streams already offer something playable —
  // waiting the full 8s race before playing anything was the main
  // in-player Next delay (detail Play never waits: it uses whatever
  // loaded while browsing). No playable streams = wait longer, a
  // manual preference may live in alternatives = medium grace.
  // Late alternatives still merge into the sheet state.
  const fetchEpisodePool = useCallback(
    async (se: number, ep: number, silent: boolean) => {
      const cleanAlts = (alts: SwitchCandidate[]) =>
        alts
          .map((a) => ({ ...a, releases: withoutPreviews(a.releases) }))
          .filter((a) => a.releases.length > 0)
      const altPromise = findAlternatives(
        details?.title ?? selectedItem?.title ?? '',
        details?.year ?? selectedItem?.year ?? null,
        details?.media_type ?? selectedItem?.media_type ?? 'series',
        se,
        ep,
        details?.alt_titles ?? selectedItem?.alt_titles ?? [],
      )
        .then((r) => r.candidates)
        .catch(() => [] as SwitchCandidate[])
      if (!silent) {
        void altPromise.then((alts) => {
          const s = sessionRef.current
          const matches =
            s &&
            ((s.season === se && s.episode === ep) ||
              (s.pendingTarget?.season === se && s.pendingTarget?.episode === ep))
          if (!matches) return
          setAlternatives((prev) => {
            const merged = [...prev]
            for (const a of cleanAlts(alts)) {
              const i = merged.findIndex((x) => x.provider === a.provider)
              if (i >= 0) merged[i] = a
              else merged.push(a)
            }
            return merged
          })
        })
      }
      const streamsPromise: Promise<StreamsResponse | null> = silent
        ? selectedItem
          ? getEpisodeStreams(
              details?.id.provider ?? selectedItem.id.provider,
              details?.id.value ?? selectedItem.id.value,
              se,
              ep,
              details?.dubs?.map((x) => x.subject_id) ?? [],
              {
                title: details?.title ?? selectedItem.title,
                year: details?.year ?? selectedItem.year,
                mediaType: details?.media_type ?? selectedItem.media_type,
                autoSwitch: settings?.auto_switch ?? true,
                altTitles: details?.alt_titles ?? selectedItem.alt_titles ?? [],
              },
            )
              .then((r) => ({ ...r, releases: withoutPreviews(r.releases) }))
              .catch(() => null)
          : Promise.resolve(null)
        : loadStreams(selectedItem ?? undefined, details, se, ep, false)
      const res = await streamsPromise
      const hasManual =
        Boolean(
          selectedItem &&
            sourcePrefs.exact[sourcePrefKey(selectedItem.id.value, se, Math.max(1, ep))],
        ) || Boolean(sourcePrefs.general)
      const graceMs =
        (res?.releases.length ?? 0) > 0 ? (hasManual ? 4000 : 1500) : 8000
      const altsRaw = await Promise.race([
        altPromise,
        new Promise<SwitchCandidate[]>((resolve) => {
          window.setTimeout(() => resolve([]), graceMs)
        }),
      ])
      const alts = cleanAlts(altsRaw)
      for (const a of res?.alternatives ?? []) {
        if (a.provider === res?.served_by) continue
        const clean = { ...a, releases: withoutPreviews(a.releases) }
        if (clean.releases.length === 0) continue
        if (!alts.some((x) => x.provider === clean.provider)) alts.push(clean)
      }
      const pool = [...(res?.releases ?? []), ...alts.flatMap((a) => a.releases)]
      return { res, alts, pool }
    },
    [selectedItem, details, loadStreams, settings?.auto_switch, sourcePrefs],
  )

  const poolCacheKey = useCallback(
    (se: number, ep: number) =>
      selectedItem
        ? `${selectedItem.id.provider}:${selectedItem.id.value}:${se}:${ep}`
        : null,
    [selectedItem],
  )

  // Prefetch the next episode's pool while this one plays, so Next /
  // auto-next tap is instant like detail Play. Metadata only.
  const prefetchEpisodePool = useCallback(
    (se: number, ep: number) => {
      const key = poolCacheKey(se, ep)
      if (!key || !inTauri) return
      const hit = episodePoolCacheRef.current.get(key)
      if (hit && Date.now() - hit.at < 10 * 60 * 1000) return
      const promise = fetchEpisodePool(se, ep, true)
      // A failed/empty prefetch must not poison Next for 10 minutes.
      void promise.then((p) => {
        if (p.pool.length === 0 && episodePoolCacheRef.current.get(key)?.promise === promise)
          episodePoolCacheRef.current.delete(key)
      })
      episodePoolCacheRef.current.set(key, { at: Date.now(), promise })
    },
    [poolCacheKey, inTauri, fetchEpisodePool],
  )

  const loadEpisodePool = useCallback(
    async (se: number, ep: number) => {
      setSelectedSeason(se)
      setSelectedEpisode(ep)
      setStreams(null)
      setAlternatives([])
      const key = poolCacheKey(se, ep)
      const hit = key ? episodePoolCacheRef.current.get(key) : undefined
      if (hit && Date.now() - hit.at < 10 * 60 * 1000) {
        const cached = await hit.promise
        if (cached.pool.length > 0) {
          setStreams(cached.res)
          setAlternatives(cached.alts)
          return cached
        }
        if (key) episodePoolCacheRef.current.delete(key)
      }
      const fresh = await fetchEpisodePool(se, ep, false)
      if (key && fresh.pool.length > 0)
        episodePoolCacheRef.current.set(key, {
          at: Date.now(),
          promise: Promise.resolve(fresh),
        })
      setAlternatives(fresh.alts)
      return fresh
    },
    [poolCacheKey, fetchEpisodePool],
  )

  // Resolve a target episode and swap it into the open player.
  // resetTried: new episode / manual Retry start with a clean slate;
  // playback-failure fallback keeps the tried set so it moves on to
  // the next untried source. On failure the player shows the error
  // (episodeLoadFailed) and pendingTarget keeps the target for Retry.
  const resolveInPlayer = useCallback(
    async (
      target: { season: number; episode: number },
      session: PlaybackSession,
      resetTried: boolean,
    ) => {
      session.resolving = true
      session.pendingTarget = target
      session.retryArmed = false
      const sameEpisode =
        target.season === session.season && target.episode === session.episode
      // A background instant-upgrade for the old episode must never
      // swap/stop anything once Next is resolving.
      if (!sameEpisode) upgradeGenRef.current++
      try {
        if (resetTried) {
          playTriedRef.current = new Set()
          session.failureAttempts = 0
        }
        const { res, alts, pool } = await loadEpisodePool(target.season, target.episode)
        // Session ended/replaced while loading (backed out, new play):
        // do not relaunch the player behind the user's back.
        if (sessionRef.current !== session) return
        const untried = pool.filter(
          (r) => !playTriedRef.current.has(`${r.provider}:${r.filename}`),
        )
        const prefChoice = preferredFor(untried, target.season, target.episode)
        const best =
          prefChoice?.release ??
          bestRelease(untried, { hasCaptions: (res?.subtitles.length ?? 0) > 0, ...runtimeScoreOpts(details?.duration, isSeriesMedia(details, selectedItem)) })
        if (!best) throw new Error('no-source')
        const subtitle = res?.subtitles[0]?.url ?? null
        setSelectedSubtitleUrl(subtitle)
        const ok = await playInternal(best, {
          season: target.season,
          episode: target.episode,
          streamsOverride: res,
          alternativesOverride: alts,
          subtitleOverride: subtitle,
          inPlayer: true,
          // Best is auto, not a tap: instant-start upgrade applies
          // to in-player Next exactly like detail Play. Only his
          // manual preference blocks it.
          autoPicked: true,
          manualPick: Boolean(prefChoice),
          sessionMode: sameEpisode ? 'fallback' : 'advance',
        })
        if (!ok) throw new Error('launch-failed')
        session.pendingTarget = null
      } catch {
        if (sessionRef.current !== session) return
        // Plain words only — never a raw player error code. The
        // session + pending target stay so in-player Retry re-runs
        // this exact target (fresh, tried set cleared).
        void episodeLoadFailed(
          sameEpisode
            ? 'No working source found for this episode. Check your connection and try again.'
            : `No working source found for S${target.season} E${target.episode}. Check your connection and try again.`,
        ).catch(() => {})
      } finally {
        session.resolving = false
      }
    },
    [loadEpisodePool, playInternal, preferredFor],
  )

  // Playback failed inside the player (e.g. HTTP 403 at 00:00): the
  // player stays open showing "Trying another source…". Fresh
  // re-resolve, then best untried release/provider, launched in place.
  // After 5 failed fallbacks the player gets the plain error + Retry.
  const fallbackCurrentEpisode = useCallback(
    async (session: PlaybackSession) => {
      if (session.failureAttempts >= 5) {
        session.pendingTarget = { season: session.season, episode: session.episode }
        session.retryArmed = false
        void episodeLoadFailed(
          'No working source found for this episode. Check your connection and try again.',
        ).catch(() => {})
        return
      }
      session.failureAttempts++
      await resolveInPlayer(
        { season: session.season, episode: session.episode },
        session,
        false,
      )
    },
    [resolveInPlayer],
  )

  // Latest closures for the session poll (interval stays stable).
  const sessionActionsRef = useRef({
    resolveInPlayer,
    fallbackCurrentEpisode,
    neighbours: (se: number, ep: number) => episodeNeighbours(details, se, ep),
    prefetchEpisodePool,
    autoNext: true,
  })
  sessionActionsRef.current = {
    resolveInPlayer,
    fallbackCurrentEpisode,
    neighbours: (se: number, ep: number) => episodeNeighbours(details, se, ep),
    prefetchEpisodePool,
    autoNext: playerPrefs?.auto_next ?? true,
  }

  // Streaming session poll: next/prev/auto-next and playback failures
  // are resolved inside the player (stays landscape, never bounces to
  // the detail page). Ends when the player is closed, the detail is
  // closed, or a new play replaces it.
  useEffect(() => {
    if (!inTauri || !sessionRef.current) return
    const gen = sessionGen
    const tick = async () => {
      const s = sessionRef.current
      if (!s || s.gen !== gen) return
      let st
      try {
        st = await getPlayerState()
      } catch {
        return
      }
      if (sessionRef.current !== s) return
      const now = Date.now()
      const age = now - s.startedAt
      // Re-arm handled flags once the player reports them cleared.
      if (!st.next_requested) s.handledNextKey = null
      if (!st.prev_requested) s.handledPrevKey = null
      if (!st.ended) s.handledEndedKey = null
      if (!st.playback_failed) s.handledFailedKey = null
      if (!st.next_requested && !st.prev_requested) {
        s.handledRetryKey = null
        if (s.pendingTarget) s.retryArmed = true
      }
      if (
        st.position_seconds > 0 ||
        (!st.ended &&
          !st.closed &&
          !st.next_requested &&
          !st.prev_requested &&
          !st.playback_failed)
      ) {
        s.seenActive = true
      }
      if (s.resolving) {
        // Backing out mid-resolve ends the session; resolveInPlayer
        // checks the session before relaunching.
        if (st.closed && (s.seenActive || age > 2500)) endSession()
        return
      }
      const actions = sessionActionsRef.current
      // Prefetch next episode's sources during playback (once
      // actually watching, or near the end for auto-next) so the
      // Next tap starts from a warm pool like detail Play does.
      if (
        s.seenActive &&
        !st.closed &&
        !st.ended &&
        (st.position_seconds > 20 ||
          (st.duration_seconds > 0 &&
            st.duration_seconds - st.position_seconds < 300))
      ) {
        const nextEp = actions.neighbours(s.season, s.episode).next
        if (nextEp) actions.prefetchEpisodePool(nextEp.season, nextEp.episode)
      }
      // Playback failure first, even before seen-active (403 at
      // 00:00). Only a short grace for the flag reset on new intent;
      // the handled key is per-launch so a relaunch failing again is
      // a new occurrence.
      if (st.playback_failed && age > 700) {
        const key = `failed:${s.startedAt}`
        if (s.handledFailedKey !== key) {
          s.handledFailedKey = key
          void actions.fallbackCurrentEpisode(s)
          return
        }
        // Already handled for this launch: fall through so an
        // in-player Retry (request flag) still gets through even if
        // the failure flag stays set in the error state.
      }
      // Ignore stale next/prev/ended/closed flags right after launch.
      if (age < 2000) return
      // In-player Retry re-sets the request flag: re-run the pending
      // target fresh (tried set cleared inside resolveInPlayer).
      if (s.pendingTarget && s.retryArmed && (st.next_requested || st.prev_requested)) {
        const key = `retry:${s.pendingTarget.season}:${s.pendingTarget.episode}:${s.startedAt}`
        if (s.handledRetryKey !== key) {
          s.handledRetryKey = key
          void actions.resolveInPlayer(s.pendingTarget, s, true)
        }
        return
      }
      if (st.next_requested) {
        const target = actions.neighbours(s.season, s.episode).next
        const key = `next:${s.season}:${s.episode}:${s.startedAt}`
        if (target && s.handledNextKey !== key) {
          s.handledNextKey = key
          void actions.resolveInPlayer(target, s, true)
          return
        }
      }
      if (st.prev_requested) {
        const target = actions.neighbours(s.season, s.episode).prev
        const key = `prev:${s.season}:${s.episode}:${s.startedAt}`
        if (target && s.handledPrevKey !== key) {
          s.handledPrevKey = key
          void actions.resolveInPlayer(target, s, true)
          return
        }
      }
      if (st.ended && actions.autoNext) {
        const target = actions.neighbours(s.season, s.episode).next
        const key = `ended:${s.season}:${s.episode}:${s.startedAt}`
        if (target && s.handledEndedKey !== key) {
          s.handledEndedKey = key
          void actions.resolveInPlayer(target, s, true)
          return
        }
      }
      if (st.closed && (s.seenActive || age > 2500)) {
        endSession()
      }
    }
    // 500ms: a 1s poll added up to a second of dead time between
    // tapping Next and anything happening.
    const id = window.setInterval(() => void tick(), 500)
    return () => window.clearInterval(id)
  }, [inTauri, sessionGen, endSession])

  // Resume from history
  const handleResumeHistory = useCallback(
    (h: UiHistoryItem) => {
      void openDetail(
        {
          id: { provider: h.provider as ProviderKind, value: h.subject_id },
          title: h.title,
          media_type: h.stype === 2 ? 'series' : 'movie',
          year: h.release_year || null,
          poster_url: h.cover_url,
          season_count: null,
        },
        h.season || undefined,
        h.episode || undefined,
      )
    },
    [openDetail],
  )

  // Toggle favorite
  const isFavorited = Boolean(
    selectedItem &&
      favorites.some((f) => f.subject_id === selectedItem.id.value),
  )

  const handleToggleFavorite = useCallback(async () => {
    if (!details || !inTauri) return
    try {
      const added = await toggleFavorite(details.id.provider, details)
      const favs = await getFavorites()
      setFavorites(favs)
      showToast(added ? 'Saved to Library' : 'Removed from Library')
    } catch (e) {
      showToast(String(e))
    }
  }, [details, inTauri, showToast])

  // Download confirmed from the options sheet (slide-to-download).
  // Instant add: the sheet has already closed; the current episode's
  // entry is created immediately (backend returns it at once, status
  // Preparing), other ticked episodes are fetched + added in the
  // background. Every start carries subject/year/media_type and
  // ranked downloadable fallbacks (HLS/DASH excluded) so the backend
  // can re-resolve and cascade instead of failing on a stale link.
  const handleDownloadChoice = useCallback(
    (choice: DownloadChoice) => {
      if (!selectedItem || !inTauri) return
      const series = isSeriesMedia(details, selectedItem)
      const title = details?.title ?? selectedItem.title
      const cover = details?.poster_url ?? selectedItem.poster_url
      const year = details?.year ?? selectedItem.year
      const mediaType = series
        ? details?.media_type === 'anime' || selectedItem.media_type === 'anime'
          ? 'anime'
          : 'series'
        : (details?.media_type ?? selectedItem.media_type)
      const currentSeason = series
        ? Math.max(1, downloadSheet?.season ?? selectedSeason)
        : 0
      const currentEpisode = series
        ? Math.max(1, downloadSheet?.episode ?? selectedEpisode)
        : 0
      const rawEpisodes = series
        ? choice.episodes.length > 0
          ? choice.episodes
          : [{ season: currentSeason, number: currentEpisode }]
        : [{ season: 0, number: 0 }]
      const episodes = [
        ...new Map(
          rawEpisodes.map((e) => {
            const ep = series
              ? { season: Math.max(1, e.season), number: Math.max(1, e.number) }
              : { season: 0, number: 0 }
            return [`${ep.season}:${ep.number}`, ep] as const
          }),
        ).values(),
      ]

      const subjectFor = (
        rel: Release,
        candidates: SwitchCandidate[],
        servedId: string | null | undefined,
      ) =>
        candidates.find((a) => a.provider === rel.provider)?.details.id.value ??
        servedId ??
        details?.id.value ??
        selectedItem.id.value
      const fallbacksFor = (rel: Release, pool: Release[]) =>
        rankReleases(pool, {
          forDownload: true,
          preferredQuality: rel.quality,
          preferredLanguage: rel.language,
          ...runtimeScoreOpts(details?.duration, series),
        })
          .map((r) => r.release)
          .filter(
            (r) =>
              !(
                r.provider === rel.provider &&
                r.filename === rel.filename &&
                (r.size_bytes ?? 0) === (rel.size_bytes ?? 0)
              ),
          )
          .slice(0, 5)
      const startOne = async (
        ep: { season: number; number: number },
        rel: Release,
        pool: Release[],
        candidates: SwitchCandidate[],
        servedId: string | null | undefined,
      ) => {
        await startDownload({
          provider: rel.provider,
          title,
          is_series: series,
          season: ep.season,
          episode: ep.number,
          release: rel,
          cover_url: cover,
          subject_id: subjectFor(rel, candidates, servedId),
          year,
          media_type: mediaType,
          fallbacks: fallbacksFor(rel, pool),
        })
        void getDownloads().then(applyDownloads).catch(() => {})
      }

      showToast('Added to Downloads')
      setLibraryTab('downloads')
      let failures = 0
      const noteFailure = () => {
        failures++
        showToast(
          failures === 1
            ? 'One download could not be added — try another source'
            : `${failures} downloads could not be added`,
        )
      }

      const current = episodes.find(
        (e) => e.season === currentSeason && e.number === currentEpisode,
      )
      const rest = episodes.filter((e) => e !== current)
      if (current) {
        const pool = [
          ...(streams?.releases ?? []),
          ...alternatives.flatMap((a) => a.releases),
        ]
        void startOne(current, choice.release, pool, alternatives, streams?.served_id).catch(
          noteFailure,
        )
      }
      if (rest.length > 0) {
        void (async () => {
          for (const ep of rest) {
            try {
              const res = await getEpisodeStreams(
                details?.id.provider ?? selectedItem.id.provider,
                details?.id.value ?? selectedItem.id.value,
                ep.season,
                ep.number,
                details?.dubs?.map((x) => x.subject_id) ?? [],
                { title, year, mediaType, autoSwitch: true },
              )
              const pool = [
                ...res.releases,
                ...res.alternatives.flatMap((a) => a.releases),
              ]
              const rel = bestRelease(pool, {
                forDownload: true,
                preferredQuality: choice.release.quality,
                preferredLanguage: choice.release.language,
                hasCaptions: res.subtitles.length > 0,
                ...runtimeScoreOpts(details?.duration, series),
              })
              if (!rel) {
                noteFailure()
                continue
              }
              await startOne(ep, rel, pool, res.alternatives, res.served_id)
            } catch {
              noteFailure()
            }
          }
          void getDownloads().then(applyDownloads).catch(() => {})
        })()
      }
    },
    [
      selectedItem,
      details,
      inTauri,
      showToast,
      downloadSheet,
      selectedSeason,
      selectedEpisode,
      streams,
      alternatives,
      applyDownloads,
    ],
  )

  // Play a finished download. A bunch episode carries the sorted
  // completed queue; polling the player state auto-plays the next
  // episode on ended / next_requested, and backing out (closed
  // without ended) clears the queue.
  const playDownloadAt = useCallback(
    async (items: UiDownloadItem[], index: number) => {
      endSession()
      const item = items[index]
      if (!item) {
        clearLocalQueue()
        return
      }
      if (!item.path) {
        clearLocalQueue()
        showToast('Downloaded file not found')
        return
      }
      const gen = ++localQueueGenRef.current
      if (bgTorrentRef.current) clearTorrentUi(true)
      localQueueSeenActiveRef.current = false
      setLocalQueue({ items, index, startedAt: Date.now() })
      const next = items[index + 1]
      const prev = items[index - 1]
      try {
        await playMedia({
          player: settings?.default_player ?? 'builtin',
          provider: 'moviebox',
          subject_id: item.id,
          title: item.title,
          cover_url: item.cover_url,
          media_type: item.is_series || item.season > 0 ? 'series' : 'movie',
          year: null,
          season: item.season,
          episode: item.episode,
          release: null,
          direct_url: item.path,
          subtitle_url: null,
          auto_next: playerPrefs?.auto_next ?? true,
          captions_enabled: playerPrefs?.captions_enabled ?? true,
          caption_theme: playerPrefs?.caption_theme ?? 'default',
          caption_size: playerPrefs?.caption_size ?? 100,
          brightness: playerPrefs?.brightness ?? -1,
          volume: playerPrefs?.volume ?? 1,
          speed: playerPrefs?.speed ?? 1,
          aspect: playerPrefs?.aspect ?? 'fit',
          quality: playerPrefs?.quality ?? 'auto',
          next_season: next?.season ?? null,
          next_episode: next?.episode ?? null,
          prev_season: prev?.season ?? null,
          prev_episode: prev?.episode ?? null,
        })
        void refreshLibrary()
      } catch (e) {
        if (gen === localQueueGenRef.current) {
          clearLocalQueue()
          showToast(String(e))
        }
      }
    },
    [playerPrefs, showToast, refreshLibrary, clearLocalQueue, endSession],
  )

  const handlePlayDownload = useCallback(
    (item: UiDownloadItem, queue: UiDownloadItem[]) => {
      const items = queue.length > 0 ? queue : [item]
      const index = Math.max(
        0,
        items.findIndex((q) => q.id === item.id && q.path === item.path),
      )
      void playDownloadAt(items, index)
    },
    [playDownloadAt],
  )

  useEffect(() => {
    if (!inTauri || !localQueue) return
    const gen = localQueueGenRef.current
    const { items, index, startedAt } = localQueue
    const id = window.setInterval(() => {
      void getPlayerState()
        .then((st) => {
          if (gen !== localQueueGenRef.current) return
          // Ignore stale ended/closed from the previous player session
          // until this one has actually been seen playing.
          if (Date.now() - startedAt < 2000) return
          if (!st.ended && !st.closed && !st.next_requested && !st.prev_requested) {
            localQueueSeenActiveRef.current = true
            return
          }
          if (!localQueueSeenActiveRef.current) return
          if (st.next_requested || st.ended) {
            if (index + 1 < items.length) void playDownloadAt(items, index + 1)
            else clearLocalQueue()
          } else if (st.prev_requested) {
            if (index > 0) void playDownloadAt(items, index - 1)
            else clearLocalQueue()
          } else if (st.closed) {
            clearLocalQueue()
          }
        })
        .catch(() => {})
    }, 1000)
    return () => window.clearInterval(id)
  }, [inTauri, localQueue, playDownloadAt, clearLocalQueue])

  // Scroll handler — drives the signature LEFT-SQUEEZING navbar + collapsing Detail bar
  const handleScroll = useCallback(() => {
    const el = scrollRef.current
    if (!el) return
    const y = el.scrollTop
    const last = lastScrollYRef.current
    const delta = y - last
    if (selectedItem) {
      const scrolled = y > 150
      if (scrolled !== detailScrolled) setDetailScrolled(scrolled)
    } else if (detailScrolled) {
      setDetailScrolled(false)
    }
    if (y < 55) {
      if (dockSqueezed) setDockSqueezed(false)
    } else if (delta > 16 && y > 85) {
      if (!dockSqueezed) setDockSqueezed(true)
    } else if (delta < -16) {
      if (dockSqueezed) setDockSqueezed(false)
    }
    lastScrollYRef.current = y
  }, [selectedItem, detailScrolled, dockSqueezed])

  // Explore grid items (Home absorbs Browse; filter only, no swipe)
  const displayedBrowseItems = useMemo(() => {
    const base = browseFilter === 'anime' ? animeItems : browseItems
    if (browseFilter === 'movie') return base.filter((i) => i.media_type === 'movie')
    if (browseFilter === 'series') return base.filter((i) => i.media_type === 'series')
    return base
  }, [browseFilter, browseItems, animeItems])

  // Android hardware Back: confirm > download sheet > sources > search >
  // saved > detail > tab > home > exit.
  useEffect(() => {
    const trapped =
      Boolean(confirmReq) ||
      Boolean(downloadSheet) ||
      sourcesSheetOpen ||
      searchOpen ||
      savedOpen ||
      Boolean(selectedItem) ||
      activeTab !== 'home'
    if (trapped && !backTrapRef.current) {
      window.history.pushState({ playoraTrap: true }, '')
      backTrapRef.current = true
    } else if (!trapped && backTrapRef.current) {
      backTrapRef.current = false
      programmaticBackRef.current = true
      window.history.back()
    }
  }, [confirmReq, downloadSheet, sourcesSheetOpen, searchOpen, savedOpen, selectedItem, activeTab])

  useEffect(() => {
    const onPop = () => {
      if (programmaticBackRef.current) {
        programmaticBackRef.current = false
        backTrapRef.current = false
        return
      }
      backTrapRef.current = false
      if (confirmReq) {
        setConfirmReq(null)
      } else if (downloadSheet) {
        setDownloadSheet(null)
      } else if (sourcesSheetOpen) {
        setSourcesSheetOpen(false)
      } else if (searchOpen) {
        setSearchOpen(false)
        setQuery('')
      } else if (savedOpen) {
        setSavedOpen(false)
      } else if (selectedItem) {
        closeDetail()
      } else if (activeTab !== 'home') {
        setActiveTab('home')
        setDockSqueezed(false)
        if (scrollRef.current) scrollRef.current.scrollTop = 0
      }
    }
    window.addEventListener('popstate', onPop)
    return () => window.removeEventListener('popstate', onPop)
  }, [confirmReq, downloadSheet, sourcesSheetOpen, searchOpen, savedOpen, selectedItem, activeTab, closeDetail])

  return (
    <div className="h-dvh w-full bg-[#07080b] text-[#f4f4f6] flex flex-col overflow-hidden">
      <div
        ref={scrollRef}
        onScroll={handleScroll}
        className="flex-1 overflow-y-auto overflow-x-clip overscroll-y-contain scroll-smooth"
      >
        {selectedItem ? (
          <DetailScreen
            item={selectedItem}
            details={details}
            detailsLoading={detailsLoading}
            scrolled={detailScrolled}
            isFavorited={isFavorited}
            selectedSeason={selectedSeason}
            selectedEpisode={selectedEpisode}
            streams={streams}
            streamsLoading={streamsLoading}
            streamsError={streamsError}
            switchNote={switchNote}
            alternatives={alternatives}
            alternativesLoading={alternativesLoading}
            alternativesUnreachable={alternativesUnreachable}
            selectedSubtitleUrl={selectedSubtitleUrl}
            torrentStatus={torrentStatus}
            playPreparing={playPreparing}
            onSelectEpisode={(se, ep) => {
              setSelectedSeason(se)
              setSelectedEpisode(ep)
              setStreams(null)
              setAlternatives([])
              // Preload streams immediately for the newly selected episode
              if (selectedItem) {
                void loadStreams(selectedItem, details, se, ep, true)
              }
            }}
            onToggleFavorite={() => void handleToggleFavorite()}
            onBack={closeDetail}
            onLoadStreams={() => void loadStreams(undefined, undefined, undefined, undefined, true)}
            onPlay={() => void handlePlay()}
            selectedRelease={currentPreferred?.release ?? null}
            manualPickKind={currentPreferred?.kind ?? null}
            onPickSource={handlePickSource}
            onUseBest={handleUseBest}
            onOpenDownload={(preselected, se, ep) => {
              setSelectedSeason(se)
              setSelectedEpisode(ep)
              setDownloadSheet({ preselected, season: se, episode: ep })
              if (!streams) void loadStreams(selectedItem, details, se, ep, true)
            }}
            onSelectSubtitle={setSelectedSubtitleUrl}
            onOpenSourcesSheet={handleOpenSourcesSheet}
            sourcesSheetOpen={sourcesSheetOpen}
            onCloseSourcesSheet={() => setSourcesSheetOpen(false)}
          />
        ) : savedOpen ? (
          <SavedScreen
            favorites={favorites}
            onBack={() => setSavedOpen(false)}
            onOpenItem={(item) => void openDetail(item)}
            onRemoveSaved={(fav) => {
              if (!inTauri) return
              void getMediaDetails(fav.provider as ProviderKind, fav.subject_id)
                .then((d) => toggleFavorite(d.id.provider, d))
                .then(() => getFavorites().then(setFavorites))
                .then(() => showToast('Removed from Saved'))
                .catch((e) => showToast(String(e)))
            }}
            requestConfirm={setConfirmReq}
          />
        ) : activeTab === 'home' ? (
          <HomeScreen
            history={history}
            featured={browseItems}
            anime={animeItems}
            exploreItems={displayedBrowseItems}
            filter={browseFilter}
            onFilterChange={setBrowseFilter}
            featuredLoading={browseLoading}
            loadingMore={browseLoadingMore}
            hasMore={browseHasMore}
            notice={browseNotice}
            onRefresh={() => void loadBrowse(1, browseFilter === 'anime', false)}
            onLoadMore={() =>
              void loadBrowse(
                browseFilter === 'anime' ? animePage + 1 : browsePage + 1,
                browseFilter === 'anime',
                true,
              )
            }
            isHeroSaved={Boolean(
              browseItems[0] && favorites.some((f) => f.subject_id === browseItems[0].id.value),
            )}
            onToggleHeroSave={(heroItem) => {
              if (!inTauri) return
              void getMediaDetails(heroItem.id.provider, heroItem.id.value)
                .then((d) => toggleFavorite(d.id.provider, d))
                .then((added) =>
                  getFavorites().then((favs) => {
                    setFavorites(favs)
                    showToast(added ? 'Saved' : 'Removed from Saved')
                  }),
                )
                .catch((e) => showToast(String(e)))
            }}
            onOpenSaved={() => setSavedOpen(true)}
            savedCount={favorites.length}
            onOpenItem={(item) => void openDetail(item)}
            onPrefetchItem={handlePrefetch}
            onCancelPrefetch={handleCancelPrefetch}
            onResumeHistory={handleResumeHistory}
          />
        ) : activeTab === 'library' ? (
          <LibraryScreen
            tab={libraryTab}
            onTabChange={setLibraryTab}
            history={history}
            downloads={downloads}
            localFiles={localFiles}
            onResumeHistory={handleResumeHistory}
            requestConfirm={setConfirmReq}
            onRemoveHistory={(h) => {
              setHistory((prev) =>
                prev.filter(
                  (x) =>
                    !(
                      x.provider === h.provider &&
                      x.subject_id === h.subject_id &&
                      x.season === h.season &&
                      x.episode === h.episode
                    ),
                ),
              )
              void removeHistoryItem(h.provider, h.subject_id, h.season, h.episode)
                .then(() => getHistory().then(setHistory))
                .catch((e) => showToast(String(e)))
            }}
            onPauseDownload={(id) => {
              void pauseDownload(id).then(() => getDownloads().then(applyDownloads)).catch(() => {})
            }}
            onRetryDownload={(id) => {
              void retryDownload(id).then(() => getDownloads().then(applyDownloads)).catch(() => {})
            }}
            onDeleteDownload={(id) => {
              // Optimistic removal + tombstone so a poll can't bring it back.
              deletedDownloadIdsRef.current.add(id)
              setDownloads((prev) => prev.filter((d) => d.id !== id))
              void (async () => {
                // Stop an active download first, then delete, then verify.
                await pauseDownload(id).catch(() => {})
                await deleteDownload(id, true)
                const after = await getDownloads().catch(() => [] as UiDownloadItem[])
                if (after.some((d) => d.id === id)) {
                  await deleteDownload(id, true).catch(() => {})
                }
                await refreshLibrary()
              })().catch((e) => showToast(String(e)))
            }}
            onPlayDownload={handlePlayDownload}
            onDeleteLocalFile={(path) => {
              void deleteLocalFile(path)
                .then(() => getDownloadedLibrary().then(setLocalFiles))
                .catch((e) => showToast(String(e)))
            }}
          />
        ) : (
          <SettingsScreen
            perfPref={perfPref}
            activePerfTier={activePerfTier}
            onPerfPrefChange={handlePerfChange}
            settings={settings}
            onSaveSettings={(activeProvider, autoSwitch) => {
              if (!settings) return
              const updated = { ...settings, active_provider: activeProvider, auto_switch: autoSwitch }
              setSettings(updated)
              void saveSettings(settings.default_player, activeProvider, settings.download_dir, autoSwitch)
                .then(() => showToast('Saved'))
                .catch((e) => showToast(String(e)))
            }}
            playerPrefs={playerPrefs}
            onSavePlayerPrefs={(prefs) => {
              setPlayerPrefs(prefs)
              void savePlayerPrefs(prefs).catch((e) => showToast(String(e)))
            }}
            addons={addons}
            onInstallPreset={(preset) => {
              void installAddonPreset(preset)
                .then((list) => {
                  setAddons(list)
                  showToast('Addon updated')
                })
                .catch((e) => showToast(String(e)))
            }}
            onRemoveAddon={(url) => {
              void removeAddon(url)
                .then((list) => {
                  setAddons(list)
                  showToast('Addon removed')
                })
                .catch((e) => showToast(String(e)))
            }}
            sourceHealth={sourceHealth}
            onRefreshHealth={() => {
              if (!inTauri) return
              void getSourceHealth().then(setSourceHealth).catch(() => {})
            }}
            refreshInfo={refreshInfo}
            refreshMode={refreshMode}
            onSetRefreshMode={(mode) => {
              setRefreshMode(mode)
              void setRefreshRate(mode).catch((e) => showToast(String(e)))
            }}
            updateInfo={updateInfo}
            checkingUpdate={checkingUpdate}
            onCheckUpdate={() => {
              setCheckingUpdate(true)
              void checkAppUpdate(true)
                .then((info) => {
                  setUpdateInfo(info)
                  showToast(info.update_available ? `v${info.latest_version} ready` : 'Up to date')
                })
                .catch((e) => showToast(String(e)))
                .finally(() => setCheckingUpdate(false))
            }}
            onInstallUpdate={() => {
              if (!updateInfo?.apk_url) return
              showToast('Downloading update…')
              void downloadAppUpdate(updateInfo.apk_url, updateInfo.apk_size, updateInfo.sha256_url)
                .then((dl) => installAppUpdate(dl.path))
                .then((res) => showToast(res.message))
                .catch((e) => showToast(String(e)))
            }}
          />
        )}
      </div>

      {/* Bottom pill Home · Library · Settings + search circle (hidden on Detail) */}
      {!selectedItem && !sourcesSheetOpen && !searchOpen && (
        <SqueezingDock
          active={activeTab}
          squeezed={dockSqueezed}
          onSelect={(tab) => {
            setActiveTab(tab)
            setDockSqueezed(false)
            if (scrollRef.current) scrollRef.current.scrollTop = 0
          }}
          onExpand={() => setDockSqueezed(false)}
          onOpenSearch={() => setSearchOpen(true)}
          libraryBadge={
            downloads.filter((d) => /^(download|prepar|wait)/.test(d.status.toLowerCase())).length
          }
          hasTorrentPill={Boolean(bgTorrent)}
        />
      )}

      {/* Background Torrent Finding-Peers / Ready Pill */}
      {bgTorrent && (
        <TorrentFloatingPill
          title={bgTorrent.title}
          ready={bgTorrent.ready}
          formatBytes={(n) => {
            if (!n || n <= 0) return '0 B'
            if (n < 1024) return `${n} B`
            if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`
            return `${(n / (1024 * 1024)).toFixed(1)} MB`
          }}
          onPlayReady={() => {
            if (!bgTorrent.streamUrl) return
            clearLocalQueue()
            endSession()
            const bt = bgTorrent
            clearTorrentUi(false)
            void playMedia({
              player: settings?.default_player ?? 'builtin',
              provider: bt.provider,
              subject_id: bt.subjectId,
              title: bt.title,
              cover_url: bt.coverUrl,
              media_type: bt.mediaType,
              year: bt.year,
              season: bt.season,
              episode: bt.episode,
              release: null,
              direct_url: bt.streamUrl,
              subtitle_url: bt.subtitleUrl,
              resume_seconds: bt.resumeSeconds,
              next_season: bt.nextSeason,
              next_episode: bt.nextEpisode,
              prev_season: bt.prevSeason,
              prev_episode: bt.prevEpisode,
              auto_next: playerPrefs?.auto_next ?? true,
              captions_enabled: playerPrefs?.captions_enabled ?? true,
              caption_theme: playerPrefs?.caption_theme ?? 'default',
              caption_size: playerPrefs?.caption_size ?? 100,
              brightness: playerPrefs?.brightness ?? -1,
              volume: playerPrefs?.volume ?? 1,
              speed: playerPrefs?.speed ?? 1,
              aspect: playerPrefs?.aspect ?? 'fit',
              quality: playerPrefs?.quality ?? 'auto',
            })
              .then(() => {
                startSession(bt.season, bt.episode)
                return refreshLibrary()
              })
              .catch((e) => showToast(String(e)))
          }}
          onStop={() => {
            clearTorrentUi(true)
            showToast('Torrent cancelled')
          }}
        />
      )}

      {/* Search — full-screen, pops out of the search circle */}
      {searchOpen && (
        <SearchOverlay
          query={query}
          onQueryChange={setQuery}
          source={searchSource}
          onSourceChange={(s) => {
            setSearchSource(s)
            // Old source's results must not pose as the new source's.
            setSearchResults([])
            setSearchError(null)
          }}
          results={searchResults}
          searching={searching}
          error={searchError}
          onClose={() => {
            setSearchOpen(false)
            setQuery('')
            setSearchSource('all')
          }}
          onOpenItem={(item) => {
            setSearchOpen(false)
            setQuery('')
            setSearchSource('all')
            void openDetail(item)
          }}
          onPrefetchItem={handlePrefetch}
          onCancelPrefetch={handleCancelPrefetch}
        />
      )}

      {/* Download options sheet — never starts on tap */}
      {downloadSheet && selectedItem && (
        <DownloadSheet
          title={details?.title ?? selectedItem.title}
          isSeries={isSeriesMedia(details, selectedItem)}
          seasons={details?.seasons ?? []}
          initialSeason={
            isSeriesMedia(details, selectedItem)
              ? Math.max(1, downloadSheet.season)
              : downloadSheet.season
          }
          initialEpisode={
            isSeriesMedia(details, selectedItem)
              ? Math.max(1, downloadSheet.episode)
              : downloadSheet.episode
          }
          releases={[...(streams?.releases ?? []), ...alternatives.flatMap((a) => a.releases)]}
          releasesLoading={streamsLoading}
          captionsAvailable={(streams?.subtitles.length ?? 0) > 0}
          preselected={downloadSheet.preselected}
          onClose={() => setDownloadSheet(null)}
          onConfirm={handleDownloadChoice}
        />
      )}

      {confirmReq && (
        <ConfirmDelete request={confirmReq} onCancel={() => setConfirmReq(null)} />
      )}

      {/* Top toast — never eats taps */}

      {toast && (
        <div
          role="status"
          className="fixed top-[max(1rem,env(safe-area-inset-top))] inset-x-4 z-50 flex justify-center pointer-events-none"
        >
          <div className="bc-glass px-4 py-2 rounded-full text-xs font-medium text-white max-w-full truncate">
            {toast}
          </div>
        </div>
      )}
    </div>
  )
}

function dedupeCatalog(items: CatalogItem[]): CatalogItem[] {
  const seen = new Set<string>()
  const out: CatalogItem[] = []
  for (const item of items) {
    const key = `${item.id.provider}:${item.id.value}`
    if (!seen.has(key)) {
      seen.add(key)
      out.push(item)
    }
  }
  return out
}

type SearchSource = 'all' | 'moviebox' | 'fourkhdhub' | 'dramachi' | 'addons'

const SEARCH_SOURCES: { id: SearchSource; label: string }[] = [
  { id: 'all', label: 'All sources' },
  { id: 'moviebox', label: 'MovieBox' },
  { id: 'fourkhdhub', label: '4KHDHub' },
  { id: 'dramachi', label: 'Dramachi' },
  { id: 'addons', label: 'Torrentio / Addons' },
]

function SearchOverlay({
  query,
  onQueryChange,
  source,
  onSourceChange,
  results,
  searching,
  error,
  onClose,
  onOpenItem,
  onPrefetchItem,
  onCancelPrefetch,
}: {
  query: string
  onQueryChange: (q: string) => void
  source: SearchSource
  onSourceChange: (s: SearchSource) => void
  results: CatalogItem[]
  searching: boolean
  error: string | null
  onClose: () => void
  onOpenItem: (item: CatalogItem) => void
  onPrefetchItem: (item: CatalogItem) => void
  onCancelPrefetch: () => void
}) {
  const hasQuery = query.trim().length > 0
  const sourceLabel = SEARCH_SOURCES.find((s) => s.id === source)?.label ?? 'All sources'
  return (
    <div className="bc-search-pop fixed inset-0 z-[55] bg-[#07080b] overflow-y-auto">
      <div className="px-3.5 pt-[max(1rem,env(safe-area-inset-top))] pb-16 space-y-4 max-w-5xl mx-auto">
        <div className="relative">
          <Search className="w-4 h-4 text-zinc-400 absolute left-3.5 top-1/2 -translate-y-1/2 pointer-events-none" />
          <input
            autoFocus
            // type=text, not type=search: WebView adds its own native
            // clear ✕ for type=search, which sat beside ours — two
            // crosses. One ✕ only: clears text, or closes when empty.
            type="text"
            inputMode="search"
            enterKeyHint="search"
            autoComplete="off"
            value={query}
            onChange={(e) => onQueryChange(e.target.value)}
            placeholder={
              source === 'all'
                ? 'Search movies, series, anime…'
                : `Search on ${sourceLabel}…`
            }
            className="w-full h-11 pl-10 pr-11 rounded-full bg-[#14161d] border border-white/12 text-sm text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/25"
          />
          <button
            type="button"
            onClick={() => (hasQuery ? onQueryChange('') : onClose())}
            aria-label={hasQuery ? 'Clear search' : 'Close search'}
            className="absolute right-2 top-1/2 -translate-y-1/2 w-7 h-7 rounded-full flex items-center justify-center text-zinc-400 hover:text-white"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
        {/* Source selector — All by default; pick one to search only there */}
        <div className="flex gap-1.5 overflow-x-auto no-scrollbar -mx-3.5 px-3.5">
          {SEARCH_SOURCES.map((s) => {
            const isActive = s.id === source
            return (
              <button
                key={s.id}
                type="button"
                onClick={() => onSourceChange(s.id)}
                aria-pressed={isActive}
                className={`h-8 px-3 rounded-full text-xs font-medium whitespace-nowrap shrink-0 border transition-colors ${
                  isActive
                    ? 'bg-white text-[#08090c] border-white'
                    : 'bg-white/[0.06] text-zinc-300 border-white/10 hover:text-white'
                }`}
              >
                {s.label}
              </button>
            )
          })}
        </div>
        {error && <p className="text-xs text-rose-300 px-1">{error}</p>}
        {hasQuery ? (
          <div className="space-y-2.5">
            <div className="flex items-center justify-between px-0.5">
              <h2 className="text-xs font-medium uppercase tracking-wider text-zinc-400">
                {searching
                  ? source === 'all'
                    ? 'Searching…'
                    : `Searching ${sourceLabel}…`
                  : source === 'all'
                    ? 'Results'
                    : `Results · ${sourceLabel}`}
              </h2>
              {!searching && <span className="text-xs text-zinc-500">{results.length}</span>}
            </div>
            <PosterGrid
              items={results}
              onOpen={onOpenItem}
              onPrefetch={onPrefetchItem}
              onCancelPrefetch={onCancelPrefetch}
              loading={searching}
              showSource
              emptyText={
                searching
                  ? source === 'all'
                    ? 'Searching providers…'
                    : `Searching ${sourceLabel}…`
                  : source === 'all'
                    ? 'No matches found.'
                    : `No matches on ${sourceLabel}.`
              }
            />
          </div>
        ) : (
          <p className="py-16 text-center text-xs text-zinc-500">
            {source === 'all'
              ? 'Search across MovieBox, 4KHDHub, Dramachi & Torrentio'
              : `Searching only ${sourceLabel} — tap All sources for everywhere`}
          </p>
        )}
      </div>
    </div>
  )
}
