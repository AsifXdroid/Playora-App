// PosterGrid — edge-to-edge minimal dark poster wall.
// Uses cv-card (content-visibility: auto), React.memo, and zero backdrop-filter
// so scrolling stays locked smoothly even on low-RAM Android devices.
//
// variant="brick" (Home Explore, user 2026-12-29): staggered masonry like
// bricks on a wall — columns start at different heights, poster aspects vary
// by a deterministic pattern. Lines never start or end level. Title sits
// INSIDE the poster bottom, small, on a gradient scrim; no year/type tags,
// nothing outside the card (user verdict on preview #135 screenshot).
// Distribution is greedy shortest-column over estimated heights, which is
// prefix-stable: Load more appends without reshuffling cards already on
// screen.

import { memo, useEffect, useMemo, useState } from 'react'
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

// ---- Brick (masonry) variant ----

/** Poster height/width ratios cycled deterministically per card. */
const BRICK_RATIOS = [1.5, 1.18, 1.34, 1.62, 1.24, 1.44, 1.12, 1.54]
const BRICK_ASPECTS = [
  'aspect-[2/3]',
  'aspect-[17/20]',
  'aspect-[3/4]',
  'aspect-[5/8]',
  'aspect-[4/5]',
  'aspect-[7/10]',
  'aspect-[9/10]',
  'aspect-[13/20]',
]
/** Each column starts dropped by a different amount — the brick offset. */
const BRICK_DROPS = [0, 26, 12, 34, 18, 8]
/** Vertical gap between cards, in ratio units for balancing. */
const BRICK_GAP_RATIO = 0.08

function brickSlot(index: number): number {
  // Deterministic pseudo-random slot so neighbours rarely share a height,
  // and the same list always lays out the same way.
  return (index * 5 + Math.floor(index / 3) * 3 + 1) % BRICK_RATIOS.length
}

function useBrickColumns(): number {
  const [cols, setCols] = useState(3)
  useEffect(() => {
    const queries: [string, number][] = [
      ['(min-width: 1024px)', 6],
      ['(min-width: 768px)', 5],
      ['(min-width: 640px)', 4],
      ['(min-width: 0px)', 3],
    ]
    const update = () => {
      for (const [q, n] of queries) {
        if (window.matchMedia(q).matches) {
          setCols(n)
          return
        }
      }
    }
    update()
    const mqls = queries.map(([q]) => window.matchMedia(q))
    mqls.forEach((m) => m.addEventListener('change', update))
    return () => mqls.forEach((m) => m.removeEventListener('change', update))
  }, [])
  return cols
}

const BrickCard = memo(function BrickCard({
  item,
  slot,
  onOpen,
  onPrefetch,
  onCancelPrefetch,
}: PosterCardProps & { slot: number }) {
  return (
    <button
      type="button"
      onClick={() => onOpen(item)}
      onPointerDown={() => onPrefetch?.(item)}
      onPointerCancel={() => onCancelPrefetch?.()}
      onPointerLeave={() => onCancelPrefetch?.()}
      className="cv-card relative block w-full text-left active:scale-[0.97] transition-transform"
    >
      <div
        className={`relative w-full ${BRICK_ASPECTS[slot]} rounded-2xl overflow-hidden border border-white/[0.08] bg-[#101218]`}
      >
        <PosterArt
          title={item.title}
          subtitle={null}
          year={item.year}
          posterUrl={item.poster_url}
          showOverlayText={false}
        />
        {/* Title inside the poster bottom, small — readable when the
            thumbnail itself doesn't show the name. No tags, nothing
            outside the card. Fake scrim only, no blur. */}
        <div className="pointer-events-none absolute inset-x-0 bottom-0 h-16 bg-gradient-to-t from-[#08090c]/90 via-[#08090c]/45 to-transparent" />
        <p className="pointer-events-none absolute inset-x-0 bottom-0 p-2 text-[12px] font-medium text-white leading-tight line-clamp-2">
          {item.title}
        </p>
      </div>
    </button>
  )
})

function BrickGrid({ items, onOpen, onPrefetch, onCancelPrefetch }: PosterGridProps) {
  const cols = useBrickColumns()
  const columns = useMemo(() => {
    const buckets: { item: CatalogItem; slot: number }[][] = Array.from(
      { length: cols },
      () => [],
    )
    const heights = BRICK_DROPS.slice(0, cols).map((d) => d / 100)
    items.forEach((item, index) => {
      const slot = brickSlot(index)
      let target = 0
      for (let c = 1; c < cols; c++) {
        if (heights[c] < heights[target]) target = c
      }
      buckets[target].push({ item, slot })
      heights[target] += BRICK_RATIOS[slot] + BRICK_GAP_RATIO
    })
    return buckets
  }, [items, cols])

  return (
    <div className="flex gap-2.5 items-start">
      {columns.map((bucket, c) => (
        <div
          key={c}
          className="flex-1 min-w-0 flex flex-col gap-2.5"
          style={{ paddingTop: BRICK_DROPS[c % BRICK_DROPS.length] }}
        >
          {bucket.map(({ item, slot }) => (
            <BrickCard
              key={`${item.id.provider}:${item.id.value}`}
              item={item}
              slot={slot}
              onOpen={onOpen}
              onPrefetch={onPrefetch}
              onCancelPrefetch={onCancelPrefetch}
            />
          ))}
        </div>
      ))}
    </div>
  )
}

function BrickSkeleton() {
  const cols = useBrickColumns()
  return (
    <div className="flex gap-2.5 items-start" aria-hidden="true">
      {Array.from({ length: cols }).map((_, c) => (
        <div
          key={c}
          className="flex-1 min-w-0 flex flex-col gap-2.5"
          style={{ paddingTop: BRICK_DROPS[c % BRICK_DROPS.length] }}
        >
          {[0, 1, 2].map((r) => (
            <div
              key={r}
              className={`${BRICK_ASPECTS[brickSlot(c * 3 + r)]} rounded-2xl bg-[#12141b] border border-white/[0.06]`}
            />
          ))}
        </div>
      ))}
    </div>
  )
}

interface PosterGridProps {
  items: CatalogItem[]
  onOpen: (item: CatalogItem) => void
  onPrefetch?: (item: CatalogItem) => void
  onCancelPrefetch?: () => void
  emptyText?: string
  loading?: boolean
  showSource?: boolean
  /** 'brick' = staggered masonry wall (Home Explore). Default plain grid. */
  variant?: 'grid' | 'brick'
}

export function PosterGrid({
  items,
  onOpen,
  onPrefetch,
  onCancelPrefetch,
  emptyText = 'Nothing to show yet.',
  loading = false,
  showSource = false,
  variant = 'grid',
}: PosterGridProps) {
  if (loading && items.length === 0) {
    if (variant === 'brick') return <BrickSkeleton />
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

  if (variant === 'brick') {
    return (
      <BrickGrid
        items={items}
        onOpen={onOpen}
        onPrefetch={onPrefetch}
        onCancelPrefetch={onCancelPrefetch}
      />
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
