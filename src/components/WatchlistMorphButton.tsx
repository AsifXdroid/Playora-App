// Zero-shift Watchlist / Favourite morph button adapted from
// 21ar/open-ui Apple TV (1060580978): "+" morphs cleanly into "✓"
// using GPU-only transform + opacity, never resizing or shifting neighbors.

interface WatchlistMorphButtonProps {
  saved: boolean
  onClick: () => void
  className?: string
  ariaLabel?: string
}

export function WatchlistMorphButton({
  saved,
  onClick,
  className = '',
  ariaLabel,
}: WatchlistMorphButtonProps) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-label={ariaLabel ?? (saved ? 'Remove from favourites' : 'Add to favourites')}
      aria-pressed={saved}
      className={`bc-watchlist-btn ${saved ? 'is-saved' : ''} w-11 h-11 rounded-full border border-white/18 bg-[#12141b] flex items-center justify-center shrink-0 active:scale-95 transition-transform cursor-pointer ${
        saved ? 'text-white border-white/60 bg-white/[0.10]' : 'text-white'
      } ${className}`}
    >
      <span className="relative w-5 h-5 flex items-center justify-center">
        <svg
          className="bc-morph-line bc-morph-plus absolute inset-0 w-5 h-5"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="2.3"
          strokeLinecap="round"
        >
          <path d="M12 5v14M5 12h14" />
        </svg>
        <svg
          className="bc-morph-line bc-morph-check absolute inset-0 w-5 h-5"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="2.5"
          strokeLinecap="round"
          strokeLinejoin="round"
        >
          <path d="M5 13l4 4L19 7" />
        </svg>
      </span>
    </button>
  )
}
