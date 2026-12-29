// Manual source preference (user, 2026-12-29): when he picks a
// provider/quality/size himself, that choice is his preference — it
// must not revert to Best when the sheet/detail is closed and
// reopened. Best is only the auto pick when he has made no manual
// choice. Two levels, both persisted in localStorage:
//   exact   — per title+season+episode, the very release he picked
//   general — his last manual pick's shape (provider, quality,
//             language, size cap), applied to other episodes/titles
//             only when a close match exists within the size cap.
// Tapping the pinned Best row, or "Use Best", clears back to auto.

import type { ProviderKind, Release } from '../api/moviebox'
import { isHindi, qualityRank, withoutPreviews } from './smartPick'

export interface SourcePref {
  provider: ProviderKind
  filename: string
  quality: string | null
  language: string | null
  sizeBytes: number | null
  hindi: boolean
}

export interface SourcePrefs {
  exact: Record<string, SourcePref>
  general: SourcePref | null
}

const STORAGE_KEY = 'playora-source-pref-v1'
const MAX_EXACT = 60
const GB = 1024 * 1024 * 1024

export function sourcePrefKey(itemId: string, season: number, episode: number): string {
  return `${itemId}:${season}:${episode}`
}

export function prefOfRelease(rel: Release): SourcePref {
  return {
    provider: rel.provider,
    filename: rel.filename,
    quality: rel.quality ?? null,
    language: rel.language ?? null,
    sizeBytes: rel.size_bytes ?? null,
    hindi: isHindi(rel),
  }
}

function isPref(v: unknown): v is SourcePref {
  if (!v || typeof v !== 'object') return false
  const p = v as SourcePref
  return typeof p.provider === 'string' && typeof p.filename === 'string'
}

export function loadSourcePrefs(): SourcePrefs {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return { exact: {}, general: null }
    const parsed = JSON.parse(raw) as Partial<SourcePrefs>
    const exact: Record<string, SourcePref> = {}
    if (parsed.exact && typeof parsed.exact === 'object') {
      for (const [k, v] of Object.entries(parsed.exact)) {
        if (isPref(v)) exact[k] = v
      }
    }
    return { exact, general: isPref(parsed.general) ? parsed.general : null }
  } catch {
    return { exact: {}, general: null }
  }
}

export function saveSourcePrefs(prefs: SourcePrefs): void {
  try {
    const keys = Object.keys(prefs.exact)
    const exact =
      keys.length <= MAX_EXACT
        ? prefs.exact
        : Object.fromEntries(keys.slice(keys.length - MAX_EXACT).map((k) => [k, prefs.exact[k]]))
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify({ exact, general: prefs.general }))
  } catch {
    // ignore quota errors — preference just won't persist
  }
}

/** The exact release he picked for this title/episode, if still offered. */
export function matchExactPref(pool: Release[], pref: SourcePref | null | undefined): Release | null {
  if (!pref) return null
  const clean = withoutPreviews(pool)
  return (
    clean.find((r) => r.provider === pref.provider && r.filename === pref.filename) ??
    clean.find(
      (r) =>
        r.provider === pref.provider &&
        qualityRank(r.quality) === qualityRank(pref.quality) &&
        pref.sizeBytes !== null &&
        r.size_bytes === pref.sizeBytes,
    ) ??
    null
  )
}

/**
 * Closest release to his usual manual pick: same provider, same
 * quality, Hindi kept if his pick had it, and never much bigger than
 * what he chose (he picked 1.7 GB over 4.3 GB on mobile data — a
 * general preference must not hand him a huge file again).
 */
export function matchGeneralPref(
  pool: Release[],
  pref: SourcePref | null | undefined,
): Release | null {
  if (!pref || !pref.sizeBytes) return null
  const cap = Math.max(pref.sizeBytes * 1.25, pref.sizeBytes + 0.3 * GB)
  const candidates = withoutPreviews(pool).filter(
    (r) =>
      r.provider === pref.provider &&
      qualityRank(r.quality) === qualityRank(pref.quality) &&
      qualityRank(pref.quality) > 0 &&
      (!pref.hindi || isHindi(r)) &&
      r.size_bytes !== null &&
      r.size_bytes !== undefined &&
      r.size_bytes > 0 &&
      r.size_bytes <= cap &&
      // A dead torrent is never his preference.
      !(typeof r.seeders === 'number' && r.seeders === 0),
  )
  if (candidates.length === 0) return null
  return candidates.sort(
    (a, b) =>
      Math.abs((a.size_bytes ?? 0) - (pref.sizeBytes ?? 0)) -
      Math.abs((b.size_bytes ?? 0) - (pref.sizeBytes ?? 0)),
  )[0]
}

export interface PreferredSource {
  release: Release
  kind: 'exact' | 'general'
}

/** His manual preference for this title/episode, or null (= use Best). */
export function preferredSource(
  pool: Release[],
  prefs: SourcePrefs,
  itemId: string,
  season: number,
  episode: number,
): PreferredSource | null {
  const exact = matchExactPref(pool, prefs.exact[sourcePrefKey(itemId, season, episode)])
  if (exact) return { release: exact, kind: 'exact' }
  const general = matchGeneralPref(pool, prefs.general)
  if (general) return { release: general, kind: 'general' }
  return null
}
