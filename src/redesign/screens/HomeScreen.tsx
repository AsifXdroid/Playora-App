// HomeScreen — Home absorbs Browse (locked 2026-12-27): hero + rows
// (Continue Watching, Trending, Movies, Series, Anime) + Explore grid
// with filter. No Browse tab, no Movies/Series/Anime swipe — horizontal
// rows scroll freely. Heart top-right opens Saved. Search lives in the
// bottom-right circle (App-level overlay).

import { Check, Heart, Play, Plus, RotateCw } from 'lucide-react'
import type { CatalogItem, UiHistoryItem } from '../../api/moviebox'
import { PosterArt } from '../../components/PosterArt'
import { FilterPill } from '../components/FilterPill'
import { PosterGrid } from '../components/PosterGrid'
import type { BrowseFilter } from '../types'

interface HomeScreenProps {
  history: UiHistoryItem[]
  featured: CatalogItem[]
  anime: CatalogItem[]
  exploreItems: CatalogItem[]
  filter: BrowseFilter
  onFilterChange: (next: BrowseFilter) => void
  featuredLoading: boolean
  loadingMore: boolean
  hasMore: boolean
  notice: string | null
  onRefresh: () => void
  onLoadMore: () => void
  isHeroSaved: boolean
  onToggleHeroSave: (item: CatalogItem) => void
  onOpenSaved: () => void
  savedCount: number
  onOpenItem: (item: CatalogItem) => void
  onPrefetchItem: (item: CatalogItem) => void
  onCancelPrefetch: () => void
  onResumeHistory: (h: UiHistoryItem) => void
}

function PosterRow({
  title,
  items,
  onOpenItem,
  onPrefetchItem,
  onCancelPrefetch,
}: {
  title: string
  items: CatalogItem[]
  onOpenItem: (item: CatalogItem) => void
  onPrefetchItem: (item: CatalogItem) => void
  onCancelPrefetch: () => void
}) {
  if (items.length === 0) return null
  return (
    <section className="space-y-2.5">
      <h2 className="text-[16px] font-semibold text-white tracking-tight">{title}</h2>
      <div className="flex gap-3 overflow-x-auto no-scrollbar -mx-4 px-4 pb-1 snap-x">
        {items.map((item) => (
          <button
            key={`${item.id.provider}:${item.id.value}`}
            type="button"
            onClick={() => onOpenItem(item)}
            onPointerDown={() => onPrefetchItem(item)}
            onPointerCancel={() => onCancelPrefetch()}
            onPointerLeave={() => onCancelPrefetch()}
            className="cv-card relative w-[128px] aspect-2/3 rounded-2xl overflow-hidden bg-[#12141b] border border-white/[0.08] shrink-0 snap-start active:scale-[0.97] transition-transform"
          >
            <PosterArt title={item.title} posterUrl={item.poster_url} showOverlayText={false} />
            <div className="pointer-events-none absolute inset-x-0 bottom-0 h-20 bg-gradient-to-t from-black/95 via-black/40 to-transparent" />
            <p className="pointer-events-none absolute inset-x-2 bottom-2.5 text-center text-[11px] font-semibold uppercase tracking-[0.12em] text-white/95 line-clamp-1">
              {item.title}
            </p>
          </button>
        ))}
      </div>
    </section>
  )
}

export function HomeScreen({
  history,
  featured,
  anime,
  exploreItems,
  filter,
  onFilterChange,
  featuredLoading,
  loadingMore,
  hasMore,
  notice,
  onRefresh,
  onLoadMore,
  isHeroSaved,
  onToggleHeroSave,
  onOpenSaved,
  savedCount,
  onOpenItem,
  onPrefetchItem,
  onCancelPrefetch,
  onResumeHistory,
}: HomeScreenProps) {
  const hero = featured[0] ?? null
  const trending = featured.slice(1, 13)
  const movies = featured.filter((i) => i.media_type === 'movie').slice(0, 14)
  const series = featured.filter((i) => i.media_type === 'series').slice(0, 14)

  return (
    <div className="min-h-full bg-[#07080b] pb-28">
      <section className="relative w-full h-[54vh] min-h-[360px] max-h-[500px] overflow-hidden bg-[#0c0e14]">
        {hero?.poster_url && (
          <img
            src={hero.poster_url}
            alt={hero.title}
            decoding="async"
            referrerPolicy="no-referrer"
            className="w-full h-full object-cover object-top"
          />
        )}
        <div className="absolute inset-0 bg-gradient-to-b from-black/55 via-transparent to-[#07080b]" />
        <div className="absolute inset-0 bg-gradient-to-t from-[#07080b] via-[#07080b]/45 to-transparent" />

        {/* Wordmark left, heart (Saved) top-right — no Settings icon on top */}
        <div className="absolute top-[max(0.9rem,env(safe-area-inset-top))] inset-x-4 flex items-center justify-between z-10">
          <span className="text-[19px] font-bold tracking-tight text-white drop-shadow">Playora</span>
          <button
            type="button"
            onClick={onOpenSaved}
            aria-label="Saved favourites"
            className="relative w-10 h-10 rounded-full bg-black/45 border border-white/15 flex items-center justify-center text-white active:scale-95 transition-transform"
          >
            <Heart className="w-[18px] h-[18px]" />
            {savedCount > 0 && (
              <span className="absolute -top-1 -right-1 min-w-4 h-4 px-1 rounded-full bg-white text-[#07080b] text-[10px] font-bold flex items-center justify-center">
                {savedCount > 9 ? '9+' : savedCount}
              </span>
            )}
          </button>
        </div>

        <div className="absolute inset-x-4 bottom-5 z-10 max-w-xl">
          {hero ? (
            <>
              <h1 className="text-3xl sm:text-4xl font-bold tracking-tight text-white uppercase leading-[1.04] line-clamp-2 drop-shadow">
                {hero.title}
              </h1>
              <p className="text-[13px] text-zinc-300/90 mt-1.5 capitalize">
                {[hero.year, hero.media_type, hero.season_count ? `${hero.season_count} seasons` : null]
                  .filter(Boolean)
                  .join(' · ')}
              </p>
              <div className="flex items-center gap-2.5 mt-4">
                <button
                  type="button"
                  onClick={() => onOpenItem(hero)}
                  className="h-10 px-6 rounded-full bg-white text-[#07080b] text-sm font-semibold flex items-center gap-2 active:scale-95 transition-transform shadow-lg"
                >
                  <Play className="w-4 h-4 fill-current" />
                  Play
                </button>
                <button
                  type="button"
                  onClick={() => onToggleHeroSave(hero)}
                  className="h-10 px-5 rounded-full bg-white/12 border border-white/20 text-white text-sm font-medium flex items-center gap-1.5 active:scale-95 transition-transform"
                >
                  {isHeroSaved ? (
                    <>
                      <Check className="w-4 h-4 text-white" />
                      Saved
                    </>
                  ) : (
                    <>
                      <Plus className="w-4 h-4" />
                      Save
                    </>
                  )}
                </button>
              </div>
            </>
          ) : featuredLoading ? (
            <div className="space-y-2.5">
              <div className="h-8 w-52 rounded-lg bg-white/10" />
              <div className="h-4 w-36 rounded bg-white/10" />
              <div className="h-10 w-28 rounded-full bg-white/10 mt-3" />
            </div>
          ) : (
            <div className="space-y-1">
              <h1 className="text-2xl font-bold text-white">Playora</h1>
              <p className="text-xs text-zinc-400">Tap the search circle below to start watching.</p>
            </div>
          )}
        </div>
      </section>

      <div className="space-y-6 px-4 pt-2 max-w-5xl mx-auto">
        {history.length > 0 && (
          <section className="space-y-2.5">
            <h2 className="text-[16px] font-semibold text-white tracking-tight">Continue Watching</h2>
            <div className="flex gap-3 overflow-x-auto no-scrollbar -mx-4 px-4 pb-1 snap-x">
              {history.slice(0, 8).map((h) => (
                <button
                  key={`${h.provider}:${h.subject_id}:${h.season}:${h.episode}`}
                  type="button"
                  onClick={() => onResumeHistory(h)}
                  className="cv-card relative w-[248px] aspect-video rounded-2xl overflow-hidden bg-[#12141b] border border-white/[0.08] shrink-0 snap-start text-left active:scale-[0.98] transition-transform"
                >
                  <PosterArt title={h.title} posterUrl={h.cover_url} showOverlayText={false} />
                  <div className="absolute inset-0 bg-gradient-to-t from-black/90 via-black/25 to-transparent" />
                  <div className="absolute inset-x-3 bottom-3.5">
                    <p className="text-[13px] font-medium text-white truncate">
                      {h.title}
                      {h.season > 0 && h.episode > 0 ? ` · Ep. ${h.episode}` : ''}
                    </p>
                  </div>
                  <div className="absolute inset-x-3 bottom-1.5 h-[3px] rounded-full bg-white/25 overflow-hidden">
                    <div
                      className="h-full bg-white rounded-full"
                      style={{ width: `${Math.min(100, Math.max(5, h.percent))}%` }}
                    />
                  </div>
                </button>
              ))}
            </div>
          </section>
        )}

        <PosterRow
          title="Trending Now"
          items={trending}
          onOpenItem={onOpenItem}
          onPrefetchItem={onPrefetchItem}
          onCancelPrefetch={onCancelPrefetch}
        />
        <PosterRow
          title="Movies"
          items={movies}
          onOpenItem={onOpenItem}
          onPrefetchItem={onPrefetchItem}
          onCancelPrefetch={onCancelPrefetch}
        />
        <PosterRow
          title="Series"
          items={series}
          onOpenItem={onOpenItem}
          onPrefetchItem={onPrefetchItem}
          onCancelPrefetch={onCancelPrefetch}
        />
        <PosterRow
          title="Anime"
          items={anime.slice(0, 14)}
          onOpenItem={onOpenItem}
          onPrefetchItem={onPrefetchItem}
          onCancelPrefetch={onCancelPrefetch}
        />

        {/* Explore — the old Browse wall, now part of Home */}
        <section className="space-y-3">
          <div className="flex items-center justify-between gap-2">
            <h2 className="text-[16px] font-semibold text-white tracking-tight">Explore</h2>
            <div className="flex items-center gap-1.5">
              <FilterPill value={filter} onChange={onFilterChange} />
              <button
                type="button"
                onClick={onRefresh}
                disabled={featuredLoading}
                aria-label="Refresh explore"
                className="bc-dock-pill w-9 h-9 rounded-full flex items-center justify-center text-zinc-300 hover:text-white active:scale-95 transition-transform disabled:opacity-40"
              >
                <RotateCw className={`w-4 h-4 ${featuredLoading ? 'animate-spin' : ''}`} />
              </button>
            </div>
          </div>
          {notice && exploreItems.length === 0 && (
            <div className="bc-surface rounded-2xl p-3 text-xs text-zinc-400">{notice}</div>
          )}
          <PosterGrid
            variant="brick"
            items={exploreItems}
            onOpen={onOpenItem}
            onPrefetch={onPrefetchItem}
            onCancelPrefetch={onCancelPrefetch}
            loading={featuredLoading && exploreItems.length === 0}
            emptyText="No titles match this filter yet."
          />
          {hasMore && exploreItems.length > 0 && (
            <div className="flex justify-center pt-1">
              <button
                type="button"
                onClick={onLoadMore}
                disabled={loadingMore}
                className="h-10 px-6 rounded-full bc-surface text-xs font-medium text-zinc-200 hover:text-white active:scale-95 transition-transform disabled:opacity-50"
              >
                {loadingMore ? 'Loading…' : 'Load more'}
              </button>
            </div>
          )}
        </section>
      </div>
    </div>
  )
}
