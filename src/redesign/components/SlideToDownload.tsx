// SlideToDownload — slide-to-confirm pill (user-supplied design,
// 2026-12-29, adapted to settled rules: white success, no green,
// fake glass only — translucent fill + thin border + top highlight,
// no backdrop-blur/live blur anywhere).
//
// Drag the white thumb; progress fill grows, label fades/slides.
// Release at >=82% completes (vibrate + completed state); release
// earlier springs back. Download never starts on a plain tap.

import { useRef, useState } from 'react'

interface SlideToDownloadProps {
  onComplete: () => void
  label?: string
  completedLabel?: string
  disabled?: boolean
}

const THUMB_SIZE = 52 // px
const PADDING = 4 // px
const TRIGGER_RATIO = 0.82

export function SlideToDownload({
  onComplete,
  label = 'Slide to download',
  completedLabel = 'Starting download…',
  disabled = false,
}: SlideToDownloadProps) {
  const trackRef = useRef<HTMLDivElement>(null)
  const [dragX, setDragX] = useState(0)
  const [maxDrag, setMaxDrag] = useState(0)
  const [isDragging, setIsDragging] = useState(false)
  const [isCompleted, setIsCompleted] = useState(false)

  const progress = maxDrag > 0 ? Math.min(Math.max(dragX / maxDrag, 0), 1) : 0

  const complete = () => {
    if (disabled || isCompleted) return
    setIsCompleted(true)
    if (typeof navigator !== 'undefined' && 'vibrate' in navigator) {
      navigator.vibrate(18)
    }
    onComplete()
  }

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (disabled || isCompleted || !trackRef.current) return
    e.currentTarget.setPointerCapture(e.pointerId)
    const rect = trackRef.current.getBoundingClientRect()
    setMaxDrag(Math.max(0, rect.width - THUMB_SIZE - PADDING * 2))
    setIsDragging(true)
  }

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!isDragging || !trackRef.current) return
    const rect = trackRef.current.getBoundingClientRect()
    const rawX = e.clientX - rect.left - PADDING - THUMB_SIZE / 2
    setDragX(Math.min(Math.max(rawX, 0), maxDrag))
  }

  const handlePointerUp = () => {
    if (!isDragging) return
    setIsDragging(false)
    if (progress >= TRIGGER_RATIO) {
      setDragX(maxDrag)
      complete()
    } else {
      setDragX(0)
    }
  }

  return (
    <div
      ref={trackRef}
      className={`relative h-[60px] w-full select-none overflow-hidden rounded-full border p-1 transition-colors duration-300 ${
        isCompleted
          ? 'border-white/40 bg-white/[0.14]'
          : 'border-white/10 bg-white/[0.06] shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]'
      } ${disabled ? 'opacity-40 pointer-events-none' : ''}`}
    >
      {/* Progressive track fill (transform only — no layout/blur cost) */}
      <div
        className="pointer-events-none absolute inset-0 origin-left bg-gradient-to-r from-white/10 to-white/20"
        style={{
          transform: `scaleX(${isCompleted ? 1 : progress})`,
          transition: isDragging
            ? 'none'
            : 'transform 380ms cubic-bezier(0.22, 1, 0.36, 1)',
        }}
      />

      {/* Idle label with progressive fade */}
      <div
        className="pointer-events-none absolute inset-0 flex items-center justify-center text-[15px] font-medium tracking-wide text-white/90"
        style={{
          opacity: isCompleted ? 0 : Math.max(1 - progress * 2.2, 0),
          transform: `translate3d(${progress * 14}px, 0, 0)`,
          transition: isDragging
            ? 'none'
            : 'opacity 250ms ease, transform 380ms cubic-bezier(0.22, 1, 0.36, 1)',
        }}
      >
        <span className="animate-pulse">{label}</span>
      </div>

      {/* Completed state — white, never green */}
      <div
        className="pointer-events-none absolute inset-0 flex items-center justify-center gap-2 text-[15px] font-medium text-white"
        style={{
          opacity: isCompleted ? 1 : 0,
          transform: `scale(${isCompleted ? 1 : 0.92})`,
          transition:
            'opacity 260ms ease 80ms, transform 320ms cubic-bezier(0.34, 1.56, 0.64, 1) 80ms',
        }}
      >
        <span className="h-4 w-4 animate-spin rounded-full border-2 border-white border-t-transparent" />
        <span>{completedLabel}</span>
      </div>

      {/* Draggable circular thumb */}
      <div
        role="slider"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(progress * 100)}
        aria-disabled={disabled}
        tabIndex={disabled ? -1 : 0}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerUp}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault()
            complete()
          }
        }}
        style={{
          width: THUMB_SIZE,
          height: THUMB_SIZE,
          transform: `translate3d(${dragX}px, 0, 0) scale(${
            isDragging ? 0.94 : isCompleted ? 0 : 1
          })`,
          opacity: isCompleted ? 0 : 1,
          transition: isDragging
            ? 'transform 40ms linear'
            : 'transform 420ms cubic-bezier(0.34, 1.56, 0.64, 1), opacity 200ms ease',
        }}
        className="relative z-10 flex cursor-grab touch-none items-center justify-center rounded-full bg-white text-zinc-950 shadow-[0_4px_16px_rgba(0,0,0,0.45)] outline-none focus-visible:ring-2 focus-visible:ring-white/60 active:cursor-grabbing"
      >
        {/* Download arrow + chevron, slight tilt as it slides */}
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth={2.2}
          strokeLinecap="round"
          strokeLinejoin="round"
          className="h-5 w-5"
          style={{ transform: `translate3d(${progress * 2}px, 0, 0)` }}
          aria-hidden="true"
        >
          <path d="M10 3v10m0 0-3.5-3.5M10 13l3.5-3.5" />
          <path d="M4 16v2.5A2.5 2.5 0 0 0 6.5 21h7A2.5 2.5 0 0 0 16 18.5V16" />
          <path d="m18.5 8 3 3-3 3" />
        </svg>
      </div>
    </div>
  )
}
