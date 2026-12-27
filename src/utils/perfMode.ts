// Performance tier helper for low-spec Android devices.
// Auto-detects low-RAM / low-core / reduced-motion devices and toggles
// `data-perf="low" | "balanced"` on <html> so CSS can disable expensive
// real-time backdrop-filter blurs on weak GPUs while keeping crisp
// BitChord-style translucent surfaces.

export type PerfModePref = 'auto' | 'low' | 'balanced'

const PERF_MODE_KEY = 'playora.perf_mode_v1'

export function getPerfModePref(): PerfModePref {
  try {
    const raw = window.localStorage.getItem(PERF_MODE_KEY)
    if (raw === 'low' || raw === 'balanced' || raw === 'auto') return raw
  } catch {
    // ignore storage errors
  }
  return 'auto'
}

export function detectLowSpecDevice(): boolean {
  if (typeof window === 'undefined' || typeof navigator === 'undefined') return false
  try {
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)')?.matches) return true
    const nav = navigator as Navigator & { deviceMemory?: number }
    if (typeof nav.deviceMemory === 'number' && nav.deviceMemory <= 4) return true
    if (typeof nav.hardwareConcurrency === 'number' && nav.hardwareConcurrency <= 4) return true
  } catch {
    // ignore
  }
  return false
}

export function resolvePerfTier(pref: PerfModePref = getPerfModePref()): 'low' | 'balanced' {
  if (pref === 'low') return 'low'
  if (pref === 'balanced') return 'balanced'
  return detectLowSpecDevice() ? 'low' : 'balanced'
}

export function applyPerfMode(pref?: PerfModePref): 'low' | 'balanced' {
  const tier = resolvePerfTier(pref)
  if (typeof document !== 'undefined') {
    document.documentElement.setAttribute('data-perf', tier)
  }
  return tier
}

export function setPerfModePref(pref: PerfModePref): 'low' | 'balanced' {
  try {
    window.localStorage.setItem(PERF_MODE_KEY, pref)
  } catch {
    // ignore
  }
  return applyPerfMode(pref)
}
