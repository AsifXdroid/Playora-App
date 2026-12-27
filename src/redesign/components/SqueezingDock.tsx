// Bottom navigation — locked layout (2026-12-27):
// floating pill Home · Library · Settings (left/center) + separate
// floating circular Search button bottom-right on the same line.
// Fake glass only (translucent fill + border + highlight, no live blur).
// Squeezes to a single icon on scroll down; tap to expand.

import { Home, Library, Play, Search, Settings } from 'lucide-react'
import type { NavTab } from '../types'

interface SqueezingDockProps {
  active: NavTab
  squeezed: boolean
  onSelect: (tab: NavTab) => void
  onExpand: () => void
  onOpenSearch: () => void
  /** Downloads badge count shown on the Library icon. */
  libraryBadge?: number
  canResume: boolean
  resumeTitle?: string | null
  onResume: () => void
  hasTorrentPill?: boolean
}

const TABS: { id: NavTab; label: string; Icon: typeof Home }[] = [
  { id: 'home', label: 'Home', Icon: Home },
  { id: 'library', label: 'Library', Icon: Library },
  { id: 'settings', label: 'Settings', Icon: Settings },
]

export function SqueezingDock({
  active,
  squeezed,
  onSelect,
  onExpand,
  onOpenSearch,
  libraryBadge = 0,
  canResume,
  resumeTitle,
  onResume,
  hasTorrentPill = false,
}: SqueezingDockProps) {
  const activeIdx = Math.max(0, TABS.findIndex((t) => t.id === active))
  const ActiveIcon = TABS[activeIdx].Icon
  const EXPANDED_W = 164
  const SQUEEZED_W = 50

  return (
    <div className="fixed bottom-[max(0.85rem,env(safe-area-inset-bottom))] inset-x-3.5 z-40 flex items-end justify-between pointer-events-none">
      <div className="flex items-center gap-2 pointer-events-auto">
        <nav
          aria-label="Primary navigation"
          onClick={() => {
            if (squeezed) onExpand()
          }}
          style={{ width: squeezed ? SQUEEZED_W : EXPANDED_W }}
          className="bc-dock-pill relative h-[50px] rounded-full overflow-hidden transition-[width] duration-300 ease-[cubic-bezier(0.22,1,0.36,1)] shrink-0"
        >
          <div
            className={`absolute inset-0 p-1 grid grid-cols-3 items-center transition-opacity duration-200 ${
              squeezed ? 'opacity-0 pointer-events-none' : 'opacity-100'
            }`}
          >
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
                  {id === 'library' && libraryBadge > 0 && (
                    <span className="absolute top-1 right-2 min-w-4 h-4 px-1 rounded-full bg-rose-500 text-white text-[10px] font-bold flex items-center justify-center">
                      {libraryBadge > 9 ? '9+' : libraryBadge}
                    </span>
                  )}
                </button>
              )
            })}
          </div>
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation()
              onExpand()
            }}
            aria-label={`Expand navigation (${TABS[activeIdx].label})`}
            className={`absolute inset-0 flex items-center justify-center text-white transition-all duration-200 ${
              squeezed ? 'opacity-100 scale-100' : 'opacity-0 scale-75 pointer-events-none'
            }`}
          >
            <ActiveIcon className="w-[19px] h-[19px]" />
            {libraryBadge > 0 && (
              <span className="absolute top-1.5 right-1.5 min-w-4 h-4 px-1 rounded-full bg-rose-500 text-white text-[10px] font-bold flex items-center justify-center">
                {libraryBadge > 9 ? '9+' : libraryBadge}
              </span>
            )}
          </button>
        </nav>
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
      <button
        type="button"
        onClick={onOpenSearch}
        aria-label="Search"
        className={`bc-dock-pill pointer-events-auto w-[50px] h-[50px] rounded-full flex items-center justify-center text-zinc-100 active:scale-95 transition-transform duration-200 shrink-0 ${
          hasTorrentPill ? 'mb-16' : ''
        }`}
      >
        <Search className="w-5 h-5" />
      </button>
    </div>
  )
}
