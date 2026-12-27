// DetailScreen — matches the approved Playora minimal-dark mockup:
//   - Edge-to-edge top cinematic backdrop fading directly into OLED #07080B
//   - Floating top Back circle + "Playora" wordmark (collapses to slim sticky bar on scroll)
//   - Bold title + compact bordered metadata chips (Year, Rating, Duration, Type)
//   - Crisp white "Play S1 · E1" pill + Apple TV +/✓ morph circle + Download circle
//   - Clean underline S1 / S2 / S3 season tabs + batch Select toggle
//   - Wide 16:9 episode rows with download icons on the right
//   - Peeking bottom "Sources · 1080p / 4K / Torrentio" floating pill

import {
  ArrowLeft,
  Check,
  Download,
  Play,
  Subtitles,
  X,
} from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import {
  formatBytes,
  type CatalogItem,
  type Episode,
  type MediaDetails,
  type Release,
  type StreamsResponse,
  type SubtitleOption,
  type SwitchCandidate,
  type TorrentStreamStatus,
} from '../../api/moviebox'
import { WatchlistMorphButton } from '../../components/WatchlistMorphButton'
import { extractPosterTint, getCachedPosterTint } from '../../utils/posterTint'
import { isMagnetUrl, providerLabel, releaseBestUrl } from '../types'

interface DetailScreenProps {
  item: CatalogItem
  details: MediaDetails | null
  detailsLoading: boolean
  scrolled: boolean
  isFavorited: boolean
  selectedSeason: number
  selectedEpisode: number
  streams: StreamsResponse | null
  streamsLoading: boolean
  streamsError: string | null
  switchNote: string | null
  alternatives: SwitchCandidate[]
  alternativesLoading: boolean
  selectedSubtitleUrl: string | null
  torrentStatus: TorrentStreamStatus | null
  onSelectEpisode: (season: number, episode: number) => void
  onToggleFavorite: () => void
  onBack: () => void
  onLoadStreams: () => void
  onPlay: (release?: Release) => void
  onDownload: (release: Release, season: number, episode: number) => void
  onBatchDownload: (episodes: Episode[], preferredProvider: string, preferredQuality: string) => Promise<void>
  onSwitchCandidate: (candidate: SwitchCandidate) => void
  onSelectSubtitle: (url: string | null) => void
  onOpenSourcesSheet: () => void
  sourcesSheetOpen: boolean
  onCloseSourcesSheet: () => void
}

export function DetailScreen({
  item,
  details,
  detailsLoading,
  scrolled,
  isFavorited,
  selectedSeason,
  selectedEpisode,
  streams,
  streamsLoading,
  streamsError,
  switchNote,
  alternatives,
  alternativesLoading,
  selectedSubtitleUrl,
  torrentStatus,
  onSelectEpisode,
  onToggleFavorite,
  onBack,
  onLoadStreams,
  onPlay,
  onDownload,
  onBatchDownload,
  onSwitchCandidate,
  onSelectSubtitle,
  onOpenSourcesSheet,
  sourcesSheetOpen,
  onCloseSourcesSheet,
}: DetailScreenProps) {
  const title = details?.title ?? item.title
  const poster = details?.poster_url ?? item.poster_url
  const year = details?.year ?? item.year
  const mediaType = details?.media_type ?? item.media_type
  const isSeries =
    mediaType === 'series' || mediaType === 'anime' || (details?.seasons.length ?? 0) > 0

  const [heroTint, setHeroTint] = useState(() => getCachedPosterTint(poster, title))
  const [batchMode, setBatchMode] = useState(false)
  const [batchSelected, setBatchSelected] = useState<Set<number>>(new Set())
  const [batchBusy, setBatchBusy] = useState(false)
  const [batchQuality, setBatchQuality] = useState('720p')
  const [showSubs, setShowSubs] = useState(false)
  const [synopsisExpanded, setSynopsisExpanded] = useState(false)

  useEffect(() => {
    let alive = true
    setHeroTint(getCachedPosterTint(poster, title))
    void extractPosterTint(poster, title).then((rgb) => {
      if (alive) setHeroTint(rgb)
    })
    return () => {
      alive = false
    }
  }, [poster, title])

  useEffect(() => {
    setBatchMode(false)
    setBatchSelected(new Set())
  }, [selectedSeason, item.id.value])

  const seasons = details?.seasons ?? []
  const currentSeasonObj = useMemo(
    () => seasons.find((s) => s.number === selectedSeason) ?? seasons[0] ?? null,
    [seasons, selectedSeason],
  )
  const episodes = currentSeasonObj?.episodes ?? []

  const releases = streams?.releases ?? []
  const subtitles: SubtitleOption[] = streams?.subtitles ?? []
  const bestRelease = releases[0]

  const metaChips = useMemo(() => {
    const chips: string[] = []
    if (details?.prints) chips.push(details.prints.split(',')[0].trim())
    else chips.push(mediaType === 'movie' ? 'Movie' : mediaType === 'anime' ? 'Anime' : 'Series')
    if (year) chips.push(year)
    if (details?.duration) chips.push(details.duration)
    if (details?.imdb_rating) chips.push(`★ ${details.imdb_rating}`)
    return chips.slice(0, 4)
  }, [details, mediaType, year])

  const toggleBatchEp = (epNum: number) => {
    setBatchSelected((prev) => {
      const next = new Set(prev)
      if (next.has(epNum)) next.delete(epNum)
      else next.add(epNum)
      return next
    })
  }

  const runBatch = async () => {
    if (batchBusy || batchSelected.size === 0) return
    const eps = episodes.filter((e) => batchSelected.has(e.number))
    if (eps.length === 0) return
    setBatchBusy(true)
    try {
      await onBatchDownload(eps, streams?.served_by ?? item.id.provider, batchQuality)
      setBatchMode(false)
      setBatchSelected(new Set())
    } finally {
      setBatchBusy(false)
    }
  }

  return (
    <div
      className="relative min-h-full pb-24 transition-colors duration-300"
      style={{
        background: `linear-gradient(180deg, rgba(${heroTint}, 0.24) 0%, rgba(${heroTint}, 0.14) 38%, rgba(${heroTint}, 0.08) 72%, #07080b 100%)`,
      }}
    >
      {/* Full-viewport subtle ambient wash from poster color (zero live blur!) */}
      <div
        aria-hidden
        className="pointer-events-none fixed inset-0 z-0"
        style={{
          background: `radial-gradient(ellipse 100% 70% at 50% 0%, rgba(${heroTint}, 0.30) 0%, rgba(${heroTint}, 0.12) 48%, rgba(7, 8, 11, 0.92) 100%)`,
        }}
      />

      {/* Sticky collapsed top bar on scroll (Suno / Neuecast) */}
      <div
        className={`bc-sticky-bar fixed top-0 inset-x-0 z-40 pt-[max(0.65rem,env(safe-area-inset-top))] pb-2.5 px-4 flex items-center justify-between gap-2.5 ${
          scrolled
            ? 'opacity-100 translate-y-0 pointer-events-auto'
            : 'opacity-0 -translate-y-full pointer-events-none'
        }`}
      >
        <div className="flex items-center gap-2.5 min-w-0">
          <button
            type="button"
            onClick={onBack}
            aria-label="Back"
            className="w-9 h-9 rounded-full bg-white/10 flex items-center justify-center text-white shrink-0 active:scale-95 transition-transform"
          >
            <ArrowLeft className="w-4 h-4" />
          </button>
          <div className="min-w-0">
            <p className="text-sm font-semibold text-white truncate leading-tight">{title}</p>
            <p className="text-[11px] text-zinc-400 truncate leading-tight">
              {isSeries ? `S${selectedSeason} · E${selectedEpisode}` : year ?? mediaType}
            </p>
          </div>
        </div>
        <button
          type="button"
          onClick={() => onPlay(bestRelease)}
          disabled={streamsLoading}
          className="h-9 px-4 rounded-full bg-white text-[#07080b] text-xs font-semibold flex items-center gap-1.5 shrink-0 active:scale-95 transition-transform disabled:opacity-50"
        >
          <Play className="w-3.5 h-3.5 fill-current" />
          Play
        </button>
      </div>

      {/* Edge-to-edge top cinematic backdrop */}
      <div
        className="relative w-full h-[38vh] min-h-[250px] max-h-[380px] overflow-hidden"
        style={{
          background: `radial-gradient(ellipse 90% 80% at 50% 0%, rgba(${heroTint}, 0.34) 0%, #07080b 88%)`,
        }}
      >
        {poster && (
          <img
            src={poster}
            alt={title}
            decoding="async"
            referrerPolicy="no-referrer"
            className="w-full h-full object-cover object-top"
          />
        )}
        <div
          className="absolute inset-0"
          style={{
            background: `linear-gradient(180deg, rgba(0,0,0,0.52) 0%, rgba(0,0,0,0.08) 42%, rgba(${heroTint}, 0.20) 100%)`,
          }}
        />

        {/* Top floating controls */}
        <div className="absolute top-[max(0.9rem,env(safe-area-inset-top))] inset-x-4 flex items-center justify-between z-10">
          <button
            type="button"
            onClick={onBack}
            aria-label="Back"
            className="w-10 h-10 rounded-full bg-black/45 border border-white/15 flex items-center justify-center text-white active:scale-95 transition-transform"
          >
            <ArrowLeft className="w-4 h-4" />
          </button>
          <span className="text-[15px] font-semibold text-white/95 tracking-tight drop-shadow">
            Playora
          </span>
        </div>
      </div>

      {/* Detail Body */}
      <div className="relative z-10 -mt-12 px-4 max-w-3xl mx-auto space-y-4">
        {/* Title */}
        <h1 className="text-3xl font-bold tracking-tight text-white uppercase leading-[1.06]">
          {title}
        </h1>

        {/* Compact bordered metadata chips */}
        <div className="flex flex-wrap items-center gap-1.5">
          {metaChips.map((chip) => (
            <span
              key={chip}
              className="px-2.5 py-1 rounded-md border border-white/18 bg-white/[0.04] text-[11px] font-medium text-zinc-200"
            >
              {chip}
            </span>
          ))}
        </div>

        {/* Action Row: White Play pill + Watchlist morph circle + Download circle */}
        <div className="flex items-center gap-2.5 pt-0.5">
          <button
            type="button"
            onClick={() => onPlay(bestRelease)}
            disabled={streamsLoading}
            className="h-11 px-6 rounded-full bg-white text-[#07080b] text-sm font-semibold flex items-center justify-center gap-2 active:scale-[0.97] transition-transform disabled:opacity-60"
          >
            <Play className="w-4 h-4 fill-current" />
            {streamsLoading
              ? 'Loading…'
              : isSeries
                ? `Play S${selectedSeason} · E${selectedEpisode}`
                : 'Play'}
          </button>

          <WatchlistMorphButton saved={isFavorited} onClick={onToggleFavorite} />

          <button
            type="button"
            onClick={() => {
              if (bestRelease) {
                onDownload(bestRelease, isSeries ? selectedSeason : 0, isSeries ? selectedEpisode : 0)
              } else {
                onOpenSourcesSheet()
              }
            }}
            aria-label="Download"
            className="w-11 h-11 rounded-full border border-white/18 bg-[#12141b] flex items-center justify-center text-white shrink-0 active:scale-95 transition-transform"
          >
            <Download className="w-4 h-4" />
          </button>
        </div>

        {/* Live torrent status */}
        {torrentStatus?.active && (
          <div className="rounded-xl border border-white/12 bg-[#12141b] px-3.5 py-2.5 flex items-center justify-between text-xs">
            <span className="text-zinc-200 truncate pr-2">
              Torrent · {torrentStatus.state} ({torrentStatus.peers_connected} peers)
            </span>
            <span className="text-zinc-400 shrink-0 tabular-nums">
              {formatBytes(torrentStatus.download_speed_bps)}/s
            </span>
          </div>
        )}

        {/* Synopsis */}
        {detailsLoading && !details ? (
          <div className="space-y-2 py-1">
            <div className="h-3.5 w-full rounded bg-white/[0.06]" />
            <div className="h-3.5 w-4/5 rounded bg-white/[0.06]" />
          </div>
        ) : (
          details?.description && (
            <button
              type="button"
              onClick={() => setSynopsisExpanded((v) => !v)}
              className="text-left w-full"
            >
              <p
                className={`text-[14px] text-zinc-300/85 leading-relaxed ${
                  synopsisExpanded ? '' : 'line-clamp-3'
                }`}
              >
                {details.description}
              </p>
            </button>
          )
        )}

        {/* Underline Season Tabs + Episode List (matching approved mockup) */}
        {isSeries && seasons.length > 0 && (
          <section className="pt-1">
            <div className="flex items-center justify-between border-b border-white/12">
              <div className="flex items-center gap-5 overflow-x-auto no-scrollbar">
                {seasons.map((s) => {
                  const active = s.number === (currentSeasonObj?.number ?? selectedSeason)
                  return (
                    <button
                      key={s.number}
                      type="button"
                      onClick={() => onSelectEpisode(s.number, s.episodes[0]?.number ?? 1)}
                      className={`pb-2.5 text-sm font-semibold whitespace-nowrap shrink-0 border-b-2 transition-colors ${
                        active
                          ? 'text-white border-white'
                          : 'text-zinc-500 border-transparent hover:text-zinc-300'
                      }`}
                    >
                      S{s.number}
                    </button>
                  )
                })}
              </div>
              {episodes.length > 1 && (
                <button
                  type="button"
                  onClick={() => {
                    setBatchMode((m) => !m)
                    setBatchSelected(new Set())
                  }}
                  className="pb-2 text-xs font-medium text-zinc-400 hover:text-white shrink-0 pl-3"
                >
                  {batchMode ? 'Cancel' : 'Select'}
                </button>
              )}
            </div>

            {batchMode && (
              <div className="mt-3 p-2.5 rounded-xl bg-white/[0.05] border border-white/10 flex flex-wrap items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-1.5">
                  {['480p', '720p', '1080p'].map((q) => (
                    <button
                      key={q}
                      type="button"
                      onClick={() => setBatchQuality(q)}
                      className={`px-2.5 py-1 rounded-full ${
                        batchQuality === q
                          ? 'bg-white text-[#07080b] font-semibold'
                          : 'bg-white/[0.08] text-zinc-300'
                      }`}
                    >
                      {q}
                    </button>
                  ))}
                </div>
                <button
                  type="button"
                  disabled={batchBusy || batchSelected.size === 0}
                  onClick={() => void runBatch()}
                  className="px-3.5 py-1 rounded-full bg-white text-[#07080b] font-semibold disabled:opacity-40"
                >
                  {batchBusy ? 'Queueing…' : `Download (${batchSelected.size})`}
                </button>
              </div>
            )}

            <div className="divide-y divide-white/[0.06] mt-1">
              {episodes.map((ep) => {
                const active = ep.season === selectedSeason && ep.number === selectedEpisode
                const ticked = batchSelected.has(ep.number)
                return (
                  <div
                    key={`${ep.season}-${ep.number}`}
                    className={`py-3 flex items-center gap-3 ${active && !batchMode ? 'bg-white/[0.03] -mx-2 px-2 rounded-xl' : ''}`}
                  >
                    <button
                      type="button"
                      onClick={() => {
                        if (batchMode) toggleBatchEp(ep.number)
                        else onSelectEpisode(ep.season, ep.number)
                      }}
                      className="flex items-center gap-3 min-w-0 flex-1 text-left"
                    >
                      {/* Wide 16:9 episode thumbnail */}
                      <div className="cv-card relative w-[108px] aspect-video rounded-xl overflow-hidden bg-[#12141b] border border-white/10 shrink-0">
                        {poster && (
                          <img
                            src={poster}
                            alt=""
                            loading="lazy"
                            decoding="async"
                            referrerPolicy="no-referrer"
                            className="w-full h-full object-cover object-center opacity-75"
                          />
                        )}
                        <div className="absolute inset-0 bg-black/30 flex items-center justify-center">
                          <span className="text-[11px] font-mono font-semibold text-white/95 drop-shadow">
                            {ep.season}×{ep.number}
                          </span>
                        </div>
                      </div>

                      <div className="min-w-0 flex-1">
                        <p className="text-[14px] font-semibold text-white truncate">
                          E{ep.number} · {ep.title || `Episode ${ep.number}`}
                        </p>
                        <p className="text-xs text-zinc-400 mt-0.5 line-clamp-1">
                          {ep.overview || (active ? 'Selected episode' : `Season ${ep.season}`)}
                        </p>
                      </div>
                    </button>

                    {batchMode ? (
                      <button
                        type="button"
                        onClick={() => toggleBatchEp(ep.number)}
                        aria-label={`Select episode ${ep.number}`}
                        className={`w-6 h-6 rounded-full border flex items-center justify-center shrink-0 ${
                          ticked
                            ? 'bg-white border-white text-[#07080b]'
                            : 'border-white/30'
                        }`}
                      >
                        {ticked && <Check className="w-3.5 h-3.5" />}
                      </button>
                    ) : (
                      <button
                        type="button"
                        onClick={() => {
                          onSelectEpisode(ep.season, ep.number)
                          onOpenSourcesSheet()
                        }}
                        aria-label={`Download episode ${ep.number}`}
                        className="w-9 h-9 rounded-full flex items-center justify-center text-zinc-400 hover:text-white shrink-0"
                      >
                        <Download className="w-4 h-4" />
                      </button>
                    )}
                  </div>
                )
              })}
            </div>
          </section>
        )}
      </div>

      {/* Peeking bottom floating Sources pill (matching approved mockup) */}
      {!sourcesSheetOpen && (
        <div className="fixed bottom-[max(0.85rem,env(safe-area-inset-bottom))] inset-x-0 z-30 flex justify-center pointer-events-none px-4">
          <button
            type="button"
            onClick={onOpenSourcesSheet}
            className="bc-dock-pill pointer-events-auto h-10 px-5 rounded-full flex items-center gap-2 text-xs text-zinc-200 active:scale-95 transition-transform max-w-full"
          >
            <span className="font-semibold text-white">Sources</span>
            <span className="text-zinc-300 truncate">
              ·{' '}
              {switchNote
                ? switchNote
                : streamsLoading
                  ? 'Searching…'
                  : releases.length > 0
                    ? `${releases.length} ready · ${providerLabel(streams?.served_by ?? item.id.provider)}`
                    : 'Tap to retry'}
            </span>
          </button>
        </div>
      )}

      {/* Lazy Sources Bottom Sheet */}
      {sourcesSheetOpen && (
        <div
          className="fixed inset-0 z-50 bg-black/75 flex items-end justify-center"
          onClick={onCloseSourcesSheet}
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-2xl max-h-[82dvh] rounded-t-3xl bg-[#0f1117] border-t border-x border-white/12 flex flex-col overflow-hidden"
          >
            <div className="px-4 py-3.5 border-b border-white/[0.08] flex items-center justify-between gap-2 shrink-0">
              <div>
                <h2 className="text-sm font-semibold text-white">Sources</h2>
                <p className="text-xs text-zinc-400">
                  {providerLabel(streams?.served_by ?? item.id.provider)}
                  {streams?.switched_from
                    ? ` · switched from ${providerLabel(streams.switched_from)}`
                    : ''}
                </p>
              </div>
              <div className="flex items-center gap-1.5">
                {subtitles.length > 0 && (
                  <button
                    type="button"
                    onClick={() => setShowSubs((s) => !s)}
                    className={`h-8 px-2.5 rounded-full text-xs flex items-center gap-1 ${
                      showSubs ? 'bg-white text-[#07080b] font-medium' : 'bg-white/[0.08] text-zinc-200'
                    }`}
                  >
                    <Subtitles className="w-3.5 h-3.5" />
                    Subs ({subtitles.length})
                  </button>
                )}
                <button
                  type="button"
                  onClick={onCloseSourcesSheet}
                  aria-label="Close sources"
                  className="w-8 h-8 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-300"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
            </div>

            <div className="p-3.5 overflow-y-auto space-y-2.5 pb-[max(1.25rem,env(safe-area-inset-bottom))]">
              {showSubs && (
                <div className="space-y-1.5 pb-2 border-b border-white/[0.07]">
                  <button
                    type="button"
                    onClick={() => onSelectSubtitle(null)}
                    className={`w-full px-3 py-2 rounded-xl text-left text-xs ${
                      !selectedSubtitleUrl ? 'bg-white/14 text-white' : 'bg-white/[0.04] text-zinc-300'
                    }`}
                  >
                    Off (no subtitle)
                  </button>
                  {subtitles.map((sub) => (
                    <button
                      key={sub.url}
                      type="button"
                      onClick={() => onSelectSubtitle(sub.url)}
                      className={`w-full px-3 py-2 rounded-xl text-left text-xs truncate ${
                        selectedSubtitleUrl === sub.url
                          ? 'bg-white/14 text-white'
                          : 'bg-white/[0.04] text-zinc-300'
                      }`}
                    >
                      {sub.name}
                    </button>
                  ))}
                </div>
              )}

              {streamsError && (
                <div className="p-3 rounded-xl bg-rose-500/10 border border-rose-500/20 text-xs text-rose-200 flex items-center justify-between gap-2">
                  <span>{streamsError}</span>
                  <button
                    type="button"
                    onClick={onLoadStreams}
                    className="px-2.5 py-1 rounded-full bg-white/15 text-white shrink-0"
                  >
                    Retry
                  </button>
                </div>
              )}

              {streamsLoading && releases.length === 0 ? (
                <p className="py-10 text-center text-xs text-zinc-400">Searching sources…</p>
              ) : releases.length === 0 ? (
                <p className="py-8 text-center text-xs text-zinc-500">
                  No direct streams on this provider.
                </p>
              ) : (
                releases.map((rel, idx) => {
                  const magnet = isMagnetUrl(releaseBestUrl(rel))
                  return (
                    <div
                      key={`${rel.provider}-${idx}-${rel.filename}`}
                      className="rounded-2xl border border-white/[0.08] bg-[#141720] p-3 flex items-center justify-between gap-2.5"
                    >
                      <button
                        type="button"
                        onClick={() => {
                          onCloseSourcesSheet()
                          onPlay(rel)
                        }}
                        className="min-w-0 flex-1 text-left"
                      >
                        <p className="text-xs font-semibold text-white truncate">
                          {rel.quality || 'Auto'} · {providerLabel(rel.provider)}
                          {magnet ? ' · Torrent' : ''}
                          {typeof rel.seeders === 'number' ? ` · ${rel.seeders} seeders` : ''}
                        </p>
                        <p className="text-[11px] text-zinc-400 truncate mt-0.5">
                          {rel.filename}
                        </p>
                        {(rel.size_bytes || rel.language) && (
                          <p className="text-[11px] text-zinc-500 mt-0.5">
                            {rel.size_bytes ? formatBytes(rel.size_bytes) : ''}
                            {rel.size_bytes && rel.language ? ' · ' : ''}
                            {rel.language ?? ''}
                          </p>
                        )}
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          onDownload(rel, isSeries ? selectedSeason : 0, isSeries ? selectedEpisode : 0)
                        }
                        aria-label="Download release"
                        className="w-9 h-9 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-200 shrink-0"
                      >
                        <Download className="w-4 h-4" />
                      </button>
                    </div>
                  )
                })
              )}

              {(alternativesLoading || alternatives.length > 0) && (
                <div className="pt-2 space-y-1.5 border-t border-white/[0.07]">
                  <p className="text-[11px] uppercase tracking-wider text-zinc-400 px-1">
                    Other providers {alternativesLoading ? '· checking…' : ''}
                  </p>
                  {alternatives.map((cand) => (
                    <button
                      key={`${cand.provider}-${cand.details.id.value}`}
                      type="button"
                      onClick={() => onSwitchCandidate(cand)}
                      className="w-full px-3 py-2.5 rounded-xl bg-white/[0.04] hover:bg-white/[0.08] flex items-center justify-between text-xs text-zinc-200"
                    >
                      <span>{providerLabel(cand.provider)}</span>
                      <span className="text-zinc-400">{cand.releases.length} sources</span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
