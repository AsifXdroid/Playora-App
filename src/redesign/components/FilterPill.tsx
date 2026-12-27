// FilterPill — compact expanding filter pill adapted from
// 21ar/open-ui JioHotstar Bottom Filter Tab (1060482617).
// Squeezed to a single tiny pill when idle; expands horizontally only when tapped.

import { SlidersHorizontal, X } from 'lucide-react'
import { useState } from 'react'
import type { BrowseFilter } from '../types'

interface FilterPillProps {
  value: BrowseFilter
  onChange: (next: BrowseFilter) => void
  className?: string
}

const OPTIONS: { id: BrowseFilter; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'movie', label: 'Movies' },
  { id: 'series', label: 'Series' },
  { id: 'anime', label: 'Anime' },
]

export function FilterPill({ value, onChange, className = '' }: FilterPillProps) {
  const [open, setOpen] = useState(false)
  const activeLabel = OPTIONS.find((o) => o.id === value)?.label ?? 'All'

  if (!open) {
    return (
      <div className={`flex items-center gap-1.5 ${className}`}>
        <button
          type="button"
          onClick={() => setOpen(true)}
          aria-label={`Filter: ${activeLabel}`}
          className="bc-dock-pill h-9 px-3 rounded-full flex items-center gap-1.5 text-xs font-medium text-zinc-100 active:scale-95 transition-transform"
        >
          <SlidersHorizontal className="w-3.5 h-3.5 text-zinc-300" />
          <span>{value === 'all' ? 'Filter' : activeLabel}</span>
        </button>
        {value !== 'all' && (
          <button
            type="button"
            onClick={() => onChange('all')}
            aria-label="Clear filter"
            className="bc-dock-pill h-9 w-9 rounded-full flex items-center justify-center text-zinc-300 hover:text-white active:scale-95 transition-transform"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        )}
      </div>
    )
  }

  return (
    <div
      className={`bc-dock-pill h-9 p-1 rounded-full flex items-center gap-0.5 max-w-full overflow-x-auto no-scrollbar ${className}`}
    >
      {OPTIONS.map((opt) => {
        const isActive = opt.id === value
        return (
          <button
            key={opt.id}
            type="button"
            onClick={() => {
              onChange(opt.id)
              setOpen(false)
            }}
            className={`h-7 px-2.5 rounded-full text-xs font-medium whitespace-nowrap transition-colors shrink-0 ${
              isActive ? 'bg-white text-[#08090c]' : 'text-zinc-300 hover:text-white'
            }`}
          >
            {opt.label}
          </button>
        )
      })}
      <button
        type="button"
        onClick={() => setOpen(false)}
        aria-label="Close filters"
        className="h-7 w-7 rounded-full flex items-center justify-center text-zinc-400 hover:text-white shrink-0"
      >
        <X className="w-3.5 h-3.5" />
      </button>
    </div>
  )
}
