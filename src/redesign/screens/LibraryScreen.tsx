import { Pause, Play, RotateCw, Trash2 } from 'lucide-react'
import {
  formatBytes,
  type CatalogItem,
  type FavoriteItem,
  type LocalMediaFile,
  type ProviderKind,
  type UiDownloadItem,
  type UiHistoryItem,
} from '../../api/moviebox'
import { PosterArt } from '../../components/PosterArt'
import { PosterGrid } from '../components/PosterGrid'
import { formatSpeed, type LibraryTab } from '../types'

interface LibraryScreenProps {
  tab: LibraryTab
  onTabChange: (tab: LibraryTab) => void
  favorites: FavoriteItem[]
  history: UiHistoryItem[]
  downloads: UiDownloadItem[]
  localFiles: LocalMediaFile[]
  onOpenItem: (item: CatalogItem) => void
  onResumeHistory: (h: UiHistoryItem) => void
  onRemoveHistory: (h: UiHistoryItem) => void
  onPauseDownload: (id: string) => void
  onRetryDownload: (id: string) => void
  onDeleteDownload: (id: string) => void
  onPlayLocalFile: (file: LocalMediaFile) => void
  onDeleteLocalFile: (path: string) => void
}

function favToCatalog(f: FavoriteItem): CatalogItem {
  return {
    id: { provider: f.provider as ProviderKind, value: f.subject_id },
    title: f.title,
    media_type: f.stype === 2 ? 'series' : 'movie',
    year: f.release_year || null,
    poster_url: f.cover_url,
    season_count: null,
  }
}

export function LibraryScreen({
  tab,
  onTabChange,
  favorites,
  history,
  downloads,
  localFiles,
  onOpenItem,
  onResumeHistory,
  onRemoveHistory,
  onPauseDownload,
  onRetryDownload,
  onDeleteDownload,
  onPlayLocalFile,
  onDeleteLocalFile,
}: LibraryScreenProps) {
  const tabs: { id: LibraryTab; label: string; count: number }[] = [
    { id: 'favorites', label: 'Saved', count: favorites.length },
    { id: 'history', label: 'History', count: history.length },
    { id: 'downloads', label: 'Downloads', count: downloads.length + localFiles.length },
  ]

  return (
    <div className="px-3.5 pt-[max(1rem,env(safe-area-inset-top))] pb-28 space-y-4 max-w-4xl mx-auto">
      <div className="space-y-3">
        <h1 className="text-lg font-semibold tracking-tight text-white px-0.5">Library</h1>
        <div className="bc-surface p-1 rounded-full grid grid-cols-3 gap-1">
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

      {tab === 'favorites' && (
        <PosterGrid
          items={favorites.map(favToCatalog)}
          onOpen={onOpenItem}
          emptyText="Nothing saved yet. Tap + on any title to keep it here."
        />
      )}

      {tab === 'history' && (
        <div className="space-y-2">
          {history.length === 0 ? (
            <p className="py-16 text-center text-sm text-zinc-500">No watch history yet.</p>
          ) : (
            history.map((h) => (
              <div
                key={`${h.provider}:${h.subject_id}:${h.season}:${h.episode}`}
                className="bc-surface rounded-2xl p-2.5 flex items-center gap-3"
              >
                <button
                  type="button"
                  onClick={() => onResumeHistory(h)}
                  className="flex items-center gap-3 min-w-0 flex-1 text-left"
                >
                  <div className="w-11 aspect-2/3 rounded-xl overflow-hidden shrink-0 border border-white/10">
                    <PosterArt title={h.title} posterUrl={h.cover_url} showOverlayText={false} />
                  </div>
                  <div className="min-w-0 flex-1">
                    <p className="text-sm font-medium text-white truncate">{h.title}</p>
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
                </button>
                <button
                  type="button"
                  onClick={() => onRemoveHistory(h)}
                  aria-label={`Remove ${h.title}`}
                  className="w-9 h-9 rounded-full bg-white/[0.06] flex items-center justify-center text-zinc-400 hover:text-rose-300 shrink-0"
                >
                  <Trash2 className="w-4 h-4" />
                </button>
              </div>
            ))
          )}
        </div>
      )}

      {tab === 'downloads' && (
        <div className="space-y-4">
          {downloads.length === 0 && localFiles.length === 0 ? (
            <p className="py-16 text-center text-sm text-zinc-500">No downloads yet.</p>
          ) : (
            <>
              {downloads.length > 0 && (
                <div className="space-y-2">
                  <p className="text-xs uppercase tracking-wider text-zinc-400 px-0.5">Queue</p>
                  {downloads.map((d) => {
                    const isActive = d.status === 'downloading' || d.status === 'queued'
                    return (
                      <div key={d.id} className="bc-surface rounded-2xl p-3 space-y-2">
                        <div className="flex items-start justify-between gap-2">
                          <div className="min-w-0">
                            <p className="text-sm font-medium text-white truncate">{d.title}</p>
                            <p className="text-xs text-zinc-400 truncate mt-0.5">
                              {d.status} · {d.percent.toFixed(0)}%
                              {isActive && d.bytes_per_second > 0
                                ? ` · ${formatSpeed(d.bytes_per_second)}`
                                : ''}
                            </p>
                          </div>
                          <div className="flex items-center gap-1.5 shrink-0">
                            {isActive ? (
                              <button
                                type="button"
                                onClick={() => onPauseDownload(d.id)}
                                aria-label="Pause"
                                className="w-8 h-8 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-200"
                              >
                                <Pause className="w-3.5 h-3.5" />
                              </button>
                            ) : (
                              <button
                                type="button"
                                onClick={() => onRetryDownload(d.id)}
                                aria-label="Retry"
                                className="w-8 h-8 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-200"
                              >
                                <RotateCw className="w-3.5 h-3.5" />
                              </button>
                            )}
                            <button
                              type="button"
                              onClick={() => onDeleteDownload(d.id)}
                              aria-label="Delete"
                              className="w-8 h-8 rounded-full bg-white/[0.08] flex items-center justify-center text-zinc-400 hover:text-rose-300"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          </div>
                        </div>
                        <div className="h-1 rounded-full bg-white/10 overflow-hidden">
                          <div
                            className="h-full bg-white rounded-full"
                            style={{ width: `${Math.min(100, Math.max(2, d.percent))}%` }}
                          />
                        </div>
                      </div>
                    )
                  })}
                </div>
              )}

              {localFiles.length > 0 && (
                <div className="space-y-2">
                  <p className="text-xs uppercase tracking-wider text-zinc-400 px-0.5">
                    On device
                  </p>
                  {localFiles.map((f) => (
                    <div
                      key={f.path}
                      className="bc-surface rounded-2xl p-3 flex items-center justify-between gap-2.5"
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
                          <p className="text-sm font-medium text-white truncate">{f.title}</p>
                          <p className="text-xs text-zinc-400 truncate">
                            {formatBytes(f.size_bytes)} · {f.category}
                          </p>
                        </div>
                      </button>
                      <button
                        type="button"
                        onClick={() => onDeleteLocalFile(f.path)}
                        aria-label={`Delete ${f.title}`}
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
    </div>
  )
}
