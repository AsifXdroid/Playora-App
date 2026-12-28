// BitChord-style dynamic artwork-driven accent color extraction.
// Samples a poster once on a tiny 16×16 offscreen canvas (sub-millisecond)
// and caches the RGB tuple so detail backdrops tint smoothly with ZERO
// live blur or per-frame GPU cost.

const FALLBACK_PALETTE: [number, number, number][] = [
  [124, 132, 236], // indigo
  [56, 189, 248],  // sky
  [245, 158, 11],  // amber
  [251, 113, 133], // rose
  [167, 139, 250], // violet
  [226, 232, 240], // pale slate (white family, no green accent)
]

const TINT_CACHE_MAX = 120
const tintCache = new Map<string, string>()

function fallbackRgb(seed: string): string {
  let hash = 0
  for (let i = 0; i < seed.length; i++) {
    hash = (hash * 31 + seed.charCodeAt(i)) | 0
  }
  const [r, g, b] = FALLBACK_PALETTE[Math.abs(hash) % FALLBACK_PALETTE.length]
  return `${r}, ${g}, ${b}`
}

function cacheTint(key: string, rgb: string) {
  if (tintCache.size >= TINT_CACHE_MAX) {
    const first = tintCache.keys().next().value
    if (first !== undefined) tintCache.delete(first)
  }
  tintCache.set(key, rgb)
}

export function getCachedPosterTint(posterUrl: string | null | undefined, fallbackSeed: string): string {
  if (posterUrl && tintCache.has(posterUrl)) {
    return tintCache.get(posterUrl)!
  }
  return fallbackRgb(fallbackSeed)
}

export function extractPosterTint(
  posterUrl: string | null | undefined,
  fallbackSeed: string,
): Promise<string> {
  if (!posterUrl) {
    return Promise.resolve(fallbackRgb(fallbackSeed))
  }
  const hit = tintCache.get(posterUrl)
  if (hit) return Promise.resolve(hit)

  return new Promise((resolve) => {
    const img = new Image()
    img.crossOrigin = 'anonymous'
    img.decoding = 'async'
    const done = (rgb: string) => {
      cacheTint(posterUrl, rgb)
      resolve(rgb)
    }
    img.onerror = () => done(fallbackRgb(fallbackSeed))
    img.onload = () => {
      try {
        const size = 16
        const canvas = document.createElement('canvas')
        canvas.width = size
        canvas.height = size
        const ctx = canvas.getContext('2d', { willReadFrequently: true })
        if (!ctx) return done(fallbackRgb(fallbackSeed))
        ctx.drawImage(img, 0, 0, size, size)
        const data = ctx.getImageData(0, 0, size, size).data
        let rSum = 0
        let gSum = 0
        let bSum = 0
        let weightSum = 0
        for (let i = 0; i < data.length; i += 4) {
          const r = data[i]
          const g = data[i + 1]
          const b = data[i + 2]
          const a = data[i + 3]
          if (a < 180) continue
          const max = Math.max(r, g, b)
          const min = Math.min(r, g, b)
          const sat = max === 0 ? 0 : (max - min) / max
          const lum = (r + g + b) / 3
          // Skip near-black / near-white pixels; prefer vibrant mid-tones.
          if (lum < 28 || lum > 235) continue
          const w = 0.25 + sat * 1.5
          rSum += r * w
          gSum += g * w
          bSum += b * w
          weightSum += w
        }
        if (weightSum < 1) return done(fallbackRgb(fallbackSeed))
        // Gently clamp brightness so tint always reads richly on dark surfaces.
        let r = Math.round(rSum / weightSum)
        let g = Math.round(gSum / weightSum)
        let b = Math.round(bSum / weightSum)
        const peak = Math.max(r, g, b, 1)
        if (peak < 130) {
          const boost = 130 / peak
          r = Math.min(255, Math.round(r * boost))
          g = Math.min(255, Math.round(g * boost))
          b = Math.min(255, Math.round(b * boost))
        }
        done(`${r}, ${g}, ${b}`)
      } catch {
        // CORS-tainted canvas falls back cleanly to deterministic palette.
        done(fallbackRgb(fallbackSeed))
      }
    }
    img.src = posterUrl
  })
}
