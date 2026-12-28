// DownloadSheet — download NEVER starts on tap. Options first
// (language / quality / size / captions, Best marked by the smart
// picker), episode ticks INSIDE this sheet for series, then
// slide-to-download to confirm. Torrent releases are listed last and
// only used when the user explicitly picks one.

import { Check, ChevronRight, Download, X } from 'lucide-react'
import { useMemo, useRef, useState } from 'react'
import { formatBytes, type Episode, type Release, type Season } from '../../api/moviebox'
import { isDownloadableRelease, rankReleases, withoutPreviews } from '../smartPick'
import { SourceFolding, type ProviderGroup } from './SourceFolding'

export interface DownloadChoice {
  release: Release
  episodes: { season: number; number: number }[]
}

interface DownloadSheetProps {
  title: string
  isSeries: boolean
  seasons: Season[]
  initialSeason: number
  initialEpisode: number
  releases: Release[]
  releasesLoading: boolean
  captionsAvailable: boolean
  preselected?: Release | null
  onClose: () => void
  /** Fired without awaiting: the sheet closes immediately on confirm. */
  onConfirm: (choice: DownloadChoice) => void
}

export function DownloadSheet({
  title,
  isSeries,
  seasons,
  initialSeason,
  initialEpisode,
  releases,
  releasesLoading,
  captionsAvailable,
  preselected,
  onClose,
  onConfirm,
}: DownloadSheetProps) {
  const cleanReleases = useMemo(
    () => withoutPreviews(releases).filter(isDownloadableRelease),
    [releases],
  )
  const ranked = useMemo(
    () => rankReleases(cleanReleases, { forDownload: true, hasCaptions: captionsAvailable }),
    [cleanReleases, captionsAvailable],
  )
  // Same smart folding as Sources, incl. alternatives' direct releases.
  const providerGroups: ProviderGroup[] = useMemo(() => {
    const all = ['moviebox', 'fourkhdhub', 'dramachi', 'addons'] as const
    return all.map((provider) => {
      const rels = cleanReleases.filter((r) => r.provider === provider)
      return {
        provider,
        releases: rels,
        state: releasesLoading && rels.length === 0 ? 'checking' : rels.length ? 'found' : 'none',
      } as ProviderGroup
    })
  }, [cleanReleases, releasesLoading])
  const [picked, setPicked] = useState<Release | null>(
    preselected && isDownloadableRelease(preselected) ? preselected : null,
  )
  const chosen =
    picked && isDownloadableRelease(picked) ? picked : (ranked[0]?.release ?? null)

  const [sheetSeason, setSheetSeason] = useState(
    Math.max(1, initialSeason || seasons[0]?.number || 1),
  )
  // Series always ticks a real episode — S1E1 when seasons have not
  // loaded yet, never season/episode 0.
  const [ticked, setTicked] = useState<Set<string>>(
    () =>
      new Set(
        isSeries ? [`${Math.max(1, initialSeason)}:${Math.max(1, initialEpisode)}`] : [],
      ),
  )
  const confirmedRef = useRef(false)
  const [slide, setSlide] = useState(0) // 0..1
  const trackRef = useRef<HTMLDivElement | null>(null)
  const draggingRef = useRef(false)

  const seasonObj = seasons.find((s) => s.number === sheetSeason) ?? seasons[0]
  const episodes: Episode[] = seasonObj?.episodes ?? []
  const tickedCount = ticked.size
  const countLabel = isSeries ? Math.max(1, tickedCount) : 1

  const toggleEp = (season: number, number: number) => {
    const key = `${season}:${number}`
    setTicked((prev) => {
      const next = new Set(prev)
      if (next.has(key)) next.delete(key)
      else next.add(key)
      return next
    })
  }

  const tickSeason = (season: Season) => {
    setTicked((prev) => {
      const next = new Set(prev)
      const allOn = season.episodes.every((e) => next.has(`${season.number}:${e.number}`))
      for (const e of season.episodes) {
        const key = `${season.number}:${e.number}`
        if (allOn) next.delete(key)
        else next.add(key)
      }
      return next
    })
  }

  const confirm = () => {
    if (!chosen || confirmedRef.current) return
    if (isSeries && tickedCount === 0) return
    confirmedRef.current = true
    const eps = isSeries
      ? [...ticked]
          .map((k) => {
            const [season, number] = k.split(':').map(Number)
            return { season: Math.max(1, season), number: Math.max(1, number) }
          })
          .sort((a, b) => a.season - b.season || a.number - b.number)
      : [{ season: 0, number: 0 }]
    // Instant add: fire and close now. Entry creation / batch episode
    // fetches happen in the background — the sheet never hangs on
    // "Adding to Downloads…" while a provider resolves.
    onConfirm({ release: chosen, episodes: eps })
    onClose()
  }

  const slideMove = (clientX: number) => {
    const track = trackRef.current
    if (!track) return
    const rect = track.getBoundingClientRect()
    const usable = rect.width - 52
    const next = Math.min(1, Math.max(0, (clientX - rect.left - 26) / usable))
    setSlide(next)
    if (next >= 0.92 && draggingRef.current) {
      draggingRef.current = false
      confirm()
    }
  }

  return (
    <div className="fixed inset-0 z-[60] bg-black/75 flex items-end justify-center" onClick={onClose}>
      <div
        onClick={(e) => e.stopPropagation()}
        className="bc-glass w-full max-w-2xl max-h-[86dvh] rounded-t-3xl flex flex-col overflow-hidden"
        role="dialog"
        aria-modal="true"
        aria-label={`Download ${title}`}
      >
        <div className="px-4 py-3.5 border-b border-white/[0.08] flex items-center justify-between gap-2 shrink-0">
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-white truncate">
              Download{isSeries && countLabel > 1 ? ` ${countLabel} episodes` : ''}
            </h2>
            <p className="text-xs text-zinc-400 truncate">{title}</p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close download options"
            className="w-8 h-8 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-300 shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="overflow-y-auto px-4 py-3.5 space-y-4">
          {/* Episode ticks — inside the sheet, never a separate mode */}
          {isSeries && seasons.length > 0 && (
            <section className="space-y-2.5">
              <div className="flex items-center justify-between">
                <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
                  Episodes · {tickedCount} selected
                </h3>
                <button
                  type="button"
                  onClick={() => setTicked(new Set())}
                  className="text-xs text-zinc-400 hover:text-white"
                >
                  Clear
                </button>
              </div>
              <div className="flex gap-1.5 overflow-x-auto no-scrollbar">
                {seasons.map((s) => {
                  const on = s.episodes.filter((e) => ticked.has(`${s.number}:${e.number}`)).length
                  return (
                    <button
                      key={s.number}
                      type="button"
                      onClick={() => setSheetSeason(s.number)}
                      className={`h-8 px-3 rounded-full text-xs font-medium shrink-0 ${
                        s.number === sheetSeason
                          ? 'bg-white text-[#07080b]'
                          : 'bg-white/[0.07] text-zinc-300'
                      }`}
                    >
                      S{s.number}
                      {on > 0 ? ` · ${on}` : ''}
                    </button>
                  )
                })}
                {seasonObj && (
                  <button
                    type="button"
                    onClick={() => tickSeason(seasonObj)}
                    className="h-8 px-3 rounded-full text-xs bg-white/[0.07] text-zinc-200 shrink-0"
                  >
                    Select season
                  </button>
                )}
              </div>
              <div className="flex flex-wrap gap-1.5 max-h-32 overflow-y-auto pr-1">
                {episodes.map((ep) => {
                  const on = ticked.has(`${ep.season}:${ep.number}`)
                  const current = ep.season === initialSeason && ep.number === initialEpisode
                  return (
                    <button
                      key={`${ep.season}-${ep.number}`}
                      type="button"
                      onClick={() => toggleEp(ep.season, ep.number)}
                      aria-pressed={on}
                      className={`h-9 min-w-11 px-2 rounded-xl text-xs font-semibold flex items-center justify-center gap-1 ${
                        on
                          ? 'bg-white text-[#07080b]'
                          : 'bg-white/[0.07] text-zinc-300 border border-white/[0.08]'
                      } ${current && !on ? 'border-white/40' : ''}`}
                    >
                      {on && <Check className="w-3.5 h-3.5" />}E{ep.number}
                    </button>
                  )
                })}
              </div>
            </section>
          )}

          {isSeries && seasons.length === 0 && (
            <section className="space-y-2.5">
              <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
                Episodes · {tickedCount} selected
              </h3>
              <div className="flex flex-wrap gap-1.5">
                {[...ticked].map((k) => {
                  const [se, ep] = k.split(':').map(Number)
                  return (
                    <button
                      key={k}
                      type="button"
                      onClick={() => toggleEp(se, ep)}
                      aria-pressed
                      className="h-9 min-w-11 px-2 rounded-xl text-xs font-semibold flex items-center justify-center gap-1 bg-white text-[#07080b]"
                    >
                      <Check className="w-3.5 h-3.5" />S{se}E{ep}
                    </button>
                  )
                })}
                {tickedCount === 0 && (
                  <button
                    type="button"
                    onClick={() =>
                      toggleEp(Math.max(1, initialSeason), Math.max(1, initialEpisode))
                    }
                    className="h-9 min-w-11 px-2 rounded-xl text-xs font-semibold bg-white/[0.07] text-zinc-300 border border-white/[0.08]"
                  >
                    S{Math.max(1, initialSeason)}E{Math.max(1, initialEpisode)}
                  </button>
                )}
              </div>
            </section>
          )}

          {/* Source options, smart-ranked, Best marked */}
          <section className="space-y-2">
            <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
              Quality & source
            </h3>
            {releasesLoading && ranked.length === 0 ? (
              <p className="py-8 text-center text-xs text-zinc-400">Finding download options…</p>
            ) : ranked.length === 0 ? (
              <p className="py-8 text-center text-xs text-zinc-500">
                No downloadable source found for this title yet.
              </p>
            ) : (
              <SourceFolding
                groups={providerGroups}
                best={ranked[0]?.release ?? null}
                selected={chosen}
                forDownload
                captionsAvailable={captionsAvailable}
                onPick={setPicked}
              />
            )}
            <p className="text-[11px] text-zinc-500 px-0.5">Saves to Download/Playora</p>
          </section>
        </div>

        {/* Slide to download */}
        <div className="px-4 pt-2 pb-[max(1rem,env(safe-area-inset-bottom))] shrink-0">
          <div
            ref={trackRef}
            className={`relative h-[52px] rounded-full overflow-hidden select-none touch-none ${
              chosen && (!isSeries || tickedCount > 0) ? 'bg-white/[0.10]' : 'bg-white/[0.05] opacity-50'
            }`}
            onPointerDown={(e) => {
              if (!chosen) return
              draggingRef.current = true
              ;(e.target as HTMLElement).setPointerCapture?.(e.pointerId)
              slideMove(e.clientX)
            }}
            onPointerMove={(e) => {
              if (draggingRef.current) slideMove(e.clientX)
            }}
            onPointerUp={() => {
              draggingRef.current = false
              setSlide(0)
            }}
            onPointerCancel={() => {
              draggingRef.current = false
              setSlide(0)
            }}
          >
            <div
              className="absolute inset-y-0 left-0 bg-white/15"
              style={{ width: `${slide * 100}%` }}
            />
            <p className="absolute inset-0 flex items-center justify-center text-[13px] font-medium text-zinc-200 pointer-events-none">
              {isSeries && tickedCount === 0
                ? 'Select at least one episode'
                : `Slide to download${isSeries && countLabel > 1 ? ` ${countLabel} episodes` : ''}`}
            </p>
            <div
              className="absolute top-1 w-11 h-11 rounded-full bg-white text-[#07080b] flex items-center justify-center shadow-lg pointer-events-none"
              style={{ left: `calc(4px + ${slide} * (100% - 52px))` }}
            >
              <span className="flex items-center">
                <Download className="w-4 h-4" />
                <ChevronRight className="w-3.5 h-3.5 -ml-1.5" />
              </span>
            </div>
          </div>
        </div>
      </div>
    </div>
  )
}
