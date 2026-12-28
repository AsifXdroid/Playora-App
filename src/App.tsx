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
  openMagnet,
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
import { bestRelease, rankReleases, withoutPreviews } from './redesign/smartPick'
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

function saveSnapshot(key: string, items: CatalogItem[]) {
  try {
    if (items.length === 0) return
    window.localStorage.setItem(key, JSON.stringify({ at: Date.now(), items: items.slice(0, 60) }))
  } catch {
    // ignore quota errors
  }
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
  const [browseItems, setBrowseItems] = useState<CatalogItem[]>(() => loadSnapshot(BROWSE_SNAPSHOT_KEY))
  const [animeItems, setAnimeItems] = useState<CatalogItem[]>(() => loadSnapshot(ANIME_SNAPSHOT_KEY))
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
  } | null>(null)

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
    setFavorites(favs)
    setHistory(hist)
    applyDownloads(dls)
    setLocalFiles(locals)
  }, [inTauri, applyDownloads])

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
        const fetched = await getMergedBrowseCatalog(page, anime)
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
    [inTauri],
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
      searchMedia(q)
        .then((res) => {
          if (seq === searchSeqRef.current) setSearchResults(res)
        })
        .catch((e) => {
          if (seq === searchSeqRef.current) setSearchError(String(e))
        })
        .finally(() => {
          if (seq === searchSeqRef.current) setSearching(false)
        })
    }, 280)
    return () => window.clearTimeout(timer)
  }, [query, inTauri])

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
    const startedAt = Date.now()
    torrentProgressStore.setElapsed(0)
    const tick = window.setInterval(() => {
      torrentProgressStore.setElapsed(Math.floor((Date.now() - startedAt) / 1000))
      void getTorrentStreamStatus()
        .then((s) => {
          torrentProgressStore.setStatus(s.active ? s : null)
          setTorrentStatus(s.active ? s : null)
        })
        .catch(() => {})
    }, 1000)
    return () => window.clearInterval(tick)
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
      const seq = ++detailSeqRef.current
      setSelectedItem(item)
      setDetails(null)
      setStreams(null)
      setStreamsError(null)
      setAlternatives([])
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
        if (seq === detailSeqRef.current) showToast(`Failed to load details: ${e}`)
      } finally {
        if (seq === detailSeqRef.current) setDetailsLoading(false)
      }
    },
    [inTauri, showToast],
  )

  const closeDetail = useCallback(() => {
    detailSeqRef.current++
    setSelectedItem(null)
    setSourcesSheetOpen(false)
    setDetailScrolled(false)
    setDockSqueezed(false)
  }, [])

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
        )
          .then((alts) => {
            if (seq !== streamSeqRef.current) return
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
          .catch(() => {})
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
          },
        )
        if (seq !== streamSeqRef.current) return null
        // Previews never show; preview-only title with no full option
        // anywhere is removed from browse lists entirely.
        const cleanRes = { ...res, releases: withoutPreviews(res.releases) }
        if (cleanRes.releases.length === 0 && res.no_provider?.preview_only) {
          const drop = (items: CatalogItem[]) =>
            items.filter(
              (i) => !(i.id.provider === target.id.provider && i.id.value === target.id.value),
            )
          setBrowseItems(drop)
          setAnimeItems(drop)
        }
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
        if (seq === streamSeqRef.current) setStreamsError(String(e))
        return null
      } finally {
        if (seq === streamSeqRef.current) setStreamsLoading(false)
      }
    },
    [selectedItem, details, selectedSeason, selectedEpisode, settings?.auto_switch, selectedSubtitleUrl, inTauri],
  )

  loadStreamsRef.current = loadStreams

  const handleOpenSourcesSheet = useCallback(() => {
    setSourcesSheetOpen(true)
    // Already loaded on detail open — opening the sheet must not reload.
    if (!streams) void loadStreams(undefined, undefined, undefined, undefined, true)
  }, [loadStreams, streams])

  // Play handler (supports direct streams and magnet torrents)
  const handlePlay = useCallback(
    async (pickedRelease?: Release) => {
      if (!selectedItem || !inTauri) return
      clearLocalQueue()
      let activeStreams = streams
      const allReleases = () => [
        ...(activeStreams?.releases ?? []),
        ...alternatives.flatMap((a) => a.releases),
      ]
      let release =
        pickedRelease ??
        (activeStreams
          ? (bestRelease(allReleases(), {
              hasCaptions: activeStreams.subtitles.length > 0,
            }) ?? undefined)
          : undefined)
      if (!release) {
        activeStreams = await loadStreams(undefined, undefined, undefined, undefined, true)
        release = activeStreams
          ? (bestRelease(allReleases(), {
              hasCaptions: activeStreams.subtitles.length > 0,
            }) ?? undefined)
          : undefined
      }
      if (release) playTriedRef.current.add(`${release.provider}:${release.filename}`)
      if (!release) {
        showToast('No playable stream found')
        setSourcesSheetOpen(true)
        return
      }
      const rawUrl = releaseBestUrl(release)
      const isSeries = isSeriesMedia(details, selectedItem)
      const se = isSeries ? Math.max(1, selectedSeason) : 0
      const ep = isSeries ? Math.max(1, selectedEpisode) : 0
      const hist = history.find(
        (h) =>
          h.subject_id === selectedItem.id.value &&
          h.season === se &&
          h.episode === ep,
      )
      try {
        let directUrl: string | null = null
        let subUrl = selectedSubtitleUrl
        if (isMagnetUrl(rawUrl) && rawUrl) {
          const onWifi = await isWifiConnected().catch(() => true)
          if (!onWifi) {
            await openMagnet(rawUrl)
            showToast('Opened torrent in external app (mobile data)')
            return
          }
          const tTitle = details?.title ?? selectedItem.title
          const altCand = alternatives.find((a) => a.provider === release.provider)
          const tProvider = release.provider
          const tSubjectId =
            altCand?.details.id.value ??
            activeStreams?.served_id ??
            details?.id.value ??
            selectedItem.id.value
          const tCover = details?.poster_url ?? selectedItem.poster_url
          const tType = isSeries
            ? details?.media_type === 'anime' || selectedItem.media_type === 'anime'
              ? 'anime'
              : 'series'
            : (details?.media_type ?? selectedItem.media_type)
          const tYear = details?.year ?? selectedItem.year
          const tResume = hist?.progress_seconds ?? null
          // Move torrent startup into background pill immediately so user can keep browsing!
          setBgTorrent({
            title: tTitle,
            ready: false,
            streamUrl: null,
            subtitleUrl: subUrl,
            provider: tProvider,
            subjectId: tSubjectId,
            coverUrl: tCover,
            mediaType: tType,
            year: tYear,
            season: se,
            episode: ep,
            resumeSeconds: tResume,
          })
          showToast('Searching in the background…')
          const gen = ++torrentGenRef.current
          void startTorrentStream(rawUrl, {
            fileIdx: release.file_idx ?? null,
            season: se || null,
            episode: ep || null,
            resumeSeconds: tResume,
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
              setBgTorrent(null)
              torrentProgressStore.setStatus(null)
              const next = rankReleases(allReleases(), {
                hasCaptions: (activeStreams?.subtitles.length ?? 0) > 0,
              }).find((r) => !playTriedRef.current.has(`${r.release.provider}:${r.release.filename}`))
              if (next) {
                showToast(`Switched to ${providerLabel(next.release.provider)}`)
                void handlePlayRef.current?.(next.release)
              } else {
                showToast(String(err))
              }
            })
          return
        }
        const altCand = alternatives.find((a) => a.provider === release.provider)
        await playMedia({
          player: 'builtin',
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
          release: directUrl ? null : release,
          direct_url: directUrl,
          subtitle_url: subUrl,
          resume_seconds: hist?.progress_seconds ?? null,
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
        })
        void refreshLibrary()
      } catch (e) {
        // Never a dead error: fall back to the next working source.
        const next = rankReleases(allReleases(), {
          hasCaptions: (activeStreams?.subtitles.length ?? 0) > 0,
        }).find((r) => !playTriedRef.current.has(`${r.release.provider}:${r.release.filename}`))
        if (next && playTriedRef.current.size < 5) {
          showToast(`Switched to ${providerLabel(next.release.provider)}`)
          setSwitchNote(`Switched to ${providerLabel(next.release.provider)}`)
          void handlePlayRef.current?.(next.release)
        } else {
          showToast(String(e))
        }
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
      clearLocalQueue,
    ],
  )

  handlePlayRef.current = handlePlay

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
      localQueueSeenActiveRef.current = false
      setLocalQueue({ items, index, startedAt: Date.now() })
      const next = items[index + 1]
      const prev = items[index - 1]
      try {
        await playMedia({
          player: 'builtin',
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
    [playerPrefs, showToast, refreshLibrary, clearLocalQueue],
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
            selectedSubtitleUrl={selectedSubtitleUrl}
            torrentStatus={torrentStatus}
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
            onPlay={(rel) => void handlePlay(rel)}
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
            const bt = bgTorrent
            setBgTorrent(null)
            torrentProgressStore.setStatus(null)
            void playMedia({
              player: 'builtin',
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
              .then(() => refreshLibrary())
              .catch((e) => showToast(String(e)))
          }}
          onStop={() => {
            torrentGenRef.current++
            setBgTorrent(null)
            torrentProgressStore.setStatus(null)
            void stopTorrentStream().catch(() => {})
            showToast('Torrent cancelled')
          }}
        />
      )}

      {/* Search — full-screen, pops out of the search circle */}
      {searchOpen && (
        <SearchOverlay
          query={query}
          onQueryChange={setQuery}
          results={searchResults}
          searching={searching}
          error={searchError}
          onClose={() => {
            setSearchOpen(false)
            setQuery('')
          }}
          onOpenItem={(item) => {
            setSearchOpen(false)
            setQuery('')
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

function SearchOverlay({
  query,
  onQueryChange,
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
  results: CatalogItem[]
  searching: boolean
  error: string | null
  onClose: () => void
  onOpenItem: (item: CatalogItem) => void
  onPrefetchItem: (item: CatalogItem) => void
  onCancelPrefetch: () => void
}) {
  const hasQuery = query.trim().length > 0
  return (
    <div className="bc-search-pop fixed inset-0 z-[55] bg-[#07080b] overflow-y-auto">
      <div className="px-3.5 pt-[max(1rem,env(safe-area-inset-top))] pb-16 space-y-4 max-w-5xl mx-auto">
        <div className="flex items-center gap-2">
          <div className="relative flex-1">
            <Search className="w-4 h-4 text-zinc-400 absolute left-3.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              autoFocus
              type="search"
              value={query}
              onChange={(e) => onQueryChange(e.target.value)}
              placeholder="Search movies, series, anime…"
              className="w-full h-11 pl-10 pr-9 rounded-full bg-[#14161d] border border-white/12 text-sm text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/25"
            />
            {hasQuery && (
              <button
                type="button"
                onClick={() => onQueryChange('')}
                aria-label="Clear search"
                className="absolute right-2 top-1/2 -translate-y-1/2 w-7 h-7 rounded-full flex items-center justify-center text-zinc-400 hover:text-white"
              >
                <X className="w-4 h-4" />
              </button>
            )}
          </div>
          <button
            type="button"
            onClick={onClose}
            className="h-11 px-3 text-xs font-medium text-zinc-300 hover:text-white shrink-0"
          >
            Cancel
          </button>
        </div>
        {error && <p className="text-xs text-rose-300 px-1">{error}</p>}
        {hasQuery ? (
          <div className="space-y-2.5">
            <div className="flex items-center justify-between px-0.5">
              <h2 className="text-xs font-medium uppercase tracking-wider text-zinc-400">
                {searching ? 'Searching…' : 'Results'}
              </h2>
              {!searching && <span className="text-xs text-zinc-500">{results.length}</span>}
            </div>
            <PosterGrid
              items={results}
              onOpen={onOpenItem}
              onPrefetch={onPrefetchItem}
              onCancelPrefetch={onCancelPrefetch}
              loading={searching}
              emptyText={searching ? 'Searching providers…' : 'No matches found.'}
            />
          </div>
        ) : (
          <p className="py-16 text-center text-xs text-zinc-500">
            Search across MovieBox, 4KHDHub, Dramachi & Torrentio
          </p>
        )}
      </div>
    </div>
  )
}
