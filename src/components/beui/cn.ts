// Minimal stand-in for beUI's `cn` (clsx + tailwind-merge).
//
// beUI's lib/utils.ts is `twMerge(clsx(inputs))`, but this app does not
// install clsx or tailwind-merge, and the task adds no new npm packages.
// This version joins classes and resolves conflicts the way tailwind-merge
// does, but only for the utility groups this app actually overrides on a
// beUI button (height, width, padding, text size, text colour, background,
// rounding, shadow, opacity — including `disabled:` / `hover:` / `sm:`
// prefixed variants). It is not a general tailwind-merge: classes outside
// those groups are kept as-is, in order.
type ClassValue = string | false | null | undefined

function groupOf(cls: string): string | null {
  const parts = cls.split(':')
  const base = parts[parts.length - 1]
  const prefix = parts.slice(0, -1).join(':')
  let g: string | null = null
  if (/^h-/.test(base)) g = 'h'
  else if (/^w-/.test(base)) g = 'w'
  else if (/^px-/.test(base)) g = 'px'
  else if (/^py-/.test(base)) g = 'py'
  else if (/^p-/.test(base)) g = 'p'
  else if (/^text-/.test(base)) {
    // text-[11px] / text-[0.75rem] (length, starts with a digit) is a size;
    // text-[#...] / text-white / text-zinc-100 is a colour.
    g = /^text-\[[\d.]/.test(base) || /^text-(xs|sm|base|lg|xl|2xl|3xl|4xl|5xl|6xl|7xl|8xl|9xl)$/.test(base)
      ? 'text-size'
      : 'text-color'
  } else if (/^bg-/.test(base)) g = 'bg'
  else if (/^rounded/.test(base)) g = 'rounded-sm'
  else if (/^shadow/.test(base)) g = 'shadow-sm'
  else if (/^opacity-/.test(base)) g = 'opacity'
  return g ? `${prefix}::${g}` : null
}

export function cn(...inputs: ClassValue[]): string {
  const flat = inputs
    .filter(Boolean)
    .join(' ')
    .split(/\s+/)
    .filter(Boolean)
  const last = new Map<string, number>()
  flat.forEach((c, i) => {
    const g = groupOf(c)
    if (g) last.set(g, i)
  })
  return flat
    .filter((c, i) => {
      const g = groupOf(c)
      return !g || last.get(g) === i
    })
    .join(' ')
}
