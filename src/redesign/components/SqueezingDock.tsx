// SqueezingDock — zero-overflow, GPU-smooth left-squeezing bottom dock.
// Uses ONE fixed-left container with pure transform + clean width transition
// (NO competing flex-grow spacers or multi-button max-w/gap fights).

import { Compass, Home, Library, Play, Search, Settings } from 'lucide-react'
import type { NavTab } from '../types'

interface SqueezingDockProps {
  active: NavTab
  squeezed: boolean
  onSelect: (tab: NavTab) => void
  onExpand: () => void
  onOpenSearch: () => void
  canResume: boolean
  resumeTitle?: string | null
  onResume: () => void
  hasTorrentPill?: boolean
}

const TABS: { id: NavTab; label: string; Icon: typeof Home }[] = [
  { id: 'home', label: 'Home', Icon: Home },
  { id: 'browse', label: 'Browse', Icon: Compass },
  { id: 'library', label: 'Library', Icon: Library },
  { id: 'settings', label: 'Settings', Icon: Settings },
]

export function SqueezingDock({
  active,
  squeezed,
  onSelect,
  onExpand,
  onOpenSearch,
  canResume,
  resumeTitle,
  onResume,
  hasTorrentPill = false,
}: SqueezingDockProps) {
  const activeIdx = Math.max(0, TABS.findIndex((t) => t.id === active))
  const ActiveIcon = TABS[activeIdx].Icon

  // Expanded dock geometry: 4 equal 52px slots + 8px padding = 216px
  const EXPANDED_W = 216
  const SQUEEZED_W = 50

  return (
    <>
      {/* Floating Search shortcut — right corner just above the nav line */}
      <button
        type="button"
        onClick={onOpenSearch}
        aria-label="Search"
        className={`bc-dock-pill fixed right-3.5 z-40 w-11 h-11 rounded-full flex items-center justify-center text-zinc-100 active:scale-95 transition-[transform,bottom,opacity] duration-250 ease-[cubic-bezier(0.22,1,0.36,1)] ${
          hasTorrentPill
            ? 'bottom-[max(8.4rem,calc(env(safe-area-inset-bottom)+7.6rem))]'
            : 'bottom-[max(4.65rem,calc(env(safe-area-inset-bottom)+3.95rem))]'
        }`}
      >
        <Search className="w-[18px] h-[18px]" />
      </button>

      {/* Main Dock — always anchored left, centered via pure GPU translateX when expanded */}
      <div
        className="fixed bottom-[max(0.85rem,env(safe-area-inset-bottom))] left-3.5 z-40 flex items-center gap-2 transition-transform duration-300 ease-[cubic-bezier(0.22,1,0.36,1)] will-change-transform"
        style={{
          transform: squeezed
            ? 'translate3d(0, 0, 0)'
            : `translate3d(calc(50vw - ${(EXPANDED_W + (canResume ? 56 : 0)) / 2}px - 14px), 0, 0)`,
        }}
      >
        <nav
          aria-label="Primary navigation"
          onClick={() => {
            if (squeezed) onExpand()
          }}
          style={{ width: squeezed ? SQUEEZED_W : EXPANDED_W }}
          className="bc-dock-pill relative h-[50px] rounded-full overflow-hidden transition-[width] duration-300 ease-[cubic-bezier(0.22,1,0.36,1)] shrink-0"
        >
          {/* Expanded 4-tab row */}
          <div
            className={`absolute inset-0 p-1 grid grid-cols-4 items-center transition-opacity duration-200 ${
              squeezed ? 'opacity-0 pointer-events-none' : 'opacity-100'
            }`}
          >
            {/* Gliding active white indicator pill (pure GPU translateX) */}
            <span
              aria-hidden
              className="absolute top-1 bottom-1 left-1 w-[50px] rounded-full bg-white transition-transform duration-250 ease-[cubic-bezier(0.22,1,0.36,1)]"
              style={{ transform: `translate3d(${activeIdx * 52}px, 0, 0)` }}
            />
            {TABS.map(({ id, label, Icon }) => {
              const isActive = id === active
              return (
                <button
                  key={id}
                  type="button"
                  onClick={() => onSelect(id)}
                  aria-label={label}
                  aria-current={isActive ? 'page' : undefined}
                  className={`relative z-10 h-[42px] w-full rounded-full flex items-center justify-center transition-colors duration-200 active:scale-95 ${
                    isActive ? 'text-[#07080b]' : 'text-zinc-400 hover:text-white'
                  }`}
                >
                  <Icon className="w-[19px] h-[19px]" />
                </button>
              )
            })}
          </div>

          {/* Squeezed single-icon view (crossfades cleanly in the exact same pill) */}
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation()
              onExpand()
            }}
            aria-label={`Expand navigation (${TABS[activeIdx].label})`}
            className={`absolute inset-0 flex items-center justify-center text-white transition-all duration-200 ${
              squeezed
                ? 'opacity-100 scale-100'
                : 'opacity-0 scale-75 pointer-events-none'
            }`}
          >
            <ActiveIcon className="w-[19px] h-[19px]" />
          </button>
        </nav>

        {/* Adjacent Resume circle — smoothly shrinks away on squeeze */}
        {canResume && (
          <button
            type="button"
            onClick={onResume}
            tabIndex={squeezed ? -1 : 0}
            aria-label={resumeTitle ? `Resume ${resumeTitle}` : 'Resume last watched'}
            className={`w-[48px] h-[48px] rounded-full bg-white text-[#07080b] flex items-center justify-center shadow-[0_8px_24px_rgba(0,0,0,0.45)] shrink-0 transition-[transform,opacity] duration-250 ease-[cubic-bezier(0.22,1,0.36,1)] active:scale-95 ${
              squeezed ? 'scale-0 opacity-0 pointer-events-none' : 'scale-100 opacity-100'
            }`}
          >
            <Play className="w-5 h-5 fill-current ml-0.5" />
          </button>
        )}
      </div>
    </>
  )
}
