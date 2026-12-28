// LibraryScreen — History + Downloads only (Saved lives behind the
// heart on Home). History delete = long-press → delete option →
// confirmation popup; no slide-to-delete, no Clear all.
//
// Downloads bunching rule (exact, user 2026-12-28): ONLY completed
// episodes go inside a series bunch. Downloading / Preparing / Waiting
// / Paused / Failed entries always stay top-level visible, never
// inside a bunch. Completed series = one bunch row (poster, title,
// N episodes, total size); tap expands the episode list sorted by
// season/episode, each episode plays (with the sorted completed queue
// for auto-next) and deletes via the centred confirm. Completed
// movies are single playable rows. On-device files are deduped
// against finished downloads and completed series files join the
// same bunch logic. No plates, no file paths, white not green.

import { ChevronDown, Pause, Play, RotateCw, Trash2 } from 'lucide-react'
import { useMemo, useRef, useState } from 'react'
import {
  formatBytes,
  type LocalMediaFile,
  type UiDownloadItem,
  type UiHistoryItem,
} from '../../api/moviebox'
import { PosterArt } from '../../components/PosterArt'
import type { ConfirmDeleteRequest } from '../components/ConfirmDelete'
import { plainDownloadReason } from '../smartPick'
import { formatSpeed, type LibraryTab } from '../types'

interface LibraryScreenProps {
  tab: LibraryTab
  onTabChange: (tab: LibraryTab) => void
  history: UiHistoryItem[]
  downloads: UiDownloadItem[]
  localFiles: LocalMediaFile[]
  onResumeHistory: (h: UiHistoryItem) => void
  onRemoveHistory: (h: UiHistoryItem) => void
  onPauseDownload: (id: string) => void
  onRetryDownload: (id: string) => void
  onDeleteDownload: (id: string) => void
  /** Play a finished download; queue = sorted completed episodes for auto-next. */
  onPlayDownload: (item: UiDownloadItem, queue: UiDownloadItem[]) => void
  onDeleteLocalFile: (path: string) => void
  requestConfirm: (req: ConfirmDeleteRequest) => void
}

type DlGroup = 'active' | 'paused' | 'failed' | 'finished'

/** Clean display title: never show a file path or extension clutter. */
export function cleanTitle(raw: string): string {
  let t = (raw ?? '').trim()
  // Strip any directory path ( /storage/.../Movie.mkv → Movie.mkv )
  t = t.split(/[\\/]/).filter(Boolean).pop() ?? t
  t = t.replace(/\.(mp4|mkv|webm|avi|mov|m4v|part)$/i, '')
  return t.replace(/[._]+/g, ' ').replace(/\s+/g, ' ').trim() || 'Video'
}

/** Parse SxxExx (or "Season 1 Episode 2") out of a title, if present. */
export function parseEpisodeTag(
  raw: string,
): { season: number; episode: number } | null {
  const t = cleanTitle(raw)
  const m =
    t.match(/\bS(\d{1,2})\s*E(\d{1,3})\b/i) ??
    t.match(/\bSeason\s+(\d{1,2})\s+Episode\s+(\d{1,3})\b/i)
  if (!m) return null
  const season = Number(m[1])
  const episode = Number(m[2])
  return season > 0 && episode > 0 ? { season, episode } : null
}

function episodeOf(d: UiDownloadItem): { season: number; episode: number } | null {
  if (d.season > 0 && d.episode > 0) return { season: d.season, episode: d.episode }
  return parseEpisodeTag(d.title)
}

function isSeriesItem(d: UiDownloadItem): boolean {
  return d.is_series || episodeOf(d) !== null
}

/** Series title with the SxxExx tag (and anything after it) removed. */
export function seriesTitleOf(raw: string): string {
  const t = cleanTitle(raw)
  const stripped = t
    .replace(/\s*[-–—:]?\s*\bS\d{1,2}\s*E\d{1,3}\b.*$/i, '')
    .replace(/\s*[-–—:]?\s*\bSeason\s+\d{1,2}\s+Episode\s+\d{1,3}\b.*$/i, '')
    .replace(/[\s\-–—:]+$/, '')
    .trim()
  return stripped || t
}

function canonicalKey(raw: string): string {
  return seriesTitleOf(raw)
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, ' ')
    .trim()
}

function groupOf(d: UiDownloadItem): DlGroup {
  const s = d.status.toLowerCase()
  if (s.startsWith('fail') || s.startsWith('error')) return 'failed'
  if (s.startsWith('paus')) return 'paused'
  if (s.startsWith('complet') || s.startsWith('done') || d.percent >= 100) return 'finished'
  // Preparing / Waiting / Downloading — all active, all top-level.
  return 'active'
}

function healthRank(d: UiDownloadItem): number {
  return { finished: 3, active: 2, paused: 1, failed: 0 }[groupOf(d)]
}

/** Keep the healthier duplicate; ties go to the episode-tagged entry. */
function healthier(a: UiDownloadItem, b: UiDownloadItem): UiDownloadItem {
  const ra = healthRank(a)
  const rb = healthRank(b)
  if (ra !== rb) return ra > rb ? a : b
  const ea = episodeOf(a) ? 1 : 0
  const eb = episodeOf(b) ? 1 : 0
  if (ea !== eb) return ea > eb ? a : b
  if (a.percent !== b.percent) return a.percent > b.percent ? a : b
  return (a.total ?? 0) >= (b.total ?? 0) ? a : b
}

/**
 * Drop anonymous entries and merge duplicates by canonical
 * title + season + episode (quality/provider differences in the
 * subtitle no longer split one download into two cards). A generic
 * entry and the S01E01 entry of the same series title are the same
 * download (the old isSeries bug created both) and merge, keeping
 * the healthier one with the S01E01 identity. Finished entries never
 * merge with unfinished ones: the unfinished row stays top-level
 * visible and the finished episode stays in its bunch.
 */
export function cleanDownloads(downloads: UiDownloadItem[]): UiDownloadItem[] {
  const seen = new Map<string, UiDownloadItem>()
  for (const d of downloads) {
    const title = (d.title ?? '').trim()
    if (!title || title.toLowerCase() === 'unknown' || title.toLowerCase() === 'download') continue
    const ep = episodeOf(d)
    const finished = groupOf(d) === 'finished'
    const key = `${canonicalKey(title)}|${ep?.season ?? 0}|${ep?.episode ?? 0}|${finished ? 'f' : 'u'}`
    const prev = seen.get(key)
    seen.set(key, prev ? healthier(prev, d) : d)
  }
  // Generic + S01E01 of the same series title = one download.
  const out: UiDownloadItem[] = []
  const byKey = new Map<string, number>()
  for (const d of seen.values()) {
    const ep = episodeOf(d)
    const finished = groupOf(d) === 'finished'
    const base = `${canonicalKey(d.title)}|${finished ? 'f' : 'u'}`
    if (!ep) {
      const idx = byKey.get(`${base}|1|1`)
      if (idx !== undefined) {
        const tagged = out[idx]
        const keep = healthier(tagged, d)
        out[idx] = {
          ...keep,
          title: tagged.title,
          season: 1,
          episode: 1,
          is_series: true,
          cover_url: keep.cover_url ?? tagged.cover_url ?? d.cover_url,
        }
        continue
      }
      byKey.set(`${base}|0|0`, out.length)
      out.push(d)
    } else {
      const genericIdx =
        ep.season === 1 && ep.episode === 1 ? byKey.get(`${base}|0|0`) : undefined
      if (genericIdx !== undefined) {
        const generic = out[genericIdx]
        const keep = healthier(d, generic)
        out[genericIdx] = {
          ...keep,
          title: d.title,
          season: 1,
          episode: 1,
          is_series: true,
          cover_url: keep.cover_url ?? d.cover_url ?? generic.cover_url,
        }
        byKey.set(`${base}|1|1`, genericIdx)
        byKey.delete(`${base}|0|0`)
        continue
      }
      byKey.set(`${base}|${ep.season}|${ep.episode}`, out.length)
      out.push(d)
    }
  }
  return out
}

/** A finished row: a download entry, or an on-device file shown as one. */
interface FinishedRow {
  item: UiDownloadItem
  localPath: string | null
}

function localToItem(f: LocalMediaFile): UiDownloadItem {
  const ep = parseEpisodeTag(f.title)
  const series = ep !== null || /series|anime/i.test(f.category)
  return {
    id: `local:${f.path}`,
    title: cleanTitle(f.title),
    subtitle: '',
    downloaded: f.size_bytes,
    total: f.size_bytes,
    percent: 100,
    bytes_per_second: 0,
    status: 'Completed',
    path: f.path,
    cover_url: null,
    season: ep?.season ?? 0,
    episode: ep?.episode ?? 0,
    is_series: series,
  }
}

/** Series title for a local file: its group folder when the file name
 *  alone carries no show name (e.g. just "S01E01"). */
function localSeriesTitle(f: LocalMediaFile): string {
  const fromTitle = seriesTitleOf(f.title)
  const generic = /^(s\d{1,2}e\d{1,3}|episode\s+\d+|video)$/i.test(fromTitle)
  const group = (f.group ?? '').trim()
  if (generic && group && !/^(series|movies?|anime|downloads?|playora|moviebox)$/i.test(group)) {
    return cleanTitle(group)
  }
  return fromTitle
}

/**
 * On-device files with finished-download duplicates removed (same
 * path, or same cleaned title + episode), and duplicates among
 * themselves collapsed. What remains is truly orphaned files.
 */
function dedupeLocalFiles(
  localFiles: LocalMediaFile[],
  finished: UiDownloadItem[],
): LocalMediaFile[] {
  const finishedPaths = new Set(finished.map((d) => d.path).filter(Boolean))
  const finishedKeys = new Set(
    finished.map((d) => {
      const ep = episodeOf(d)
      return `${canonicalKey(d.title)}|${ep?.season ?? 0}|${ep?.episode ?? 0}`
    }),
  )
  const seen = new Map<string, LocalMediaFile>()
  for (const f of localFiles) {
    if (!f.path || finishedPaths.has(f.path)) continue
    const ep = parseEpisodeTag(f.title)
    const titleKey = `${canonicalKey(localSeriesTitle(f))}|${ep?.season ?? 0}|${ep?.episode ?? 0}`
    // Generic finished entry (no episode tag) also covers its S01E01 file.
    const genericKey = `${canonicalKey(localSeriesTitle(f))}|0|0`
    if (finishedKeys.has(titleKey)) continue
    if (ep?.season === 1 && ep?.episode === 1 && finishedKeys.has(genericKey)) continue
    const prev = seen.get(titleKey)
    if (!prev || f.size_bytes > prev.size_bytes) seen.set(titleKey, f)
  }
  return [...seen.values()]
}

/** Quality part of the subtitle — "1080p · Torrentio / Addons" shows
 *  "1080p"; a real file path in the subtitle is never shown. */
function subtitleQuality(subtitle: string): string | null {
  const first = (subtitle ?? '').split('·')[0]?.trim() ?? ''
  if (!first || first.startsWith('/') || /^[a-z]:\\/i.test(first)) return null
  return first
}

function episodeLabel(season: number, episode: number): string {
  return `S${String(season).padStart(2, '0')}E${String(episode).padStart(2, '0')}`
}

/** Normalised copy for playback: real season/episode even when they
 *  only exist as an SxxExx tag in the title. */
function playableItem(d: UiDownloadItem): UiDownloadItem {
  const ep = episodeOf(d)
  if (!ep) return d
  return { ...d, season: ep.season, episode: ep.episode, is_series: true }
}

export function LibraryScreen({
  tab,
  onTabChange,
  history,
  downloads,
  localFiles,
  onResumeHistory,
  onRemoveHistory,
  onPauseDownload,
  onRetryDownload,
  onDeleteDownload,
  onPlayDownload,
  onDeleteLocalFile,
  requestConfirm,
}: LibraryScreenProps) {
  const [menuFor, setMenuFor] = useState<UiHistoryItem | null>(null)
  const [openBunches, setOpenBunches] = useState<Set<string>>(new Set())
  const pressTimer = useRef<number | null>(null)
  const longPressed = useRef(false)

  const cleaned = useMemo(() => cleanDownloads(downloads), [downloads])
  const groups = useMemo(() => {
    const g: Record<DlGroup, UiDownloadItem[]> = { active: [], paused: [], failed: [], finished: [] }
    for (const d of cleaned) g[groupOf(d)].push(d)
    return g
  }, [cleaned])

  // Finished rows = completed downloads + deduped on-device files.
  const finishedRows = useMemo<FinishedRow[]>(() => {
    const rows: FinishedRow[] = groups.finished.map((item) => ({ item, localPath: null }))
    for (const f of dedupeLocalFiles(localFiles, groups.finished)) {
      const item = localToItem(f)
      if (item.is_series) item.title = `${localSeriesTitle(f)}${item.season > 0 ? ` - ${episodeLabel(item.season, item.episode)}` : ''}`
      rows.push({ item, localPath: f.path })
    }
    return rows
  }, [groups.finished, localFiles])

  // Completed series bunch by canonical series title; movies single.
  const { bunches, finishedMovies } = useMemo(() => {
    const bySeries = new Map<string, { title: string; rows: FinishedRow[] }>()
    const movies: FinishedRow[] = []
    for (const row of finishedRows) {
      if (isSeriesItem(row.item)) {
        const key = canonicalKey(row.item.title)
        const bunch = bySeries.get(key) ?? { title: seriesTitleOf(row.item.title), rows: [] }
        bunch.rows.push(row)
        bySeries.set(key, bunch)
      } else {
        movies.push(row)
      }
    }
    const bunchList = [...bySeries.entries()].map(([key, bunch]) => ({
      key,
      title: bunch.title,
      rows: [...bunch.rows].sort((a, b) => {
        const ea = episodeOf(a.item) ?? { season: 0, episode: 0 }
        const eb = episodeOf(b.item) ?? { season: 0, episode: 0 }
        return ea.season - eb.season || ea.episode - eb.episode
      }),
    }))
    bunchList.sort((a, b) => a.title.localeCompare(b.title))
    movies.sort((a, b) => cleanTitle(a.item.title).localeCompare(cleanTitle(b.item.title)))
    return { bunches: bunchList, finishedMovies: movies }
  }, [finishedRows])

  const finishedRowCount = bunches.length + finishedMovies.length
  const tabs: { id: LibraryTab; label: string; count: number }[] = [
    { id: 'history', label: 'History', count: history.length },
    {
      id: 'downloads',
      label: 'Downloads',
      count:
        groups.active.length + groups.paused.length + groups.failed.length + finishedRowCount,
    },
  ]

  const startPress = (h: UiHistoryItem) => {
    longPressed.current = false
    pressTimer.current = window.setTimeout(() => {
      longPressed.current = true
      setMenuFor(h)
    }, 450)
  }
  const endPress = () => {
    if (pressTimer.current !== null) window.clearTimeout(pressTimer.current)
    pressTimer.current = null
  }

  const confirmDeleteRow = (row: FinishedRow, label: string) =>
    requestConfirm({
      title: 'Delete download?',
      message: `"${label}" and its file will be deleted from this device.`,
      onConfirm: () =>
        row.localPath ? onDeleteLocalFile(row.localPath) : onDeleteDownload(row.item.id),
    })

  /** Top-level card for active / paused / failed — never bunched. */
  const downloadCard = (d: UiDownloadItem) => {
    const group = groupOf(d)
    const ep = episodeOf(d)
    const status = d.status.toLowerCase()
    const activeLabel = status.startsWith('prepar')
      ? 'Preparing…'
      : status.startsWith('wait')
        ? 'Waiting…'
        : `${d.percent.toFixed(0)}%${d.bytes_per_second > 0 ? ` · ${formatSpeed(d.bytes_per_second)}` : ''}`
    return (
      <div key={d.id} className="py-3 flex gap-3 border-b border-white/[0.06]">
        <div className="w-11 aspect-2/3 rounded-xl overflow-hidden shrink-0 border border-white/10">
          <PosterArt title={seriesTitleOf(d.title)} posterUrl={d.cover_url} showOverlayText={false} />
        </div>
        <div className="min-w-0 flex-1 space-y-1.5">
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0">
              <p className="text-sm font-medium text-white truncate">
                {ep ? `${seriesTitleOf(d.title)} · ${episodeLabel(ep.season, ep.episode)}` : cleanTitle(d.title)}
              </p>
              <p className="text-xs text-zinc-400 truncate mt-0.5">
                {group === 'failed'
                  ? plainDownloadReason(d.status)
                  : [
                      subtitleQuality(d.subtitle),
                      d.total ? formatBytes(d.total) : null,
                      group === 'active'
                        ? activeLabel
                        : group === 'paused'
                          ? `Paused · ${d.percent.toFixed(0)}%`
                          : 'Finished',
                    ]
                      .filter(Boolean)
                      .join(' · ')}
              </p>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              {group === 'active' && (
                <button
                  type="button"
                  onClick={() => onPauseDownload(d.id)}
                  aria-label="Pause download"
                  className="w-8 h-8 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-200"
                >
                  <Pause className="w-3.5 h-3.5" />
                </button>
              )}
              {(group === 'paused' || group === 'failed') && (
                <button
                  type="button"
                  onClick={() => onRetryDownload(d.id)}
                  aria-label={group === 'failed' ? 'Retry download' : 'Resume download'}
                  className="h-8 px-3 rounded-full bg-white text-[#07080b] text-xs font-semibold flex items-center gap-1"
                >
                  <RotateCw className="w-3.5 h-3.5" />
                  {group === 'failed' ? 'Retry' : 'Resume'}
                </button>
              )}
              <button
                type="button"
                onClick={() =>
                  requestConfirm({
                    title: 'Delete download?',
                    message: `"${cleanTitle(d.title)}" and its file will be deleted from this device.`,
                    onConfirm: () => onDeleteDownload(d.id),
                  })
                }
                aria-label={`Delete ${cleanTitle(d.title)}`}
                className="w-8 h-8 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-400 hover:text-rose-300"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
          {(group === 'paused' || (group === 'active' && status.startsWith('download'))) && (
            <div className="h-1 rounded-full bg-white/10 overflow-hidden">
              <div
                className="h-full bg-white rounded-full"
                style={{ width: `${Math.min(100, Math.max(2, d.percent))}%` }}
              />
            </div>
          )}
        </div>
      </div>
    )
  }

  const groupSection = (label: string, items: UiDownloadItem[]) =>
    items.length > 0 ? (
      <div className="space-y-2">
        <p className="text-xs uppercase tracking-wider text-zinc-400 px-0.5">{label}</p>
        {items.map(downloadCard)}
      </div>
    ) : null

  /** One completed series bunch; tap expands its episodes. */
  const bunchRow = (bunch: (typeof bunches)[number]) => {
    const open = openBunches.has(bunch.key)
    const cover = bunch.rows.find((r) => r.item.cover_url)?.item.cover_url ?? null
    const totalSize = bunch.rows.reduce(
      (sum, r) => sum + (r.item.total ?? r.item.downloaded ?? 0),
      0,
    )
    const queue = bunch.rows.map((r) => playableItem(r.item))
    return (
      <div key={bunch.key} className="border-b border-white/[0.06]">
        <button
          type="button"
          aria-expanded={open}
          onClick={() =>
            setOpenBunches((prev) => {
              const next = new Set(prev)
              if (next.has(bunch.key)) next.delete(bunch.key)
              else next.add(bunch.key)
              return next
            })
          }
          className="w-full py-3 flex items-center gap-3 text-left active:opacity-80 transition-opacity"
        >
          <div className="w-11 aspect-2/3 rounded-xl overflow-hidden shrink-0 border border-white/10">
            <PosterArt title={bunch.title} posterUrl={cover} showOverlayText={false} />
          </div>
          <div className="min-w-0 flex-1">
            <p className="text-sm font-medium text-white truncate">{bunch.title}</p>
            <p className="text-xs text-zinc-400 truncate mt-0.5">
              {bunch.rows.length} episode{bunch.rows.length === 1 ? '' : 's'}
              {totalSize > 0 ? ` · ${formatBytes(totalSize)}` : ''} · Finished
            </p>
          </div>
          <ChevronDown
            className={`w-4 h-4 text-zinc-400 shrink-0 transition-transform ${open ? 'rotate-180' : ''}`}
          />
        </button>
        {open && (
          <div className="pb-2 pl-14 space-y-0.5">
            {bunch.rows.map((row) => {
              const ep = episodeOf(row.item)
              const label = ep
                ? `${bunch.title} · ${episodeLabel(ep.season, ep.episode)}`
                : cleanTitle(row.item.title)
              return (
                <div
                  key={row.item.id}
                  className="py-2 flex items-center gap-2.5 border-b border-white/[0.04] last:border-b-0"
                >
                  <button
                    type="button"
                    onClick={() => onPlayDownload(playableItem(row.item), queue)}
                    className="flex items-center gap-2.5 min-w-0 flex-1 text-left active:opacity-80"
                    aria-label={`Play ${label}`}
                  >
                    <span className="w-8 h-8 rounded-full bg-white text-[#08090c] flex items-center justify-center shrink-0">
                      <Play className="w-3.5 h-3.5 fill-current ml-0.5" />
                    </span>
                    <span className="min-w-0">
                      <span className="block text-sm font-medium text-white truncate">
                        {ep ? episodeLabel(ep.season, ep.episode) : cleanTitle(row.item.title)}
                      </span>
                      <span className="block text-xs text-zinc-400 truncate">
                        {[
                          subtitleQuality(row.item.subtitle),
                          row.item.total ? formatBytes(row.item.total) : null,
                        ]
                          .filter(Boolean)
                          .join(' · ') || 'Finished'}
                      </span>
                    </span>
                  </button>
                  <button
                    type="button"
                    onClick={() => confirmDeleteRow(row, label)}
                    aria-label={`Delete ${label}`}
                    className="w-8 h-8 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-400 hover:text-rose-300 shrink-0"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              )
            })}
          </div>
        )}
      </div>
    )
  }

  /** Completed movie: single row, tap plays. */
  const finishedMovieRow = (row: FinishedRow) => {
    const d = row.item
    const label = cleanTitle(d.title)
    return (
      <div key={d.id} className="py-3 flex items-center gap-3 border-b border-white/[0.06]">
        <button
          type="button"
          onClick={() => onPlayDownload(playableItem(d), [playableItem(d)])}
          className="flex items-center gap-3 min-w-0 flex-1 text-left active:opacity-80"
          aria-label={`Play ${label}`}
        >
          <div className="w-11 aspect-2/3 rounded-xl overflow-hidden shrink-0 border border-white/10">
            <PosterArt title={label} posterUrl={d.cover_url} showOverlayText={false} />
          </div>
          <div className="min-w-0 flex-1">
            <p className="text-sm font-medium text-white truncate">{label}</p>
            <p className="text-xs text-zinc-400 truncate mt-0.5">
              {[
                subtitleQuality(d.subtitle),
                d.total ? formatBytes(d.total) : null,
                'Finished',
              ]
                .filter(Boolean)
                .join(' · ')}
            </p>
          </div>
          <span className="w-9 h-9 rounded-full bg-white text-[#08090c] flex items-center justify-center shrink-0">
            <Play className="w-3.5 h-3.5 fill-current ml-0.5" />
          </span>
        </button>
        <button
          type="button"
          onClick={() => confirmDeleteRow(row, label)}
          aria-label={`Delete ${label}`}
          className="w-8 h-8 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-400 hover:text-rose-300 shrink-0"
        >
          <Trash2 className="w-3.5 h-3.5" />
        </button>
      </div>
    )
  }

  const downloadsEmpty =
    cleaned.length === 0 && finishedRows.length === 0

  return (
    <div className="px-3.5 pt-[max(1rem,env(safe-area-inset-top))] pb-28 space-y-4 max-w-4xl mx-auto">
      <div className="space-y-3">
        <h1 className="text-lg font-semibold tracking-tight text-white px-0.5">Library</h1>
        <div className="bc-surface p-1 rounded-full grid grid-cols-2 gap-1">
          {tabs.map((t) => {
            const active = t.id === tab
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => onTabChange(t.id)}
                className={`h-9 rounded-full text-xs font-medium transition-colors ${
                  active ? 'bg-white text-[#08090c]' : 'text-zinc-400 hover:text-white'
                }`}
              >
                {t.label}
                {t.count > 0 ? ` · ${t.count}` : ''}
              </button>
            )
          })}
        </div>
      </div>

      {tab === 'history' && (
        <div className="space-y-2">
          {history.length === 0 ? (
            <p className="py-16 text-center text-sm text-zinc-500">No watch history yet.</p>
          ) : (
            <>
              {history.map((h) => (
                <button
                  key={`${h.provider}:${h.subject_id}:${h.season}:${h.episode}`}
                  type="button"
                  onClick={() => {
                    if (longPressed.current) return
                    onResumeHistory(h)
                  }}
                  onPointerDown={() => startPress(h)}
                  onPointerUp={endPress}
                  onPointerCancel={endPress}
                  onPointerLeave={endPress}
                  onContextMenu={(e) => e.preventDefault()}
                  className="w-full py-2.5 flex items-center gap-3 text-left select-none border-b border-white/[0.06] active:opacity-80 transition-opacity"
                >
                  <div className="w-11 aspect-2/3 rounded-xl overflow-hidden shrink-0 border border-white/10">
                    <PosterArt title={cleanTitle(h.title)} posterUrl={h.cover_url} showOverlayText={false} />
                  </div>
                  <div className="min-w-0 flex-1">
                    <p className="text-sm font-medium text-white truncate">{cleanTitle(h.title)}</p>
                    <p className="text-xs text-zinc-400 truncate mt-0.5">
                      {h.season > 0 && h.episode > 0 ? `S${h.season} · E${h.episode} · ` : ''}
                      {h.formatted_progress}
                    </p>
                    <div className="mt-1.5 h-1 rounded-full bg-white/10 overflow-hidden">
                      <div
                        className="h-full bg-white rounded-full"
                        style={{ width: `${Math.min(100, Math.max(4, h.percent))}%` }}
                      />
                    </div>
                  </div>
                  <span className="w-9 h-9 rounded-full bg-white text-[#08090c] flex items-center justify-center shrink-0">
                    <Play className="w-3.5 h-3.5 fill-current ml-0.5" />
                  </span>
                </button>
              ))}
              <p className="text-center text-[11px] text-zinc-600 pt-1">
                Long-press an item to remove it from history.
              </p>
            </>
          )}
        </div>
      )}

      {tab === 'downloads' && (
        <div className="space-y-4">
          {downloadsEmpty ? (
            <p className="py-16 text-center text-sm text-zinc-500">No downloads yet.</p>
          ) : (
            <>
              {groupSection('Downloading', groups.active)}
              {groupSection('Paused', groups.paused)}
              {groupSection('Failed', groups.failed)}
              {finishedRowCount > 0 && (
                <div className="space-y-2">
                  <p className="text-xs uppercase tracking-wider text-zinc-400 px-0.5">Finished</p>
                  {bunches.map(bunchRow)}
                  {finishedMovies.map(finishedMovieRow)}
                </div>
              )}
            </>
          )}
        </div>
      )}

      {menuFor && (
        <div
          className="fixed inset-0 z-[65] bg-black/60 flex items-center justify-center px-4"
          onClick={() => setMenuFor(null)}
        >
          <div className="bc-glass w-full max-w-sm rounded-3xl p-2" onClick={(e) => e.stopPropagation()}>
            <p className="px-3 py-2 text-sm font-medium text-white truncate">{cleanTitle(menuFor.title)}</p>
            <button
              type="button"
              onClick={() => {
                const h = menuFor
                setMenuFor(null)
                requestConfirm({
                  title: 'Remove from history?',
                  message: `"${cleanTitle(h.title)}" and its saved progress will be removed.`,
                  confirmLabel: 'Remove',
                  onConfirm: () => onRemoveHistory(h),
                })
              }}
              className="w-full h-12 px-3 rounded-2xl flex items-center gap-3 text-sm text-rose-300 active:bg-white/[0.06]"
            >
              <Trash2 className="w-4 h-4" /> Remove from history
            </button>
            <button
              type="button"
              onClick={() => setMenuFor(null)}
              className="w-full h-12 px-3 rounded-2xl flex items-center text-sm text-zinc-200 active:bg-white/[0.06]"
            >
              Cancel
            </button>
          </div>
        </div>
      )}
    </div>
  )
}
