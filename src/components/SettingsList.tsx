// Flat Material 3 settings rows (Track 1 Settings redesign, Dec 2026).
//
// Row grammar: label left, grey current value + chevron (drill-in) or a
// switch (boolean) right, no per-row dividers, full-row tap target
// (min 56px). Switches apply immediately — there is no Save button.
// These are module-level presentational components on purpose: defining
// them inside App would remount them on every App render and steal focus
// from controlled inputs (e.g. a text field).
import React from 'react'
import { Check, ChevronLeft, ChevronRight, Info } from 'lucide-react'
import { LiquidSwitch } from './bencho/LiquidSwitch'
import { PopoverTrigger } from '@ui-sdk/react/popover'
import {
  GlassPopover,
  GlassPopoverContent,
  GlassPopoverDescription,
  GlassPopoverTitle,
} from './liquid-glass/glass-popover'

// Bencho liquid toggle (bencho.dev, MIT): the droplet stretches as it
// slides across the track, and it can be dragged, not just tapped. Same
// behaviour as before (controlled checked + onToggle, role="switch"),
// same 46x23 footprint in the row — only the visuals changed.
export function SettingsSwitch({
  checked,
  onToggle,
  label,
}: {
  checked: boolean
  onToggle: () => void
  label: string
}) {
  return <LiquidSwitch checked={checked} onChange={onToggle} label={label} />
}

export function SettingsRow({
  label,
  icon,
  hint,
  info,
  value,
  onClick,
  chevron,
  right,
  disabled,
}: {
  label: string
  icon?: React.ReactNode
  hint?: string
  // Long explanation, hidden behind a tap-to-explain (i) instead of
  // an inline hint. Only renders on non-button rows: a button inside
  // a button row would be invalid HTML.
  info?: string
  value?: string
  onClick?: () => void
  chevron?: boolean
  right?: React.ReactNode
  disabled?: boolean
}) {
  const inner = (
    <>
      <span className="flex items-center gap-3 flex-1 min-w-0 text-left">
        {icon && (
          <span className="w-8 h-8 rounded-[10px] bg-white/[0.06] border border-white/[0.08] flex items-center justify-center text-zinc-200 shrink-0">
            {icon}
          </span>
        )}
        <span className="flex-1 min-w-0">
          <span className="flex items-center gap-1.5 min-w-0">
            <span className="block text-sm font-medium text-white">{label}</span>
            {info && !onClick && (
              <GlassPopover>
                <PopoverTrigger
                  render={
                    <button
                      type="button"
                      aria-label={`About ${label}`}
                      className="w-5 h-5 rounded-full border border-white/20 text-[#8A8F98] hover:text-white flex items-center justify-center shrink-0"
                    >
                      <Info className="w-3 h-3" />
                    </button>
                  }
                />
                <GlassPopoverContent over="edge" side="bottom" align="start">
                  <GlassPopoverTitle>{label}</GlassPopoverTitle>
                  <GlassPopoverDescription>{info}</GlassPopoverDescription>
                </GlassPopoverContent>
              </GlassPopover>
            )}
          </span>
          {hint && <span className="block text-xs text-[#8A8F98] mt-0.5 leading-snug break-words">{hint}</span>}
        </span>
      </span>
      <span className="flex items-center gap-2 shrink-0 min-w-0">
        {value !== undefined && value !== '' && (
          <span className="text-xs text-[#8A8F98] truncate max-w-[110px] sm:max-w-[180px]">{value}</span>
        )}
        {right}
        {chevron && (
          <ChevronRight className="w-4 h-4 text-[#8A8F98] shrink-0 transition-transform duration-150 group-hover:translate-x-0.5" />
        )}
      </span>
    </>
  )
  const cls = `group w-full min-h-[56px] px-2 py-3.5 flex items-center justify-between gap-3 rounded-2xl transition-[background-color,transform] duration-150 ${
    disabled ? 'opacity-50' : ''
  } ${onClick && !disabled ? 'hover:bg-white/[0.05] active:bg-white/[0.08] active:scale-[0.995] cursor-pointer' : ''}`
  if (onClick && !disabled) {
    return (
      <button type="button" onClick={onClick} className={cls}>
        {inner}
      </button>
    )
  }
  return <div className={cls}>{inner}</div>
}

export function SettingsSection({
  title,
  children,
}: {
  title: string
  children: React.ReactNode
}) {
  return (
    <section className="space-y-1.5">
      <h3 className="text-[11px] font-semibold uppercase tracking-wider text-[#8A8F98] px-2">
        {title}
      </h3>
      <div className="divide-y divide-white/[0.06]">
        {children}
      </div>
    </section>
  )
}

// Global back-button rule: a BARE icon, no plate/circle behind it —
// the circle background is gone app-wide (detail, Settings,
// everywhere). The 48px tap target stays so it is easily tappable;
// the screen title stays beside it, the parent-page label
// ("Settings", "Back", ...) never does.
export function ProminentBackButton({ onBack }: { onBack: () => void }) {
  return (
    <button
      type="button"
      onClick={onBack}
      aria-label="Back"
      className="w-12 h-12 shrink-0 flex items-center justify-center text-white"
    >
      <ChevronLeft className="w-7 h-7" strokeWidth={2.5} />
    </button>
  )
}

export function SettingsSubHeader({
  title,
  onBack,
}: {
  title: string
  onBack: () => void
}) {
  return (
    <div className="flex items-center gap-3 min-w-0">
      <ProminentBackButton onBack={onBack} />
      <h2 className="text-lg font-medium tracking-tight text-white truncate">{title}</h2>
    </div>
  )
}

export function SettingsOptionRow({
  label,
  hint,
  selected,
  onSelect,
}: {
  label: string
  hint?: string
  selected: boolean
  onSelect: () => void
}) {
  return (
    <button
      type="button"
      onClick={onSelect}
      className="w-full min-h-[52px] px-1 py-2.5 flex items-center justify-between gap-3 rounded-xl hover:bg-white/4 active:bg-white/6 transition-colors text-left"
    >
      <span className="min-w-0">
        <span className="block text-sm text-white">{label}</span>
        {hint && <span className="block text-xs text-[#8A8F98] mt-0.5">{hint}</span>}
      </span>
      {selected && <Check className="w-4 h-4 text-white shrink-0" />}
    </button>
  )
}

export function SettingsNote({ children }: { children: React.ReactNode }) {
  return <p className="text-xs text-[#8A8F98] leading-relaxed px-1 pt-1">{children}</p>
}
