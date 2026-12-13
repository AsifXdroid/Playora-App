// Settings-row size for the Bencho liquid toggle.
//
// The block draws at 92x46 in its own units; the settings rows use a
// 44x24 switch. This wrapper shows it at 46x23 (scale 0.5) — the block's
// own `local()` divides pointer deltas back out of any scale, so dragging
// still tracks the finger exactly. Same tap target as the old switch.
import { Toggle } from './Toggle'

export function LiquidSwitch({
  checked,
  onChange,
  label,
}: {
  checked: boolean
  onChange: (next: boolean) => void
  label: string
}) {
  return (
    <span
      className="relative inline-block shrink-0"
      style={{ width: 46, height: 23 }}
    >
      <span
        className="absolute left-0 top-0 origin-top-left"
        style={{ transform: 'scale(0.5)' }}
      >
        <Toggle checked={checked} onChange={onChange} label={label} />
      </span>
    </span>
  )
}
