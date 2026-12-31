// SourceFolding — smart folding restored from the old UI (user,
// 2026-12-28): providers folded/grouped and reorganized, best already
// selected by default, scroll through folded groups. Inside a group:
// top 6 ranked + "Show all N", huge files behind "Show larger files".
// Cross-provider Best pinned at the top. Every provider is accounted
// for: checking / found / none — never silently missing.
//
// Row design (user, 2026-12-28): every source must read at one glance
// — quality badge large on the left, language chip prominent (Hindi
// white, first), size large right-aligned, provider + Torrent/Direct
// + seeders + captions on the meta line, BEST/selected unmistakable.
// No filename/movie name in rows at all. No green; white wins.

import { Captions, Check, ChevronDown, Download, Loader2, Star, Users } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'
import { formatBytes, type ProviderKind, type Release } from '../../api/moviebox'
import { dedupeReleaseList } from '../releaseIdentity'
import { audioLanguages, preferredLanguageLabel, rankReleases, type RankedRelease, type ScoreOptions } from '../smartPick'
import { providerLabel } from '../types'

export interface ProviderGroup {
  provider: ProviderKind
  releases: Release[]
  state: 'checking' | 'found' | 'none' | 'unreachable'
  error?: string
}

const FOLD_AT = 6
const HUGE_BYTES = 8 * 1024 * 1024 * 1024

/** "2160p" / "1080p" / … — one clear label whatever the provider sent. */
function qualityLabel(rel: Release): string {
  const q = (rel.quality ?? '').toLowerCase()
  if (q.includes('2160') || q.includes('4k')) return '2160p'
  if (q.includes('1440')) return '1440p'
  if (q.includes('1080')) return '1080p'
  if (q.includes('720')) return '720p'
  if (q.includes('480')) return '480p'
  if (q.includes('360')) return '360p'
  return rel.quality?.trim() || 'Auto'
}

/** The one language shown (user rule, 2026-12-30): Hindi if
 *  present, else English, else Original. No multi/dual labels. */
function languagesOf(rel: Release, title?: string | null, pinned = false): string[] {
  // Pinned/simple row: selected language only. Dropdown rows: both chips.
  return pinned
    ? [preferredLanguageLabel(rel, title)]
    : audioLanguages(rel, title)
}

/** Best language present in the group, one chip only. */
function groupLanguages(ranked: RankedRelease[], title?: string | null): string[] {
  const labels = ranked.map((r) => preferredLanguageLabel(r.release, title))
  if (labels.includes('Hindi')) return ['Hindi']
  if (labels.includes('English')) return ['English']
  return ['Original']
}

function sizeRange(ranked: RankedRelease[]): string | null {
  const sizes = ranked
    .map((r) => r.release.size_bytes ?? 0)
    .filter((n) => n > 0)
  if (sizes.length === 0) return null
  const min = Math.min(...sizes)
  const max = Math.max(...sizes)
  return min === max ? formatBytes(min) : `${formatBytes(min)} – ${formatBytes(max)}`
}

function seedersLabel(seeders: number): string {
  const n = seeders >= 1000 ? `${(seeders / 1000).toFixed(1)}k` : `${seeders}`
  return `${n} seeders`
}

function LanguageChip({ lang }: { lang: string }) {
  const hindi = lang.toLowerCase() === 'hindi'
  return (
    <span
      className={`h-6 px-2.5 rounded-full text-[11px] flex items-center shrink-0 ${
        hindi
          ? 'bg-white text-[#07080b] font-bold'
          : 'bg-white/[0.12] text-zinc-100 font-semibold'
      }`}
    >
      {lang}
    </span>
  )
}

export function SourceFolding({
  groups,
  best,
  selected,
  forDownload = false,
  captionsAvailable = false,
  preparingKey = null,
  scoreOpts,
  onPick,
  onDownloadRelease,
}: {
  groups: ProviderGroup[]
  /** Cross-provider Best, pinned at top and used by Play by default. */
  best: Release | null
  selected?: Release | null
  forDownload?: boolean
  captionsAvailable?: boolean
  /** Row key (`provider:filename:size`) currently preparing to play:
   *  that row spins and duplicate picks are ignored. */
  preparingKey?: string | null
  scoreOpts?: Pick<ScoreOptions, 'runtimeMinutes' | 'isEpisode' | 'title'>
  onPick: (release: Release) => void
  onDownloadRelease?: (release: Release) => void
}) {
  const rankedGroups = useMemo(
    () =>
      groups.map((g) => ({
        ...g,
        // Identity dedupe (phase 3): infohash/mirror+size, never
        // filename alone — same name at another size/encode is a
        // different option; duplicates merge mirrors/seeders in.
        ranked: rankReleases(
          dedupeReleaseList(g.releases),
          { forDownload, hasCaptions: captionsAvailable, ...scoreOpts },
        ),
      })),
    [groups, forDownload, captionsAvailable, scoreOpts],
  )
  // Provider ranking (user, 2026-12-28): the selected/Best provider's
  // group first; other groups WITH sources ranked by their best
  // option's smart score; checking groups next; no-source groups at
  // the bottom, still shown. While any group is still checking the
  // relative order is frozen (last settled order, else the original
  // order) so groups never jump around as results trickle in — only
  // the pinned selected/Best group may move to the top. One full
  // re-sort happens once every group has settled.
  const settledOrderRef = useRef<ProviderKind[] | null>(null)
  const pinnedProvider = (selected ?? best)?.provider ?? null
  const anyChecking = rankedGroups.some((g) => g.state === 'checking')
  const orderedGroups = useMemo(() => {
    let ordered: typeof rankedGroups
    if (anyChecking) {
      const frozen = settledOrderRef.current
      ordered = frozen
        ? [...rankedGroups].sort((a, b) => {
            const ia = frozen.indexOf(a.provider)
            const ib = frozen.indexOf(b.provider)
            return (ia < 0 ? frozen.length : ia) - (ib < 0 ? frozen.length : ib)
          })
        : [...rankedGroups]
    } else {
      const tier = (g: (typeof rankedGroups)[number]) =>
        g.ranked.length > 0 ? 0 : g.state === 'checking' ? 1 : 2
      ordered = rankedGroups
        .map((g, i) => ({ g, i }))
        .sort((a, b) => {
          const t = tier(a.g) - tier(b.g)
          if (t !== 0) return t
          const score = (b.g.ranked[0]?.score ?? 0) - (a.g.ranked[0]?.score ?? 0)
          return score !== 0 ? score : a.i - b.i
        })
        .map((x) => x.g)
    }
    if (pinnedProvider) {
      const i = ordered.findIndex((g) => g.provider === pinnedProvider)
      if (i > 0) {
        const [pinned] = ordered.splice(i, 1)
        ordered.unshift(pinned)
      }
    }
    return ordered
  }, [rankedGroups, anyChecking, pinnedProvider])
  useEffect(() => {
    if (!anyChecking) {
      settledOrderRef.current = orderedGroups.map((g) => g.provider)
    }
  }, [anyChecking, orderedGroups])
  const [openProvider, setOpenProvider] = useState<ProviderKind | null>(null)
  const [showAll, setShowAll] = useState<Set<string>>(new Set())
  const [showHuge, setShowHuge] = useState<Set<string>>(new Set())

  const toggleIn = (set: Set<string>, key: string) => {
    const next = new Set(set)
    if (next.has(key)) next.delete(key)
    else next.add(key)
    return next
  }

  const row = (r: RankedRelease, pinned = false) => {
    const rel = r.release
    const isPreparing =
      preparingKey !== null &&
      preparingKey === `${rel.provider}:${rel.filename}:${rel.size_bytes ?? 0}`
    const rowKey = (x: Release) => `${x.provider}:${x.filename}:${x.size_bytes ?? 0}`
    const isSel =
      selected !== null && selected !== undefined
        ? rowKey(selected) === rowKey(rel)
        : best !== null && rowKey(best) === rowKey(rel)
    const isBestRow = pinned || (best !== null && rowKey(rel) === rowKey(best))
    const quality = qualityLabel(rel)
    const languages = languagesOf(rel, scoreOpts?.title, pinned)
    const size = rel.size_bytes ? formatBytes(rel.size_bytes) : null
    // Inside an unfolded group the header already names the provider
    // (and Torrentio = torrent), so rows don't repeat it — the space
    // goes to quality/language/size/seeders/captions. Only the pinned
    // Best row outside any group keeps provider + Torrent/Direct.
    const meta = pinned
      ? [
          providerLabel(rel.provider),
          r.torrent ? 'Torrent' : 'Direct',
          rel.codec ? rel.codec.toUpperCase() : null,
        ]
          .filter(Boolean)
          .join(' · ')
      : (rel.codec?.toUpperCase() ?? '')
    return (
      <div
        key={`${rel.provider}-${rel.filename}-${rel.size_bytes ?? 0}-${pinned ? 'pin' : 'row'}`}
        className={`rounded-2xl flex items-stretch gap-2 p-2.5 ${
          isSel
            ? 'border-2 border-white bg-white/[0.12]'
            : isBestRow
              ? 'border border-white/60 bg-white/[0.08]'
              : 'border border-white/[0.08] bg-[#141720]'
        }`}
      >
        <button
          type="button"
          onClick={() => onPick(rel)}
          disabled={preparingKey !== null}
          aria-busy={isPreparing}
          aria-pressed={isSel}
          aria-label={[
            quality,
            languages.join(', ') || null,
            size,
            providerLabel(rel.provider),
            r.torrent ? 'Torrent' : 'Direct',
            isBestRow ? 'Best' : null,
            isSel ? 'Selected' : null,
          ]
            .filter(Boolean)
            .join(', ')}
          className="min-w-0 flex-1 flex items-stretch gap-3 text-left"
        >
          {/* Quality — large badge, first thing the eye lands on */}
          <span
            className={`w-[68px] shrink-0 rounded-xl flex flex-col items-center justify-center gap-0.5 px-1 py-2 ${
              isSel || isBestRow
                ? 'bg-white text-[#07080b]'
                : 'bg-white/[0.10] text-white border border-white/[0.12]'
            }`}
          >
            <span className="text-[16px] font-extrabold leading-none tracking-tight">
              {quality}
            </span>
            {quality === '2160p' && (
              <span className="text-[9px] font-bold uppercase tracking-widest opacity-70">
                4K
              </span>
            )}
          </span>

          <span className="min-w-0 flex-1 flex flex-col justify-center gap-1.5 py-0.5">
            {/* BEST / language / captions — prominent chips */}
            <span className="flex items-center gap-1.5 flex-wrap">
              {isBestRow && (
                <span className="h-6 px-2.5 rounded-full bg-white text-[#07080b] text-[11px] font-extrabold uppercase tracking-wide flex items-center gap-1 shrink-0">
                  <Star className="w-3 h-3 fill-current" />
                  Best
                </span>
              )}
              {languages.slice(0, 2).map((lang) => (
                <LanguageChip key={lang} lang={lang} />
              ))}
              {languages.length > 2 && (
                <span className="text-[11px] font-semibold text-zinc-300">
                  +{languages.length - 2}
                </span>
              )}
              {isSel && !isBestRow && (
                <span className="h-6 px-2.5 rounded-full border border-white text-white text-[11px] font-bold flex items-center shrink-0">
                  Selected
                </span>
              )}
            </span>
            {/* Pinned: provider · Torrent/Direct · codec. In-group:
                seeders/codec only — header already says the rest. */}
            {(meta || (r.torrent && typeof rel.seeders === 'number')) && (
            <span className="flex items-center gap-1.5 text-[11px] font-medium text-zinc-300 truncate">
              {meta && <span className="truncate">{meta}</span>}
              {r.torrent && typeof rel.seeders === 'number' && (
                <span
                  className={`flex items-center gap-1 shrink-0 font-semibold ${
                    rel.seeders > 0 ? 'text-zinc-100' : 'text-rose-300'
                  }`}
                >
                  <Users className="w-3.5 h-3.5" />
                  {seedersLabel(rel.seeders)}
                </span>
              )}
            </span>
            )}
            {/* No movie name/filename in source rows at all (user
                2026-12-28): only what differs between sources. */}
          </span>

          {/* Size — large, right-aligned; check under it when selected */}
          <span className="shrink-0 flex flex-col items-end justify-center gap-1.5 pl-1">
            <span
              className={`text-[15px] font-bold whitespace-nowrap ${
                size ? 'text-white' : 'text-zinc-600'
              }`}
            >
              {size ?? '—'}
            </span>
            {isPreparing ? (
              <span className="w-6 h-6 rounded-full bg-white text-[#07080b] flex items-center justify-center">
                <Loader2 className="w-4 h-4 animate-spin" />
              </span>
            ) : (
              isSel && (
                <span className="w-6 h-6 rounded-full bg-white text-[#07080b] flex items-center justify-center">
                  <Check className="w-4 h-4" strokeWidth={3} />
                </span>
              )
            )}
          </span>
        </button>
        {onDownloadRelease && (
          <button
            type="button"
            onClick={() => onDownloadRelease(rel)}
            aria-label="Download this source"
            className="w-9 h-9 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-200 shrink-0 self-center"
          >
            <Download className="w-4 h-4" />
          </button>
        )}
      </div>
    )
  }

  const bestRanked = best
    ? rankReleases([best], { forDownload, hasCaptions: captionsAvailable, ...scoreOpts })[0]
    : null

  return (
    <div className="space-y-2.5">
      {bestRanked && row(bestRanked, true)}
      {orderedGroups.map((g) => {
        // Settled empty providers collapse to one line at the bottom
        // (2026-12-30): accounted for, not decorative full cards.
        if (g.ranked.length === 0 && g.state !== 'checking') {
          return (
            <div
              key={g.provider}
              className="rounded-xl border border-white/[0.05] px-3.5 py-2 flex items-center gap-2 text-[12px]"
            >
              <span className="font-medium text-zinc-400">{providerLabel(g.provider)}</span>
              <span className="text-zinc-500 truncate">
                {g.state === 'unreachable'
                  ? (g.error ? `Couldn't check · ${g.error}` : "Couldn't check")
                  : 'No sources found'}
              </span>
            </div>
          )
        }
        const open = openProvider === g.provider
        const huge = g.ranked.filter((r) => (r.release.size_bytes ?? 0) > HUGE_BYTES)
        const normal = g.ranked.filter((r) => (r.release.size_bytes ?? 0) <= HUGE_BYTES)
        const pool = showHuge.has(g.provider) ? [...normal, ...huge] : normal
        const visible = showAll.has(g.provider) ? pool : pool.slice(0, FOLD_AT)
        const languages = groupLanguages(g.ranked, scoreOpts?.title)
        const range = sizeRange(g.ranked)
        const bestQuality = g.ranked[0] ? qualityLabel(g.ranked[0].release) : null
        return (
          <div key={g.provider} className="rounded-2xl border border-white/[0.08] overflow-hidden">
            <button
              type="button"
              onClick={() => setOpenProvider(open ? null : g.provider)}
              aria-expanded={open}
              className="w-full px-3.5 py-3 flex items-center gap-2.5 bg-white/[0.04] text-left"
            >
              <span className="min-w-0 flex-1">
                <span className="block text-[13px] font-semibold text-white">
                  {providerLabel(g.provider)}
                </span>
                {g.state === 'checking' && g.ranked.length === 0 ? (
                  <span className="flex items-center gap-1.5 text-[11px] text-zinc-400 mt-1">
                    <Loader2 className="w-3 h-3 animate-spin" /> Checking…
                  </span>
                ) : g.state === 'unreachable' && g.ranked.length === 0 ? (
                  <span className="block text-[11px] text-zinc-400 mt-1 truncate">
                    {g.error ? `Couldn't check · ${g.error}` : "Couldn't check — try again"}
                  </span>
                ) : g.ranked.length === 0 ? (
                  <span className="block text-[11px] text-zinc-400 mt-1">
                    No sources found
                  </span>
                ) : (
                  <span className="flex items-center gap-1.5 flex-wrap mt-1.5">
                    {languages.slice(0, 3).map((lang) => (
                      <LanguageChip key={lang} lang={lang} />
                    ))}
                    {languages.length > 3 && (
                      <span className="text-[11px] font-semibold text-zinc-300">
                        +{languages.length - 3}
                      </span>
                    )}
                    <span className="text-[11px] font-medium text-zinc-300">
                      {[
                        bestQuality ? `Best ${bestQuality}` : null,
                        range,
                      ]
                        .filter(Boolean)
                        .join(' · ')}
                    </span>
                  </span>
                )}
              </span>
              {g.ranked.length > 0 && (
                <span className="h-6 min-w-6 px-2 rounded-full bg-white/[0.10] text-white text-[11px] font-bold flex items-center justify-center shrink-0">
                  {g.ranked.length}
                </span>
              )}
              <ChevronDown
                className={`w-4 h-4 text-zinc-400 shrink-0 transition-transform ${open ? 'rotate-180' : ''}`}
              />
            </button>
            {open && (
              <div className="p-2.5 space-y-2">
                {g.state === 'checking' && g.ranked.length === 0 && (
                  <p className="py-3 text-center text-xs text-zinc-500">Checking this provider…</p>
                )}
                {g.state === 'unreachable' && g.ranked.length === 0 && (
                  <p className="py-3 text-center text-xs text-zinc-500">
                    Couldn't reach {providerLabel(g.provider)} just now
                    {g.error ? ` (${g.error})` : ''}. This doesn't mean it has no source — try again in a bit.
                  </p>
                )}
                {g.state === 'none' && g.ranked.length === 0 && (
                  <p className="py-3 text-center text-xs text-zinc-500">
                    No working sources on {providerLabel(g.provider)} for this title.
                  </p>
                )}
                {visible.map((r) => row(r))}
                {pool.length > FOLD_AT && (
                  <button
                    type="button"
                    onClick={() => setShowAll((s) => toggleIn(s, g.provider))}
                    className="w-full h-9 rounded-xl bg-white/[0.06] text-xs font-medium text-zinc-200"
                  >
                    {showAll.has(g.provider)
                      ? 'Show fewer'
                      : `Show all ${pool.length} options`}
                  </button>
                )}
                {huge.length > 0 && (
                  <button
                    type="button"
                    onClick={() => setShowHuge((s) => toggleIn(s, g.provider))}
                    className="w-full h-9 rounded-xl bg-white/[0.04] text-xs text-zinc-400"
                  >
                    {showHuge.has(g.provider)
                      ? 'Hide larger files'
                      : `Show larger files (${huge.length} over 8 GB)`}
                  </button>
                )}
              </div>
            )}
          </div>
        )
      })}
    </div>
  )
}
