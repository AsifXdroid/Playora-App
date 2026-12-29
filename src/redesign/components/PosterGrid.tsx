// PosterGrid — edge-to-edge minimal dark poster wall.
// Uses cv-card (content-visibility: auto), React.memo, and zero backdrop-filter
// so scrolling stays locked smoothly even on low-RAM Android devices.

import { memo } from 'react'
import type { CatalogItem } from '../../api/moviebox'
import { PosterArt } from '../../components/PosterArt'
import { providerLabel } from '../types'

interface PosterCardProps {
  item: CatalogItem
  onOpen: (item: CatalogItem) => void
  onPrefetch?: (item: CatalogItem) => void
  onCancelPrefetch?: () => void
  /** Search results: name the source each result came from. */
  showSource?: boolean
}

export const PosterCard = memo(function PosterCard({
  item,
  onOpen,
  onPrefetch,
  onCancelPrefetch,
  showSource = false,
}: PosterCardProps) {
  return (
    <button
      type="button"
      onClick={() => onOpen(item)}
      onPointerDown={() => onPrefetch?.(item)}
      onPointerCancel={() => onCancelPrefetch?.()}
      onPointerLeave={() => onCancelPrefetch?.()}
      className="cv-card relative aspect-2/3 w-full rounded-2xl overflow-hidden text-left border border-white/[0.08] bg-[#101218] active:scale-[0.97] transition-transform"
    >
      <PosterArt
        title={item.title}
        subtitle={null}
        year={item.year}
        posterUrl={item.poster_url}
        showOverlayText={false}
      />
      <div className="pointer-events-none absolute inset-x-0 bottom-0 h-24 bg-gradient-to-t from-[#08090c] via-[#08090c]/55 to-transparent" />
      <div className="pointer-events-none absolute inset-x-0 bottom-0 p-2.5">
        <p className="text-[13px] font-medium text-white leading-tight line-clamp-2">
          {item.title}
        </p>
        <p className="text-[11px] text-zinc-400 mt-0.5 capitalize truncate">
          {item.media_type}
          {item.year ? ` · ${item.year}` : ''}
          {showSource ? ` · ${providerLabel(item.id.provider)}` : ''}
        </p>
      </div>
    </button>
  )
})

interface PosterGridProps {
  items: CatalogItem[]
  onOpen: (item: CatalogItem) => void
  onPrefetch?: (item: CatalogItem) => void
  onCancelPrefetch?: () => void
  emptyText?: string
  loading?: boolean
  showSource?: boolean
}

export function PosterGrid({
  items,
  onOpen,
  onPrefetch,
  onCancelPrefetch,
  emptyText = 'Nothing to show yet.',
  loading = false,
  showSource = false,
}: PosterGridProps) {
  if (loading && items.length === 0) {
    return (
      <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 gap-2.5">
        {Array.from({ length: 8 }).map((_, i) => (
          <div
            key={i}
            className="aspect-2/3 rounded-2xl bg-[#12141b] border border-white/[0.06]"
          />
        ))}
      </div>
    )
  }

  if (items.length === 0) {
    return (
      <div className="py-16 text-center text-sm text-zinc-500">
        {emptyText}
      </div>
    )
  }

  return (
    <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 gap-2.5">
      {items.map((item) => (
        <PosterCard
          key={`${item.id.provider}:${item.id.value}`}
          item={item}
          onOpen={onOpen}
          onPrefetch={onPrefetch}
          onCancelPrefetch={onCancelPrefetch}
          showSource={showSource}
        />
      ))}
    </div>
  )
}
