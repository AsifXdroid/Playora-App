// HomeScreen — matches the approved Playora minimal-dark mockup:
//   - True OLED #07080B canvas
//   - Full-bleed top hero banner fading seamlessly into black
//   - Floating "Playora" wordmark + compact Search icon (expands only on tap)
//   - Solid white "Play" pill + dark translucent "+ Save" / "✓ Saved" pill
//   - Wide 16:9 "Continue Watching" rail with thin white progress bar
//   - Clean 2:3 "Trending Now" poster rail + discovery grid

import { Check, Play, Plus, Search, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import type { CatalogItem, UiHistoryItem } from '../../api/moviebox'
import { PosterArt } from '../../components/PosterArt'
import { PosterCard, PosterGrid } from '../components/PosterGrid'

interface HomeScreenProps {
  query: string
  onQueryChange: (q: string) => void
  searchResults: CatalogItem[]
  searching: boolean
  searchError: string | null
  history: UiHistoryItem[]
  featured: CatalogItem[]
  featuredLoading: boolean
  isHeroSaved: boolean
  onToggleHeroSave: (item: CatalogItem) => void
  onOpenItem: (item: CatalogItem) => void
  onPrefetchItem: (item: CatalogItem) => void
  onCancelPrefetch: () => void
  onResumeHistory: (h: UiHistoryItem) => void
}

export function HomeScreen({
  query,
  onQueryChange,
  searchResults,
  searching,
  searchError,
  history,
  featured,
  featuredLoading,
  isHeroSaved,
  onToggleHeroSave,
  onOpenItem,
  onPrefetchItem,
  onCancelPrefetch,
  onResumeHistory,
}: HomeScreenProps) {
  const hasQuery = query.trim().length > 0
  const [searchOpen, setSearchOpen] = useState(hasQuery)
  const inputRef = useRef<HTMLInputElement | null>(null)

  useEffect(() => {
    if (searchOpen && !hasQuery) {
      inputRef.current?.focus()
    }
  }, [searchOpen, hasQuery])

  const hero = featured[0] ?? null
  const trending = featured.slice(1, 13)
  const forYou = featured.slice(13, 37)

  if (searchOpen || hasQuery) {
    return (
      <div className="min-h-full bg-[#07080b] px-3.5 pt-[max(1rem,env(safe-area-inset-top))] pb-28 space-y-4 max-w-5xl mx-auto">
        <div className="flex items-center gap-2">
          <div className="relative flex-1">
            <Search className="w-4 h-4 text-zinc-400 absolute left-3.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              ref={inputRef}
              type="search"
              value={query}
              onChange={(e) => onQueryChange(e.target.value)}
              placeholder="Search movies, series, anime…"
              className="w-full h-11 pl-10 pr-9 rounded-full bg-[#14161d] border border-white/12 text-sm text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/25"
            />
            {hasQuery && (
              <button
                type="button"
                onClick={() => onQueryChange('')}
                aria-label="Clear search"
                className="absolute right-2 top-1/2 -translate-y-1/2 w-7 h-7 rounded-full flex items-center justify-center text-zinc-400 hover:text-white"
              >
                <X className="w-4 h-4" />
              </button>
            )}
          </div>
          <button
            type="button"
            onClick={() => {
              onQueryChange('')
              setSearchOpen(false)
            }}
            className="h-11 px-3 text-xs font-medium text-zinc-300 hover:text-white shrink-0"
          >
            Cancel
          </button>
        </div>

        {searchError && (
          <p className="text-xs text-rose-300 px-1">{searchError}</p>
        )}

        {hasQuery ? (
          <div className="space-y-2.5">
            <div className="flex items-center justify-between px-0.5">
              <h2 className="text-xs font-medium uppercase tracking-wider text-zinc-400">
                {searching ? 'Searching…' : 'Results'}
              </h2>
              {!searching && (
                <span className="text-xs text-zinc-500">{searchResults.length}</span>
              )}
            </div>
            <PosterGrid
              items={searchResults}
              onOpen={onOpenItem}
              onPrefetch={onPrefetchItem}
              onCancelPrefetch={onCancelPrefetch}
              loading={searching}
              emptyText={searching ? 'Searching providers…' : 'No matches found.'}
            />
          </div>
        ) : (
          <p className="py-16 text-center text-xs text-zinc-500">
            Search across MovieBox, 4KHDHub, Dramachi & Torrentio
          </p>
        )}
      </div>
    )
  }

  return (
    <div className="min-h-full bg-[#07080b] pb-28">
      {/* Full-bleed Cinematic Hero Banner */}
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
        {/* Seamless dark fade top & bottom into pure OLED black */}
        <div className="absolute inset-0 bg-gradient-to-b from-black/55 via-transparent to-[#07080b]" />
        <div className="absolute inset-0 bg-gradient-to-t from-[#07080b] via-[#07080b]/45 to-transparent" />

        {/* Floating top wordmark + quiet search icon */}
        <div className="absolute top-[max(0.9rem,env(safe-area-inset-top))] inset-x-4 flex items-center justify-between z-10">
          <span className="text-[19px] font-bold tracking-tight text-white drop-shadow">
            Playora
          </span>
          <button
            type="button"
            onClick={() => setSearchOpen(true)}
            aria-label="Search"
            className="w-9 h-9 rounded-full bg-black/45 border border-white/15 flex items-center justify-center text-white active:scale-95 transition-transform"
          >
            <Search className="w-4 h-4" />
          </button>
        </div>

        {/* Hero title, metadata line & actions */}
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
                      <Check className="w-4 h-4 text-emerald-400" />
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
              <p className="text-xs text-zinc-400">Open Search or Browse to start watching.</p>
            </div>
          )}
        </div>
      </section>

      <div className="space-y-6 px-4 pt-2 max-w-5xl mx-auto">
        {/* Continue Watching — Wide 16:9 rail with thin white progress bar */}
        {history.length > 0 && (
          <section className="space-y-2.5">
            <h2 className="text-[16px] font-semibold text-white tracking-tight">
              Continue Watching
            </h2>
            <div className="flex gap-3 overflow-x-auto no-scrollbar -mx-4 px-4 pb-1 snap-x">
              {history.slice(0, 8).map((h) => (
                <button
                  key={`${h.provider}:${h.subject_id}:${h.season}:${h.episode}`}
                  type="button"
                  onClick={() => onResumeHistory(h)}
                  className="cv-card relative w-[248px] aspect-video rounded-2xl overflow-hidden bg-[#12141b] border border-white/[0.08] shrink-0 snap-start text-left active:scale-[0.98] transition-transform"
                >
                  <PosterArt
                    title={h.title}
                    posterUrl={h.cover_url}
                    showOverlayText={false}
                  />
                  <div className="absolute inset-0 bg-gradient-to-t from-black/90 via-black/25 to-transparent" />
                  <div className="absolute inset-x-3 bottom-3.5">
                    <p className="text-[13px] font-medium text-white truncate">
                      {h.title}
                      {h.season > 0 && h.episode > 0 ? ` · Ep. ${h.episode}` : ''}
                    </p>
                  </div>
                  {/* Thin crisp white progress track */}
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

        {/* Trending Now — Clean 2:3 poster rail */}
        {trending.length > 0 && (
          <section className="space-y-2.5">
            <h2 className="text-[16px] font-semibold text-white tracking-tight">
              Trending Now
            </h2>
            <div className="flex gap-3 overflow-x-auto no-scrollbar -mx-4 px-4 pb-1 snap-x">
              {trending.map((item) => (
                <button
                  key={`${item.id.provider}:${item.id.value}`}
                  type="button"
                  onClick={() => onOpenItem(item)}
                  onPointerDown={() => onPrefetchItem(item)}
                  onPointerCancel={() => onCancelPrefetch()}
                  onPointerLeave={() => onCancelPrefetch()}
                  className="cv-card relative w-[128px] aspect-2/3 rounded-2xl overflow-hidden bg-[#12141b] border border-white/[0.08] shrink-0 snap-start active:scale-[0.97] transition-transform"
                >
                  <PosterArt
                    title={item.title}
                    posterUrl={item.poster_url}
                    showOverlayText={false}
                  />
                  <div className="pointer-events-none absolute inset-x-0 bottom-0 h-20 bg-gradient-to-t from-black/95 via-black/40 to-transparent" />
                  <p className="pointer-events-none absolute inset-x-2 bottom-2.5 text-center text-[11px] font-semibold uppercase tracking-[0.12em] text-white/95 line-clamp-1">
                    {item.title}
                  </p>
                </button>
              ))}
            </div>
          </section>
        )}

        {/* More to watch */}
        {forYou.length > 0 && (
          <section className="space-y-2.5">
            <h2 className="text-[16px] font-semibold text-white tracking-tight">
              More to Watch
            </h2>
            <PosterGrid
              items={forYou}
              onOpen={onOpenItem}
              onPrefetch={onPrefetchItem}
              onCancelPrefetch={onCancelPrefetch}
              loading={featuredLoading}
            />
          </section>
        )}
      </div>
    </div>
  )
}
