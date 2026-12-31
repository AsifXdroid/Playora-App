// DetailScreen — matches the approved Playora minimal-dark mockup:
//   - Edge-to-edge top cinematic backdrop fading directly into OLED #07080B
//   - Floating top Back circle + "Playora" wordmark (collapses to slim sticky bar on scroll)
//   - Bold title + compact bordered metadata chips (Year, Rating, Duration, Type)
//   - Crisp white "Play S1 · E1" pill + Apple TV +/✓ morph circle + Download circle
//   - Clean underline S1 / S2 / S3 season tabs; batch ticks live in the download sheet
//   - Wide 16:9 episode rows with download icons on the right
//   - Peeking bottom "Sources · 1080p / 4K / Torrentio" floating pill

import {
  ArrowLeft,
  Download,
  Loader2,
  Play,
  Subtitles,
  X,
} from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'
import {
  formatBytes,
  type CatalogItem,
  type MediaDetails,
  type Release,
  type StreamsResponse,
  type SubtitleOption,
  type SwitchCandidate,
  type TorrentStreamStatus,
} from '../../api/moviebox'
import { WatchlistMorphButton } from '../../components/WatchlistMorphButton'
import { extractPosterTint, getCachedPosterTint } from '../../utils/posterTint'
import { isTorrentRelease, languageTier, rankReleases, runtimeScoreOpts, withoutPreviews } from '../smartPick'
import { SourceFolding, type ProviderGroup } from '../components/SourceFolding'
import { isSeriesMedia, providerLabel } from '../types'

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
  /** Providers that errored/timed out — shown as couldn't-check. */
  alternativesUnreachable: string[]
  alternativesChecked?: string[]
  selectedSubtitleUrl: string | null
  torrentStatus: TorrentStreamStatus | null
  /** Instant Play feedback: label + source-row key while preparing. */
  playPreparing: { label: string; releaseKey: string | null } | null
  onSelectEpisode: (season: number, episode: number) => void
  onToggleFavorite: () => void
  onBack: () => void
  onLoadStreams: () => void
  /** Play his manual pick if he made one, else Best. */
  onPlay: () => void
  /** His manual source preference for this title/episode, if any. */
  selectedRelease: Release | null
  manualPickKind: 'exact' | 'general' | null
  /** Sheet row tap: save as his preference (or clear, for Best) + play. */
  onPickSource: (release: Release, isBest: boolean) => void
  /** Clear the manual preference, back to auto Best. */
  onUseBest: () => void
  /** Opens the download options sheet — download never starts on tap. */
  onOpenDownload: (preselected: Release | null, season: number, episode: number) => void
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
  alternativesUnreachable,
  alternativesChecked = [],
  selectedSubtitleUrl,
  torrentStatus,
  playPreparing,
  onSelectEpisode,
  onToggleFavorite,
  onBack,
  onLoadStreams,
  onPlay,
  selectedRelease,
  manualPickKind,
  onPickSource,
  onUseBest,
  onOpenDownload,
  onSelectSubtitle,
  onOpenSourcesSheet,
  sourcesSheetOpen,
  onCloseSourcesSheet,
}: DetailScreenProps) {
  const title = details?.title ?? item.title
  const poster = details?.poster_url ?? item.poster_url
  const year = details?.year ?? item.year
  const mediaType = details?.media_type ?? item.media_type
  const isSeries = isSeriesMedia(details, item)

  const [heroTint, setHeroTint] = useState(() => getCachedPosterTint(poster, title))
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

  const seasons = details?.seasons ?? []
  const currentSeasonObj = useMemo(
    () => seasons.find((s) => s.number === selectedSeason) ?? seasons[0] ?? null,
    [seasons, selectedSeason],
  )
  const episodes = currentSeasonObj?.episodes ?? []

  const releases = useMemo(() => withoutPreviews(streams?.releases ?? []), [streams])
  const subtitles: SubtitleOption[] = streams?.subtitles ?? []
  // Smart folding: every provider accounted for (checking/found/none),
  // cross-provider Best pinned and used by Play by default.
  const providerGroups: ProviderGroup[] = useMemo(() => {
    const serving = streams?.served_by
    const all = ['moviebox', 'fourkhdhub', 'moviesdrive', 'hdhub4u', 'bollyflix', 'uhdmovies', 'dramachi', 'addons'] as const
    return all.map((provider) => {
      if (provider === serving) {
        const servingUnreachable =
          releases.length === 0 &&
          !(alternativesChecked.includes(provider) && !alternativesUnreachable.includes(provider)) &&
          (alternativesUnreachable.includes(provider) ||
            (streams?.no_provider?.unreachable ?? []).includes(provider))
        return {
          provider,
          releases,
          state: streamsLoading && releases.length === 0 ? 'checking' : releases.length ? 'found' : servingUnreachable ? 'unreachable' : 'none',
        } as ProviderGroup
      }
      const alt = alternatives.find((a) => a.provider === provider)
      if (alt) {
        const clean = withoutPreviews(alt.releases)
        return { provider, releases: clean, state: clean.length ? 'found' : 'none' } as ProviderGroup
      }
      return {
        provider,
        releases: [],
        state:
          alternativesLoading || streamsLoading
            ? 'checking'
            : (!(alternativesChecked.includes(provider) && !alternativesUnreachable.includes(provider)) &&
                (alternativesUnreachable.includes(provider) ||
                (streams?.no_provider?.unreachable ?? []).includes(provider) ||
                // Unchecked = never actually asked; showing it as
                // "No sources found" is a fake none (2026-12-30).
                (streams?.no_provider?.unchecked ?? []).includes(provider)))
              ? 'unreachable'
              : 'none',
      } as ProviderGroup
    })
  }, [streams, releases, alternatives, alternativesLoading, streamsLoading, alternativesUnreachable, alternativesChecked])
  // Clean unavailable state: every provider answered, none has a
  // full-length copy. Not shown on timeouts (unreachable groups) —
  // those keep Play retryable.
  const unavailable =
    !streamsLoading &&
    !alternativesLoading &&
    streams !== null &&
    releases.length === 0 &&
    alternatives.every((a) => withoutPreviews(a.releases).length === 0) &&
    providerGroups.every((g) => g.state === 'none')
  // Best hysteresis (race, 2026-12-30): fast providers paint first;
  // a late provider replaces Best only when clearly better (better
  // language tier, or score +15) — never flip-flops as results land.
  const bestRef = useRef<Release | null>(null)
  const bestRelease = useMemo(() => {
    const ranked = rankReleases(providerGroups.flatMap((g) => g.releases), {
      hasCaptions: subtitles.length > 0,
      title,
      ...runtimeScoreOpts(details?.duration, mediaType !== 'movie'),
    })
    const candidate = ranked[0]?.release
    if (!candidate) { bestRef.current = null; return undefined }
    const prev = bestRef.current
    const key = (r: Release) => `${r.provider}:${r.filename}:${r.size_bytes ?? 0}`
    if (prev && key(prev) !== key(candidate)) {
      const prevRanked = ranked.find((r) => key(r.release) === key(prev))
      if (prevRanked) {
        // Torrentio is a later option (user, 2026-12-30 12:59): a
        // late direct copy in the same language tier always
        // replaces an early torrent Best — near-equal quality/size
        // must not stay torrent just because it arrived first and
        // its seeder bonus kept the score gap under 15.
        const clearlyBetter =
          languageTier(candidate, title) < languageTier(prev, title) ||
          (languageTier(candidate, title) === languageTier(prev, title) &&
            isTorrentRelease(prev) &&
            !isTorrentRelease(candidate)) ||
          (ranked[0]?.score ?? 0) >= prevRanked.score + 15
        if (!clearlyBetter) return prev
      }
    }
    bestRef.current = candidate
    return candidate
  }, [providerGroups, subtitles.length, details?.duration, mediaType, title])

  const metaChips = useMemo(() => {
    const chips: string[] = []
    if (details?.prints) chips.push(details.prints.split(',')[0].trim())
    else chips.push(mediaType === 'movie' ? 'Movie' : mediaType === 'anime' ? 'Anime' : 'Series')
    if (year) chips.push(year)
    if (details?.duration) chips.push(details.duration)
    if (details?.imdb_rating) chips.push(`★ ${details.imdb_rating}`)
    return chips.slice(0, 4)
  }, [details, mediaType, year])

  return (
    <div
      className="relative min-h-full pb-24"
      style={{ background: '#07080b' }}
    >
      {/* No ambient wash / tinted page gradient: the backdrop fades into
          exactly this solid colour, so there is no join to see. Tint
          lives only inside the backdrop overlay below. */}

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
          onClick={() => onPlay()}
          disabled={Boolean(playPreparing)}
          aria-busy={Boolean(playPreparing)}
          className="h-9 px-4 rounded-full bg-white text-[#07080b] text-xs font-semibold flex items-center gap-1.5 shrink-0 active:scale-95 transition-transform disabled:opacity-70 max-w-[55vw]"
        >
          {playPreparing ? (
            <>
              <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" />
              <span className="truncate">{playPreparing.label}</span>
            </>
          ) : (
            <>
              <Play className="w-3.5 h-3.5 fill-current" />
              Play
            </>
          )}
        </button>
      </div>

      {/* Edge-to-edge top cinematic backdrop */}
      <div className="relative w-full h-[42vh] min-h-[280px] max-h-[420px] overflow-hidden">
        {poster && (
          <img
            src={poster}
            alt={title}
            decoding="async"
            referrerPolicy="no-referrer"
            className="w-full h-full object-cover object-top"
            style={{
              // Long smooth fade into the page colour: fully transparent
              // well before the container's bottom edge, so no edge exists.
              maskImage:
                'linear-gradient(180deg, black 0%, black 32%, rgba(0,0,0,0.88) 52%, rgba(0,0,0,0.60) 68%, rgba(0,0,0,0.32) 82%, rgba(0,0,0,0.12) 92%, transparent 100%)',
              WebkitMaskImage:
                'linear-gradient(180deg, black 0%, black 32%, rgba(0,0,0,0.88) 52%, rgba(0,0,0,0.60) 68%, rgba(0,0,0,0.32) 82%, rgba(0,0,0,0.12) 92%, transparent 100%)',
            }}
          />
        )}
        <div
          className="absolute inset-0"
          style={{
            // Tint wash that resolves to exactly the page colour (#07080b)
            // and is fully solid before the container ends — below the
            // container the page is the same solid, so colours match at
            // every y near the join and no line can form.
            background: `linear-gradient(180deg, rgba(0,0,0,0.52) 0%, rgba(0,0,0,0.08) 30%, rgba(${heroTint}, 0.14) 52%, rgba(7,8,11,0.55) 70%, rgba(7,8,11,0.88) 84%, #07080b 94%, #07080b 100%)`,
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
            onClick={() => onPlay()}
            disabled={Boolean(playPreparing) || unavailable}
            aria-busy={Boolean(playPreparing)}
            className="h-11 px-6 rounded-full bg-white text-[#07080b] text-sm font-semibold flex items-center justify-center gap-2 active:scale-[0.97] transition-transform disabled:opacity-50"
          >
            {playPreparing ? (
              <>
                <Loader2 className="w-4 h-4 animate-spin shrink-0" />
                {playPreparing.label}
              </>
            ) : unavailable ? (
              'Not available yet'
            ) : (
              <>
                <Play className="w-4 h-4 fill-current" />
                {streamsLoading
                  ? 'Loading…'
                  : isSeries
                    ? `Play S${selectedSeason} · E${selectedEpisode}`
                    : 'Play'}
              </>
            )}
          </button>

          <WatchlistMorphButton saved={isFavorited} onClick={onToggleFavorite} />

          <button
            type="button"
            onClick={() =>
              onOpenDownload(
                null,
                isSeries ? Math.max(1, selectedSeason) : 0,
                isSeries ? Math.max(1, selectedEpisode) : 0,
              )
            }
            aria-label="Download"
            className="w-11 h-11 rounded-full border border-white/18 bg-[#12141b] flex items-center justify-center text-white shrink-0 active:scale-95 transition-transform"
          >
            <Download className="w-4 h-4" />
          </button>
        </div>

        {unavailable && (
          <div className="rounded-2xl border border-white/12 bg-white/[0.04] px-4 py-3.5">
            <p className="text-sm font-semibold text-white">Not available yet</p>
            <p className="text-[13px] text-zinc-400 mt-1 leading-relaxed">
              No provider has a playable copy of this title right now. It will be hidden
              from lists and checked again later.
            </p>
          </div>
        )}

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
            </div>

            <div className="divide-y divide-white/[0.06] mt-1">
              {episodes.map((ep) => {
                const active = ep.season === selectedSeason && ep.number === selectedEpisode
                return (
                  <div
                    key={`${ep.season}-${ep.number}`}
                    className={`py-3 flex items-center gap-3 ${active ? 'bg-white/[0.03] -mx-2 px-2 rounded-xl' : ''}`}
                  >
                    <button
                      type="button"
                      onClick={() => onSelectEpisode(ep.season, ep.number)}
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
                          {active && playPreparing ? (
                            <Loader2 className="w-5 h-5 animate-spin text-white drop-shadow" />
                          ) : (
                            <span className="text-[11px] font-mono font-semibold text-white/95 drop-shadow">
                              {ep.season}×{ep.number}
                            </span>
                          )}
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

                      <button
                        type="button"
                        onClick={() => onOpenDownload(null, ep.season, ep.number)}
                        aria-label={`Download episode ${ep.number}`}
                        className="w-9 h-9 rounded-full flex items-center justify-center text-zinc-400 hover:text-white shrink-0"
                      >
                        <Download className="w-4 h-4" />
                      </button>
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
                  : bestRelease
                    ? selectedRelease
                      ? `Your pick ${selectedRelease.quality ?? 'Auto'} · ${providerLabel(selectedRelease.provider)}`
                      : `Best ${bestRelease?.quality ?? 'Auto'} · ${providerLabel(bestRelease?.provider ?? streams?.served_by ?? item.id.provider)}`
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
                  {selectedRelease
                    ? manualPickKind === 'exact'
                      ? 'Your pick for this title — Play uses it'
                      : 'Your usual pick — Play uses it'
                    : alternativesLoading || streamsLoading
                      ? 'Checking every source…'
                      : bestRelease
                        ? `Best · ${providerLabel(bestRelease.provider)}${bestRelease.quality ? ` · ${bestRelease.quality}` : ''}`
                        : 'No source yet'}
                </p>
              </div>
              <div className="flex items-center gap-1.5">
                {selectedRelease && (
                  <button
                    type="button"
                    onClick={onUseBest}
                    className="h-8 px-2.5 rounded-full bg-white/[0.08] text-xs text-zinc-200"
                  >
                    Use Best
                  </button>
                )}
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

              <SourceFolding
                groups={providerGroups}
                best={bestRelease ?? null}
                selected={selectedRelease}
                captionsAvailable={subtitles.length > 0}
                preparingKey={playPreparing?.releaseKey ?? null}
                scoreOpts={{ title, ...runtimeScoreOpts(details?.duration, mediaType !== 'movie') }}
                onPick={(rel) => {
                  // Sheet stays open while preparing: App closes it on
                  // a successful launch, and on final failure it stays
                  // open so another source can be picked. Duplicate
                  // picks while preparing are ignored.
                  if (playPreparing) return
                  onPickSource(
                    rel,
                    bestRelease != null &&
                      rel.provider === bestRelease.provider &&
                      rel.filename === bestRelease.filename,
                  )
                }}
                onDownloadRelease={(rel) => {
                  onCloseSourcesSheet()
                  onOpenDownload(
                    rel,
                    isSeries ? Math.max(1, selectedSeason) : 0,
                    isSeries ? Math.max(1, selectedEpisode) : 0,
                  )
                }}
              />
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
