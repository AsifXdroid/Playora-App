// LibraryScreen — History + Downloads only (Saved lives behind the
// heart on Home). History delete = long-press → delete option →
// confirmation popup; no slide-to-delete, no Clear all. Downloads:
// no anonymous entries, duplicates merged, active / paused / failed /
// finished in separate groups, failed cards with a plain reason and
// Retry + Delete. One action at a time on active downloads, no Cancel.

import { Pause, Play, RotateCw, Trash2 } from 'lucide-react'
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
  onPlayLocalFile: (file: LocalMediaFile) => void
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

function groupOf(d: UiDownloadItem): DlGroup {
  const s = d.status.toLowerCase()
  if (s.startsWith('fail') || s.startsWith('error')) return 'failed'
  if (s.startsWith('paus')) return 'paused'
  if (s.startsWith('complet') || s.startsWith('done') || d.percent >= 100) return 'finished'
  return 'active'
}

/** Drop anonymous entries and merge duplicates (same title + quality). */
export function cleanDownloads(downloads: UiDownloadItem[]): UiDownloadItem[] {
  const seen = new Map<string, UiDownloadItem>()
  for (const d of downloads) {
    const title = (d.title ?? '').trim()
    if (!title || title.toLowerCase() === 'unknown' || title.toLowerCase() === 'download') continue
    const key = `${title.toLowerCase()}|${(d.subtitle ?? '').toLowerCase()}`
    const prev = seen.get(key)
    if (!prev) {
      seen.set(key, d)
    } else {
      // Keep the healthier entry: finished > active > paused > failed.
      const rank = (x: UiDownloadItem) =>
        ({ finished: 3, active: 2, paused: 1, failed: 0 })[groupOf(x)]
      if (rank(d) > rank(prev)) seen.set(key, d)
    }
  }
  return [...seen.values()]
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
  onPlayLocalFile,
  onDeleteLocalFile,
  requestConfirm,
}: LibraryScreenProps) {
  const [menuFor, setMenuFor] = useState<UiHistoryItem | null>(null)
  const pressTimer = useRef<number | null>(null)
  const longPressed = useRef(false)

  const cleaned = useMemo(() => cleanDownloads(downloads), [downloads])
  const groups = useMemo(() => {
    const g: Record<DlGroup, UiDownloadItem[]> = { active: [], paused: [], failed: [], finished: [] }
    for (const d of cleaned) g[groupOf(d)].push(d)
    return g
  }, [cleaned])

  const tabs: { id: LibraryTab; label: string; count: number }[] = [
    { id: 'history', label: 'History', count: history.length },
    {
      id: 'downloads',
      label: 'Downloads',
      count: groups.active.length + groups.paused.length + groups.failed.length + groups.finished.length + localFiles.length,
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

  const downloadCard = (d: UiDownloadItem) => {
    const group = groupOf(d)
    return (
      <div key={d.id} className="py-3 flex gap-3 border-b border-white/[0.06]">
        <div className="w-11 aspect-2/3 rounded-xl overflow-hidden shrink-0 border border-white/10">
          <PosterArt title={cleanTitle(d.title)} posterUrl={d.cover_url} showOverlayText={false} />
        </div>
        <div className="min-w-0 flex-1 space-y-1.5">
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0">
              <p className="text-sm font-medium text-white truncate">{cleanTitle(d.title)}</p>
              <p className="text-xs text-zinc-400 truncate mt-0.5">
                {group === 'failed'
                  ? plainDownloadReason(d.status)
                  : [
                      d.subtitle && !d.subtitle.includes('/') ? d.subtitle : null,
                      d.total ? formatBytes(d.total) : null,
                      group === 'active'
                        ? `${d.percent.toFixed(0)}%${d.bytes_per_second > 0 ? ` · ${formatSpeed(d.bytes_per_second)}` : ''}`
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
          {(group === 'active' || group === 'paused') && (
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
          {cleaned.length === 0 && localFiles.length === 0 ? (
            <p className="py-16 text-center text-sm text-zinc-500">No downloads yet.</p>
          ) : (
            <>
              {groupSection('Downloading', groups.active)}
              {groupSection('Paused', groups.paused)}
              {groupSection('Failed', groups.failed)}
              {groupSection('Finished', groups.finished)}
              {localFiles.length > 0 && (
                <div className="space-y-2">
                  <p className="text-xs uppercase tracking-wider text-zinc-400 px-0.5">On device</p>
                  {localFiles.map((f) => (
                    <div
                      key={f.path}
                      className="py-3 flex items-center justify-between gap-2.5 border-b border-white/[0.06]"
                    >
                      <button
                        type="button"
                        onClick={() => onPlayLocalFile(f)}
                        className="flex items-center gap-3 min-w-0 flex-1 text-left"
                      >
                        <span className="w-9 h-9 rounded-full bg-white text-[#08090c] flex items-center justify-center shrink-0">
                          <Play className="w-3.5 h-3.5 fill-current ml-0.5" />
                        </span>
                        <div className="min-w-0">
                          <p className="text-sm font-medium text-white truncate">{cleanTitle(f.title)}</p>
                          <p className="text-xs text-zinc-400 truncate">
                            {formatBytes(f.size_bytes)} · {f.category}
                          </p>
                        </div>
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          requestConfirm({
                            title: 'Delete file?',
                            message: `"${cleanTitle(f.title)}" will be deleted from this device.`,
                            onConfirm: () => onDeleteLocalFile(f.path),
                          })
                        }
                        aria-label={`Delete ${cleanTitle(f.title)}`}
                        className="w-8 h-8 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-400 hover:text-rose-300 shrink-0"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  ))}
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
