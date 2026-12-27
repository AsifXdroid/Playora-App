// SourceFolding — smart folding restored from the old UI (user,
// 2026-12-28): providers folded/grouped and reorganized, best already
// selected by default, scroll through folded groups. Inside a group:
// top 6 ranked + "Show all N", huge files behind "Show larger files".
// Cross-provider Best pinned at the top. Every provider is accounted
// for: checking / found / none — never silently missing.

import { Check, ChevronDown, Download } from 'lucide-react'
import { useMemo, useState } from 'react'
import { formatBytes, type ProviderKind, type Release } from '../../api/moviebox'
import { isHindi, rankReleases, type RankedRelease } from '../smartPick'
import { providerLabel } from '../types'

export interface ProviderGroup {
  provider: ProviderKind
  releases: Release[]
  state: 'checking' | 'found' | 'none'
}

const FOLD_AT = 6
const HUGE_BYTES = 8 * 1024 * 1024 * 1024

function releaseLine(rel: Release): string {
  return [
    isHindi(rel) ? 'Hindi' : rel.language,
    rel.size_bytes ? formatBytes(rel.size_bytes) : null,
    typeof rel.seeders === 'number' ? `${rel.seeders} seeders` : null,
  ]
    .filter(Boolean)
    .join(' · ')
}

function groupSummary(ranked: RankedRelease[]): string {
  if (ranked.length === 0) return ''
  const best = ranked[0].release
  const audios = new Set(
    ranked.map((r) => (isHindi(r.release) ? 'Hindi' : r.release.language)).filter(Boolean),
  )
  return [
    best.quality ? `Best ${best.quality}` : null,
    [...audios].slice(0, 2).join(', ') || null,
    `${ranked.length} option${ranked.length === 1 ? '' : 's'}`,
  ]
    .filter(Boolean)
    .join(' · ')
}

export function SourceFolding({
  groups,
  best,
  selected,
  forDownload = false,
  captionsAvailable = false,
  onPick,
  onDownloadRelease,
}: {
  groups: ProviderGroup[]
  /** Cross-provider Best, pinned at top and used by Play by default. */
  best: Release | null
  selected?: Release | null
  forDownload?: boolean
  captionsAvailable?: boolean
  onPick: (release: Release) => void
  onDownloadRelease?: (release: Release) => void
}) {
  const rankedGroups = useMemo(
    () =>
      groups.map((g) => ({
        ...g,
        ranked: rankReleases(
          g.releases.filter(
            (r, i, arr) => arr.findIndex((x) => x.filename === r.filename) === i,
          ),
          { forDownload, hasCaptions: captionsAvailable },
        ),
      })),
    [groups, forDownload, captionsAvailable],
  )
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
    const isSel = selected === rel || (!selected && best === rel)
    return (
      <div
        key={`${rel.provider}-${rel.filename}-${rel.size_bytes ?? 0}-${pinned ? 'pin' : 'row'}`}
        className={`rounded-2xl border p-3 flex items-center gap-3 ${
          pinned
            ? 'border-white/50 bg-white/[0.10]'
            : isSel
              ? 'border-white bg-white/[0.08]'
              : 'border-white/[0.08] bg-[#141720]'
        }`}
      >
        <button type="button" onClick={() => onPick(rel)} className="min-w-0 flex-1 text-left">
          <p className="text-xs font-semibold text-white truncate">
            {pinned ? '★ Best · ' : ''}
            {rel.quality || 'Auto'} · {providerLabel(rel.provider)}
            {r.torrent ? ' · Torrent' : ''}
          </p>
          <p className="text-[11px] text-zinc-400 truncate mt-0.5">{rel.filename}</p>
          {releaseLine(rel) && (
            <p className="text-[11px] text-zinc-500 mt-0.5">{releaseLine(rel)}</p>
          )}
        </button>
        {isSel && <Check className="w-4 h-4 text-white shrink-0" />}
        {onDownloadRelease && (
          <button
            type="button"
            onClick={() => onDownloadRelease(rel)}
            aria-label="Download this source"
            className="w-9 h-9 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-200 shrink-0"
          >
            <Download className="w-4 h-4" />
          </button>
        )}
      </div>
    )
  }

  const bestRanked = best
    ? rankReleases([best], { forDownload, hasCaptions: captionsAvailable })[0]
    : null

  return (
    <div className="space-y-2.5">
      {bestRanked && row(bestRanked, true)}
      {rankedGroups.map((g) => {
        const open = openProvider === g.provider
        const huge = g.ranked.filter((r) => (r.release.size_bytes ?? 0) > HUGE_BYTES)
        const normal = g.ranked.filter((r) => (r.release.size_bytes ?? 0) <= HUGE_BYTES)
        const pool = showHuge.has(g.provider) ? [...normal, ...huge] : normal
        const visible = showAll.has(g.provider) ? pool : pool.slice(0, FOLD_AT)
        return (
          <div key={g.provider} className="rounded-2xl border border-white/[0.08] overflow-hidden">
            <button
              type="button"
              onClick={() => setOpenProvider(open ? null : g.provider)}
              aria-expanded={open}
              className="w-full px-3.5 py-3 flex items-center justify-between gap-2 bg-white/[0.04] text-left"
            >
              <span className="min-w-0">
                <span className="block text-[13px] font-semibold text-white">
                  {providerLabel(g.provider)}
                </span>
                <span className="block text-[11px] text-zinc-400 truncate mt-0.5">
                  {g.state === 'checking'
                    ? 'Checking…'
                    : g.ranked.length === 0
                      ? 'No sources found'
                      : groupSummary(g.ranked)}
                </span>
              </span>
              <ChevronDown
                className={`w-4 h-4 text-zinc-400 shrink-0 transition-transform ${open ? 'rotate-180' : ''}`}
              />
            </button>
            {open && (
              <div className="p-2.5 space-y-2">
                {g.state === 'checking' && g.ranked.length === 0 && (
                  <p className="py-3 text-center text-xs text-zinc-500">Checking this provider…</p>
                )}
                {g.state !== 'checking' && g.ranked.length === 0 && (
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
