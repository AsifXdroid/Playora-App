// BrowseScreen — clean full-screen poster wall matching previous app's ergonomics:
//   - Minimized search icon by default (no bulky permanent bar!)
//   - Slide down from the top (dy > 55 at scrollTop <= 0) OR tap icon to expand Search
//   - Folded top FilterPill + refresh button always accessible

import { RotateCw, Search, X } from 'lucide-react'
import { useEffect, useRef } from 'react'
import type { CatalogItem } from '../../api/moviebox'
import { FilterPill } from '../components/FilterPill'
import { PosterGrid } from '../components/PosterGrid'
import type { BrowseFilter } from '../types'

interface BrowseScreenProps {
  items: CatalogItem[]
  query: string
  onQueryChange: (q: string) => void
  searchOpen: boolean
  onSearchOpenChange: (open: boolean) => void
  searching: boolean
  searchError: string | null
  filter: BrowseFilter
  onFilterChange: (next: BrowseFilter) => void
  loading: boolean
  loadingMore: boolean
  hasMore: boolean
  notice: string | null
  onRefresh: () => void
  onLoadMore: () => void
  onOpenItem: (item: CatalogItem) => void
  onPrefetchItem: (item: CatalogItem) => void
  onCancelPrefetch: () => void
}

export function BrowseScreen({
  items,
  query,
  onQueryChange,
  searchOpen,
  onSearchOpenChange,
  searching,
  searchError,
  filter,
  onFilterChange,
  loading,
  loadingMore,
  hasMore,
  notice,
  onRefresh,
  onLoadMore,
  onOpenItem,
  onPrefetchItem,
  onCancelPrefetch,
}: BrowseScreenProps) {
  const hasQuery = query.trim().length > 0
  const inputRef = useRef<HTMLInputElement | null>(null)
  const slideStartYRef = useRef<number | null>(null)

  useEffect(() => {
    if (searchOpen) {
      window.setTimeout(() => inputRef.current?.focus(), 60)
    }
  }, [searchOpen])

  return (
    <div
      className="min-h-full bg-[#07080b] px-3.5 pt-[max(0.85rem,env(safe-area-inset-top))] pb-28 space-y-3.5 max-w-5xl mx-auto"
      onTouchStart={(e) => {
        slideStartYRef.current = e.touches[0].clientY
      }}
      onTouchEnd={(e) => {
        if (slideStartYRef.current === null || searchOpen) return
        const dy = e.changedTouches[0].clientY - slideStartYRef.current
        slideStartYRef.current = null
        const scroller = e.currentTarget.parentElement
        if (dy > 55 && (!scroller || scroller.scrollTop <= 4)) {
          onSearchOpenChange(true)
        }
      }}
    >
      {/* Minimal top row: Browse + folded FilterPill + Search icon + Refresh */}
      <div className="sticky top-0 z-20 -mx-3.5 px-3.5 pt-1 pb-2 bg-[#07080b]/94 space-y-2">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-baseline gap-2 min-w-0">
            <h1 className="text-lg font-semibold tracking-tight text-white">Browse</h1>
            <span className="text-xs text-zinc-500">
              {searching ? 'Searching…' : items.length}
            </span>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <FilterPill value={filter} onChange={onFilterChange} />
            <button
              type="button"
              onClick={() => onSearchOpenChange(!searchOpen)}
              aria-label="Toggle search"
              className={`w-9 h-9 rounded-full border flex items-center justify-center active:scale-95 transition-transform ${
                searchOpen || hasQuery
                  ? 'bg-white text-[#07080b] border-white'
                  : 'bg-[#14161e] text-zinc-300 border-white/10'
              }`}
            >
              <Search className="w-4 h-4" />
            </button>
            <button
              type="button"
              onClick={onRefresh}
              disabled={loading}
              aria-label="Refresh browse"
              className="w-9 h-9 rounded-full bg-[#14161e] border border-white/10 flex items-center justify-center text-zinc-300 hover:text-white active:scale-95 transition-transform disabled:opacity-40"
            >
              <RotateCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} />
            </button>
          </div>
        </div>

        {/* Minimized Search bar — expands only on icon tap or slide down */}
        <div
          className={`overflow-hidden transition-[max-height,opacity] duration-220 ease-[cubic-bezier(0.22,1,0.36,1)] ${
            searchOpen || hasQuery ? 'max-h-14 opacity-100' : 'max-h-0 opacity-0 pointer-events-none'
          }`}
        >
          <div className="relative pt-0.5">
            <Search className="w-4 h-4 text-zinc-400 absolute left-3.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              ref={inputRef}
              type="search"
              value={query}
              onChange={(e) => onQueryChange(e.target.value)}
              placeholder="Search movies, series, anime…"
              className="w-full h-10 pl-10 pr-9 rounded-full bg-[#13151d] border border-white/12 text-sm text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/25"
            />
            <button
              type="button"
              onClick={() => {
                onQueryChange('')
                onSearchOpenChange(false)
              }}
              aria-label="Close search"
              className="absolute right-2 top-1/2 -translate-y-1/2 w-7 h-7 rounded-full flex items-center justify-center text-zinc-400 hover:text-white"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>
      </div>

      {searchError && (
        <div className="bc-surface rounded-2xl p-3 text-xs text-rose-300">
          {searchError}
        </div>
      )}

      {notice && items.length === 0 && (
        <div className="bc-surface rounded-2xl p-3 text-xs text-zinc-400">
          {notice}
        </div>
      )}

      <PosterGrid
        items={items}
        onOpen={onOpenItem}
        onPrefetch={onPrefetchItem}
        onCancelPrefetch={onCancelPrefetch}
        loading={loading || (searching && items.length === 0)}
        emptyText={hasQuery ? 'No matching titles found.' : 'No titles match this filter yet.'}
      />

      {!hasQuery && hasMore && items.length > 0 && (
        <div className="flex justify-center pt-2">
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
    </div>
  )
}
