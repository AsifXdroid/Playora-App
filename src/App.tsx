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
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  checkAppUpdate,
  clearHistory,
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
  savePlayerPrefs,
  saveSettings,
  searchMedia,
  startDownload,
  startTorrentStream,
  stopTorrentStream,
  toggleFavorite,
  type AppUpdateInfo,
  type CatalogItem,
  type Episode,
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
import { SqueezingDock } from './redesign/components/SqueezingDock'
import { BrowseScreen } from './redesign/screens/BrowseScreen'
import { DetailScreen } from './redesign/screens/DetailScreen'
import { HomeScreen } from './redesign/screens/HomeScreen'
import { LibraryScreen } from './redesign/screens/LibraryScreen'
import { SettingsScreen } from './redesign/screens/SettingsScreen'
import {
  ANIME_SNAPSHOT_KEY,
  BROWSE_SNAPSHOT_KEY,
  SNAPSHOT_MAX_AGE_MS,
  isMagnetUrl,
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
  const [libraryTab, setLibraryTab] = useState<LibraryTab>('favorites')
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

  const [browseQuery, setBrowseQuery] = useState('')
  const [browseSearchOpen, setBrowseSearchOpen] = useState(false)
  const [browseSearchResults, setBrowseSearchResults] = useState<CatalogItem[]>([])
  const [browseSearching, setBrowseSearching] = useState(false)
  const [browseSearchError, setBrowseSearchError] = useState<string | null>(null)
  const browseSearchSeqRef = useRef(0)
  const [switchNote, setSwitchNote] = useState<string | null>(null)

  const [sourceHealth, setSourceHealth] = useState<SourceHealthSnapshot[]>([])
  const backTrapRef = useRef(false)
  const programmaticBackRef = useRef(false)
  const touchStartRef = useRef<{ x: number; y: number } | null>(null)

  // Library & Settings state
  const [favorites, setFavorites] = useState<FavoriteItem[]>([])
  const [history, setHistory] = useState<UiHistoryItem[]>([])
  const [downloads, setDownloads] = useState<UiDownloadItem[]>([])
  const [localFiles, setLocalFiles] = useState<LocalMediaFile[]>([])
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
    setDownloads(dls)
    setLocalFiles(locals)
  }, [inTauri])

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

  // Fetch anime catalog lazily when filter === 'anime'
  useEffect(() => {
    if (!inTauri || browseFilter !== 'anime' || animeFetchedRef.current) return
    animeFetchedRef.current = true
    void loadBrowse(1, true, false)
  }, [inTauri, browseFilter, loadBrowse])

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

  // Debounced Browse search (surfaces real errors instead of swallowing them!)
  useEffect(() => {
    const q = browseQuery.trim()
    if (!q) {
      setBrowseSearchResults([])
      setBrowseSearchError(null)
      setBrowseSearching(false)
      return
    }
    if (!inTauri) return
    const seq = ++browseSearchSeqRef.current
    setBrowseSearching(true)
    setBrowseSearchError(null)
    const timer = window.setTimeout(() => {
      searchMedia(q)
        .then((res) => {
          if (seq === browseSearchSeqRef.current) setBrowseSearchResults(res)
        })
        .catch((e) => {
          if (seq === browseSearchSeqRef.current) setBrowseSearchError(String(e))
        })
        .finally(() => {
          if (seq === browseSearchSeqRef.current) setBrowseSearching(false)
        })
    }, 280)
    return () => window.clearTimeout(timer)
  }, [browseQuery, inTauri])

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

  // Poll downloads while Library → Downloads is visible
  useEffect(() => {
    if (!inTauri || activeTab !== 'library' || libraryTab !== 'downloads') return
    const id = window.setInterval(() => {
      void getDownloads().then(setDownloads).catch(() => {})
    }, 2000)
    return () => window.clearInterval(id)
  }, [inTauri, activeTab, libraryTab])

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
        const isSeries = d.media_type === 'series' || d.media_type === 'anime' || d.seasons.length > 0
        if (isSeries) {
          const se =
            initialSeason !== undefined && d.seasons.some((s) => s.number === initialSeason)
              ? initialSeason
              : (d.seasons[0]?.number ?? 1)
          const seasonObj = d.seasons.find((s) => s.number === se) ?? d.seasons[0]
          const ep =
            initialEpisode !== undefined &&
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
        setStreams(res)
        setSwitchNote(null)
        if (res.subtitles.length > 0 && !selectedSubtitleUrl) {
          setSelectedSubtitleUrl(res.subtitles[0].url)
        }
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
              if (seq === streamSeqRef.current) setAlternatives(alts)
            })
            .catch(() => {})
            .finally(() => {
              if (seq === streamSeqRef.current) setAlternativesLoading(false)
            })
        }
        return res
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
    void loadStreams(undefined, undefined, undefined, undefined, true)
  }, [loadStreams])

  // Play handler (supports direct streams and magnet torrents)
  const handlePlay = useCallback(
    async (pickedRelease?: Release) => {
      if (!selectedItem || !inTauri) return
      let activeStreams = streams
      let release = pickedRelease ?? activeStreams?.releases[0]
      if (!release) {
        activeStreams = await loadStreams()
        release = activeStreams?.releases[0]
      }
      if (!release) {
        showToast('No playable stream found')
        setSourcesSheetOpen(true)
        return
      }
      const rawUrl = releaseBestUrl(release)
      const isSeries =
        (details?.media_type ?? selectedItem.media_type) !== 'movie' &&
        (details?.seasons.length ?? 0) > 0
      const se = isSeries ? selectedSeason : 0
      const ep = isSeries ? selectedEpisode : 0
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
          const tProvider = activeStreams?.served_by ?? release.provider
          const tSubjectId = activeStreams?.served_id ?? details?.id.value ?? selectedItem.id.value
          const tCover = details?.poster_url ?? selectedItem.poster_url
          const tType = details?.media_type ?? selectedItem.media_type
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
          showToast('Finding peers in background…')
          void startTorrentStream(rawUrl, {
            fileIdx: release.file_idx ?? null,
            season: se || null,
            episode: ep || null,
            resumeSeconds: tResume,
          })
            .then((info) => {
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
              setBgTorrent(null)
              torrentProgressStore.setStatus(null)
              showToast(String(err))
            })
          return
        }
        await playMedia({
          player: 'builtin',
          provider: activeStreams?.served_by ?? release.provider,
          subject_id: activeStreams?.served_id ?? details?.id.value ?? selectedItem.id.value,
          title: details?.title ?? selectedItem.title,
          cover_url: details?.poster_url ?? selectedItem.poster_url,
          media_type: details?.media_type ?? selectedItem.media_type,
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
          quality: playerPrefs?.quality ?? 'auto',
          all_releases: activeStreams?.releases ?? null,
        })
        void refreshLibrary()
      } catch (e) {
        showToast(String(e))
      }
    },
    [
      selectedItem,
      details,
      streams,
      selectedSeason,
      selectedEpisode,
      selectedSubtitleUrl,
      history,
      playerPrefs,
      inTauri,
      loadStreams,
      showToast,
      refreshLibrary,
    ],
  )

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

  // Single & batch download
  const handleDownload = useCallback(
    async (rel: Release, season: number, episode: number) => {
      if (!selectedItem || !inTauri) return
      try {
        await startDownload({
          provider: rel.provider,
          title: details?.title ?? selectedItem.title,
          is_series: season > 0,
          season,
          episode,
          release: rel,
          cover_url: details?.poster_url ?? selectedItem.poster_url,
        })
        showToast('Added to Downloads')
        void getDownloads().then(setDownloads).catch(() => {})
      } catch (e) {
        showToast(String(e))
      }
    },
    [selectedItem, details, inTauri, showToast],
  )

  const handleBatchDownload = useCallback(
    async (eps: Episode[], preferredProvider: string, preferredQuality: string) => {
      if (!selectedItem || !inTauri) return
      let started = 0
      let skipped = 0
      for (const ep of eps) {
        try {
          const res = await getEpisodeStreams(
            details?.id.provider ?? selectedItem.id.provider,
            details?.id.value ?? selectedItem.id.value,
            ep.season,
            ep.number,
            [],
            {
              title: details?.title ?? selectedItem.title,
              year: details?.year ?? selectedItem.year,
              mediaType: details?.media_type ?? selectedItem.media_type,
              autoSwitch: true,
            },
          )
          const match =
            res.releases.find(
              (r) =>
                r.provider === preferredProvider &&
                (r.quality ?? '').includes(preferredQuality),
            ) ??
            res.releases.find((r) => (r.quality ?? '').includes(preferredQuality)) ??
            res.releases[0]
          if (!match) {
            skipped++
            continue
          }
          await startDownload({
            provider: match.provider,
            title: details?.title ?? selectedItem.title,
            is_series: true,
            season: ep.season,
            episode: ep.number,
            release: match,
            cover_url: details?.poster_url ?? selectedItem.poster_url,
          })
          started++
        } catch {
          skipped++
        }
      }
      showToast(`Queued ${started} ep${started === 1 ? '' : 's'}${skipped ? ` · ${skipped} skipped` : ''}`)
      void getDownloads().then(setDownloads).catch(() => {})
    },
    [selectedItem, details, inTauri, showToast],
  )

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

  // Filtered Browse items (supports Browse search + filter pill)
  const displayedBrowseItems = useMemo(() => {
    const base = browseQuery.trim()
      ? browseSearchResults
      : browseFilter === 'anime'
        ? animeItems
        : browseItems
    if (browseFilter === 'movie') return base.filter((i) => i.media_type === 'movie')
    if (browseFilter === 'series') return base.filter((i) => i.media_type === 'series')
    if (browseFilter === 'anime' && browseQuery.trim()) {
      return base.filter((i) => i.media_type === 'anime')
    }
    return base
  }, [browseQuery, browseSearchResults, browseFilter, browseItems, animeItems])

  // Bulletproof Android hardware Back button trap (matches proven previous App.tsx pattern):
  // Sources Sheet -> Detail -> Browse/Library/Settings -> Home -> exit app.
  useEffect(() => {
    const trapped =
      sourcesSheetOpen ||
      Boolean(selectedItem) ||
      browseSearchOpen ||
      Boolean(query.trim()) ||
      Boolean(browseQuery.trim()) ||
      activeTab !== 'home'
    if (trapped && !backTrapRef.current) {
      window.history.pushState({ playoraTrap: true }, '')
      backTrapRef.current = true
    } else if (!trapped && backTrapRef.current) {
      backTrapRef.current = false
      programmaticBackRef.current = true
      window.history.back()
    }
  }, [sourcesSheetOpen, selectedItem, browseSearchOpen, query, browseQuery, activeTab])

  useEffect(() => {
    const onPop = () => {
      if (programmaticBackRef.current) {
        programmaticBackRef.current = false
        backTrapRef.current = false
        return
      }
      backTrapRef.current = false
      if (sourcesSheetOpen) {
        setSourcesSheetOpen(false)
      } else if (selectedItem) {
        closeDetail()
      } else if (browseSearchOpen || browseQuery.trim()) {
        setBrowseQuery('')
        setBrowseSearchOpen(false)
      } else if (query.trim()) {
        setQuery('')
      } else if (activeTab !== 'home') {
        setActiveTab('home')
        setDockSqueezed(false)
        if (scrollRef.current) scrollRef.current.scrollTop = 0
      }
    }
    window.addEventListener('popstate', onPop)
    return () => window.removeEventListener('popstate', onPop)
  }, [sourcesSheetOpen, selectedItem, browseSearchOpen, query, browseQuery, activeTab, closeDetail])

  // Horizontal swipe gesture between top-level tabs (slide left/right)
  const handleTouchStart = useCallback((e: React.TouchEvent) => {
    if (selectedItem || sourcesSheetOpen) return
    const t = e.touches[0]
    touchStartRef.current = { x: t.clientX, y: t.clientY }
  }, [selectedItem, sourcesSheetOpen])

  const handleTouchEnd = useCallback((e: React.TouchEvent) => {
    if (selectedItem || sourcesSheetOpen || !touchStartRef.current) return
    const t = e.changedTouches[0]
    const dx = t.clientX - touchStartRef.current.x
    const dy = t.clientY - touchStartRef.current.y
    touchStartRef.current = null
    if (Math.abs(dx) < 75 || Math.abs(dx) < Math.abs(dy) * 1.6) return
    const order: NavTab[] = ['home', 'browse', 'library', 'settings']
    const idx = order.indexOf(activeTab)
    const next = idx + (dx < 0 ? 1 : -1)
    if (next >= 0 && next < order.length) {
      setActiveTab(order[next])
      setDockSqueezed(false)
      if (scrollRef.current) scrollRef.current.scrollTop = 0
    }
  }, [selectedItem, sourcesSheetOpen, activeTab])

  return (
    <div className="h-dvh w-full bg-[#07080b] text-[#f4f4f6] flex flex-col overflow-hidden">
      <div
        ref={scrollRef}
        onScroll={handleScroll}
        onTouchStart={handleTouchStart}
        onTouchEnd={handleTouchEnd}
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
            onDownload={(rel, se, ep) => void handleDownload(rel, se, ep)}
            onBatchDownload={handleBatchDownload}
            onSwitchCandidate={(cand) => {
              setDetails(cand.details)
              setStreams({
                releases: cand.releases,
                subtitles: streams?.subtitles ?? [],
                served_by: cand.provider,
                served_id: cand.details.id.value,
                alternatives: alternatives.filter((a) => a.provider !== cand.provider),
              })
              showToast(`Switched to ${cand.provider}`)
            }}
            onSelectSubtitle={setSelectedSubtitleUrl}
            onOpenSourcesSheet={handleOpenSourcesSheet}
            sourcesSheetOpen={sourcesSheetOpen}
            onCloseSourcesSheet={() => setSourcesSheetOpen(false)}
          />
        ) : activeTab === 'home' ? (
          <HomeScreen
            query={query}
            onQueryChange={setQuery}
            searchResults={searchResults}
            searching={searching}
            searchError={searchError}
            history={history}
            featured={browseItems}
            featuredLoading={browseLoading}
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
                    showToast(added ? 'Saved to Library' : 'Removed from Library')
                  }),
                )
                .catch((e) => showToast(String(e)))
            }}
            onOpenItem={(item) => void openDetail(item)}
            onPrefetchItem={handlePrefetch}
            onCancelPrefetch={handleCancelPrefetch}
            onResumeHistory={handleResumeHistory}
          />
        ) : activeTab === 'browse' ? (
          <BrowseScreen
            items={displayedBrowseItems}
            query={browseQuery}
            onQueryChange={setBrowseQuery}
            searchOpen={browseSearchOpen}
            onSearchOpenChange={setBrowseSearchOpen}
            searching={browseSearching}
            searchError={browseSearchError}
            filter={browseFilter}
            onFilterChange={(next) => {
              setBrowseFilter(next)
              if (scrollRef.current) scrollRef.current.scrollTop = 0
            }}
            loading={browseLoading}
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
            onOpenItem={(item) => void openDetail(item)}
            onPrefetchItem={handlePrefetch}
            onCancelPrefetch={handleCancelPrefetch}
          />
        ) : activeTab === 'library' ? (
          <LibraryScreen
            tab={libraryTab}
            onTabChange={setLibraryTab}
            favorites={favorites}
            history={history}
            downloads={downloads}
            localFiles={localFiles}
            onOpenItem={(item) => void openDetail(item)}
            onResumeHistory={handleResumeHistory}
            onRemoveHistory={(h) => {
              void removeHistoryItem(h.provider, h.subject_id, h.season, h.episode)
                .then(() => getHistory().then(setHistory))
                .catch((e) => showToast(String(e)))
            }}
            onPauseDownload={(id) => {
              void pauseDownload(id).then(() => getDownloads().then(setDownloads)).catch(() => {})
            }}
            onRetryDownload={(id) => {
              void retryDownload(id).then(() => getDownloads().then(setDownloads)).catch(() => {})
            }}
            onDeleteDownload={(id) => {
              void deleteDownload(id, true)
                .then(() => refreshLibrary())
                .catch((e) => showToast(String(e)))
            }}
            onPlayLocalFile={(file) => {
              void playMedia({
                player: 'builtin',
                provider: 'moviebox',
                subject_id: file.path,
                title: file.title,
                cover_url: null,
                media_type: file.category === 'Series' ? 'series' : 'movie',
                year: null,
                season: 0,
                episode: 0,
                release: null,
                direct_url: file.path,
                subtitle_url: null,
              }).catch((e) => showToast(String(e)))
            }}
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
            onClearHistory={() => {
              if (!inTauri) return
              void clearHistory()
                .then(() => {
                  setHistory([])
                  showToast('History cleared')
                })
                .catch((e) => showToast(String(e)))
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

      {/* Signature Left-Squeezing Adaptive Bottom Dock (hidden inside Detail / Sources sheet) */}
      {!selectedItem && !sourcesSheetOpen && (
        <SqueezingDock
          active={activeTab}
          squeezed={dockSqueezed}
          onSelect={(tab) => {
            setActiveTab(tab)
            setDockSqueezed(false)
            if (scrollRef.current) scrollRef.current.scrollTop = 0
          }}
          onExpand={() => setDockSqueezed(false)}
          onOpenSearch={() => {
            setActiveTab('browse')
            setBrowseSearchOpen(true)
            setDockSqueezed(false)
            if (scrollRef.current) scrollRef.current.scrollTop = 0
          }}
          canResume={history.length > 0}
          resumeTitle={history[0]?.title}
          hasTorrentPill={Boolean(bgTorrent)}
          onResume={() => {
            if (history[0]) handleResumeHistory(history[0])
          }}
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
              quality: playerPrefs?.quality ?? 'auto',
            })
              .then(() => refreshLibrary())
              .catch((e) => showToast(String(e)))
          }}
          onStop={() => {
            setBgTorrent(null)
            torrentProgressStore.setStatus(null)
            void stopTorrentStream().catch(() => {})
            showToast('Torrent cancelled')
          }}
        />
      )}

      {/* Minimal Dark Toast */}
      {toast && (
        <div
          role="status"
          className="fixed top-[max(1rem,env(safe-area-inset-top))] inset-x-4 z-50 flex justify-center pointer-events-none"
        >
          <div className="bc-dock-pill px-4 py-2 rounded-full text-xs font-medium text-white max-w-full truncate">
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
