// SavedScreen — favourites behind the heart on Home (locked layout).
// Poster grid; long-press a poster → delete option → confirmation popup.

import { ArrowLeft, Heart, Trash2 } from 'lucide-react'
import { useRef, useState } from 'react'
import type { CatalogItem, FavoriteItem, ProviderKind } from '../../api/moviebox'
import { PosterArt } from '../../components/PosterArt'
import type { ConfirmDeleteRequest } from '../components/ConfirmDelete'
import { cleanTitle } from './LibraryScreen'

interface SavedScreenProps {
  favorites: FavoriteItem[]
  onBack: () => void
  onOpenItem: (item: CatalogItem) => void
  onRemoveSaved: (fav: FavoriteItem) => void
  requestConfirm: (req: ConfirmDeleteRequest) => void
}

export function favToCatalog(f: FavoriteItem): CatalogItem {
  return {
    id: { provider: f.provider as ProviderKind, value: f.subject_id },
    title: f.title,
    media_type: f.stype === 2 ? 'series' : 'movie',
    year: f.release_year || null,
    poster_url: f.cover_url,
    season_count: null,
  }
}

export function SavedScreen({
  favorites,
  onBack,
  onOpenItem,
  onRemoveSaved,
  requestConfirm,
}: SavedScreenProps) {
  const [menuFor, setMenuFor] = useState<FavoriteItem | null>(null)
  const pressTimer = useRef<number | null>(null)
  const longPressed = useRef(false)

  const startPress = (fav: FavoriteItem) => {
    longPressed.current = false
    pressTimer.current = window.setTimeout(() => {
      longPressed.current = true
      setMenuFor(fav)
    }, 450)
  }
  const endPress = () => {
    if (pressTimer.current !== null) window.clearTimeout(pressTimer.current)
    pressTimer.current = null
  }

  return (
    <div className="min-h-full bg-[#07080b] px-4 pt-[max(1rem,env(safe-area-inset-top))] pb-28 max-w-5xl mx-auto space-y-4">
      <div className="flex items-center gap-3">
        <button
          type="button"
          onClick={onBack}
          aria-label="Back"
          className="w-9 h-9 flex items-center justify-center text-white shrink-0 active:scale-95 transition-transform"
        >
          <ArrowLeft className="w-5 h-5" />
        </button>
        <h1 className="text-lg font-semibold tracking-tight text-white flex items-center gap-2">
          <Heart className="w-4.5 h-4.5" /> Saved
        </h1>
        {favorites.length > 0 && <span className="text-xs text-zinc-500">{favorites.length}</span>}
      </div>

      {favorites.length === 0 ? (
        <p className="py-16 text-center text-sm text-zinc-500">
          Nothing saved yet. Tap the heart on any title to keep it here.
        </p>
      ) : (
        <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 gap-2.5">
          {favorites.map((fav) => (
            <button
              key={`${fav.provider}:${fav.subject_id}`}
              type="button"
              onClick={() => {
                if (longPressed.current) return
                onOpenItem(favToCatalog(fav))
              }}
              onPointerDown={() => startPress(fav)}
              onPointerUp={endPress}
              onPointerCancel={endPress}
              onPointerLeave={endPress}
              onContextMenu={(e) => e.preventDefault()}
              className="cv-card relative aspect-2/3 w-full rounded-2xl overflow-hidden text-left border border-white/[0.08] bg-[#101218] active:scale-[0.97] transition-transform select-none"
            >
              <PosterArt title={cleanTitle(fav.title)} posterUrl={fav.cover_url} showOverlayText={false} />
              <div className="pointer-events-none absolute inset-x-0 bottom-0 h-24 bg-gradient-to-t from-[#08090c] via-[#08090c]/55 to-transparent" />
              <div className="pointer-events-none absolute inset-x-0 bottom-0 p-2.5">
                <p className="text-[13px] font-medium text-white leading-tight line-clamp-2">{cleanTitle(fav.title)}</p>
                <p className="text-[11px] text-zinc-400 mt-0.5">
                  {fav.stype === 2 ? 'Series' : 'Movie'}
                  {fav.release_year ? ` · ${fav.release_year}` : ''}
                </p>
              </div>
            </button>
          ))}
        </div>
      )}
      <p className="text-center text-[11px] text-zinc-600">Long-press a poster to remove it.</p>

      {menuFor && (
        <div className="fixed inset-0 z-[65] bg-black/60 flex items-end justify-center px-4 pb-[max(1rem,env(safe-area-inset-bottom))]" onClick={() => setMenuFor(null)}>
          <div
            className="bc-glass w-full max-w-sm rounded-3xl p-2"
            onClick={(e) => e.stopPropagation()}
          >
            <p className="px-3 py-2 text-sm font-medium text-white truncate">{menuFor.title}</p>
            <button
              type="button"
              onClick={() => {
                const fav = menuFor
                setMenuFor(null)
                requestConfirm({
                  title: 'Remove from Saved?',
                  message: `"${cleanTitle(fav.title)}" will be removed from your saved list.`,
                  confirmLabel: 'Remove',
                  onConfirm: () => onRemoveSaved(fav),
                })
              }}
              className="w-full h-12 px-3 rounded-2xl flex items-center gap-3 text-sm text-rose-300 active:bg-white/[0.06]"
            >
              <Trash2 className="w-4 h-4" /> Remove from Saved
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
