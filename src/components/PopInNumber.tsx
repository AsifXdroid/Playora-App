// transitions.dev (https://transitions.dev) — 02 number pop-in, as a React
// component. Each changed digit swaps on a 3D drum (old leaves up, new
// rises, pulls back, springs past 100%); digits the old and new number
// share stay still. The CSS lives in src/index.css (.t-digit-group).
//
// The animation replays only while the value is changing; after
// --digit-dur + stagger (~700ms) the digits sit still as plain text.
import { useEffect, useRef, useState } from 'react'

export function PopInNumber({
  value,
  className,
}: {
  value: number | string
  className?: string
}) {
  const str = String(value)
  const [anim, setAnim] = useState<{ prev: string; next: string } | null>(null)
  const prevRef = useRef(str)

  useEffect(() => {
    const prev = prevRef.current
    if (prev === str) return
    prevRef.current = str
    setAnim({ prev, next: str })
    const t = window.setTimeout(() => setAnim(null), 700)
    return () => window.clearTimeout(t)
  }, [str])

  const display = anim ? anim.next : str
  const prev = anim ? anim.prev : null
  let same = 0
  if (prev) {
    while (same < prev.length && same < display.length && prev[same] === display[same]) same++
  }

  return (
    <span className={`t-digit-group ${anim ? 'is-animating' : ''} ${className ?? ''}`}>
      {[...display].map((ch, i) => {
        if (prev === null || i < same || !/\d/.test(ch)) {
          return (
            <span key={i} className="t-digit" data-same="">
              {ch}
            </span>
          )
        }
        const fromEnd = display.length - 1 - i
        // Old digit aligned from the right, as in the snippet's JS.
        const oldCh = prev[prev.length - (display.length - i)]
        return (
          <span
            key={i}
            className="t-digit-slot"
            {...(fromEnd === 1
              ? { 'data-stagger': '1' }
              : fromEnd === 0
                ? { 'data-stagger': '2' }
                : {})}
          >
            {oldCh && /\d/.test(oldCh) ? (
              <span className="t-digit-old" aria-hidden="true">
                {oldCh}
              </span>
            ) : null}
            <span className="t-digit">{ch}</span>
          </span>
        )
      })}
    </span>
  )
}
