// Source-pool cache (user, 2026-12-30 16:41): coming back from the
// player re-searched every provider from zero. Now the pool for one
// title+season+episode is kept (memory + persisted), painted
// instantly on detail return / Sources open, and refreshed behind
// (stale-while-revalidate) once it is older than the fresh TTL.
// Expired direct links are not trusted at play time: play_media
// re-resolves release mirrors in the backend, and a failed launch
// falls back through the pool — the cache only avoids re-SEARCHING.

import type { StreamsResponse, SwitchCandidate } from '../api/moviebox'

export interface SourcePoolEntry {
  /** Epoch ms when this pool was fetched. */
  at: number
  streams: StreamsResponse | null
  alternatives: SwitchCandidate[]
  unreachable: string[]
}

/** Fresh: paint cache, no refresh at all. */
export const POOL_FRESH_MS = 10 * 60 * 1000
/** Stale but usable: paint instantly, refresh behind. Older: drop. */
export const POOL_STALE_MS = 7 * 24 * 60 * 60 * 1000
const MAX_ENTRIES = 40
const STORAGE_KEY = 'playora-source-pool-v1'

const memory = new Map<string, SourcePoolEntry>()
let hydrated = false

export function poolHasReleases(entry: SourcePoolEntry | null | undefined): boolean {
  if (!entry) return false
  if ((entry.streams?.releases.length ?? 0) > 0) return true
  return entry.alternatives.some((a) => a.releases.length > 0)
}

function prune(now: number) {
  for (const [key, entry] of memory) {
    if (now - entry.at > POOL_STALE_MS || !poolHasReleases(entry)) memory.delete(key)
  }
  if (memory.size <= MAX_ENTRIES) return
  const oldest = [...memory.entries()].sort((a, b) => a[1].at - b[1].at)
  for (const [key] of oldest.slice(0, memory.size - MAX_ENTRIES)) memory.delete(key)
}

function persist() {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify([...memory.entries()]))
  } catch {
    // Quota: drop half the oldest and retry once; cache is a
    // speed-up, never a correctness requirement.
    try {
      const oldest = [...memory.entries()].sort((a, b) => a[1].at - b[1].at)
      for (const [key] of oldest.slice(0, Math.ceil(oldest.length / 2))) memory.delete(key)
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify([...memory.entries()]))
    } catch {
      // ignore
    }
  }
}

function hydrate() {
  if (hydrated) return
  hydrated = true
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return
    const parsed = JSON.parse(raw) as unknown
    if (!Array.isArray(parsed)) return
    for (const pair of parsed) {
      if (!Array.isArray(pair) || pair.length !== 2) continue
      const [key, entry] = pair as [unknown, SourcePoolEntry]
      if (typeof key !== 'string' || !entry || typeof entry.at !== 'number') continue
      if (!Array.isArray(entry.alternatives)) continue
      memory.set(key, {
        at: entry.at,
        streams: entry.streams ?? null,
        alternatives: entry.alternatives,
        unreachable: Array.isArray(entry.unreachable) ? entry.unreachable : [],
      })
    }
    prune(Date.now())
  } catch {
    // corrupt cache: start clean
  }
}

export function getSourcePool(key: string): SourcePoolEntry | null {
  hydrate()
  const entry = memory.get(key)
  if (!entry) return null
  if (Date.now() - entry.at > POOL_STALE_MS || !poolHasReleases(entry)) {
    memory.delete(key)
    persist()
    return null
  }
  return entry
}

export function isPoolFresh(entry: SourcePoolEntry): boolean {
  return Date.now() - entry.at < POOL_FRESH_MS
}

export function putSourcePool(key: string, entry: SourcePoolEntry) {
  if (!poolHasReleases(entry)) return
  hydrate()
  memory.set(key, entry)
  prune(Date.now())
  persist()
}

/** Merge a partial refresh into the cached pool (per provider), so a
 * background revalidate that only reached some providers never
 * wipes the rest. Providers that answered with releases replace
 * their slice; unreachable ones keep their cached slice. */
export function mergeSourcePool(
  key: string,
  patch: Partial<SourcePoolEntry>,
): SourcePoolEntry | null {
  hydrate()
  const prev = memory.get(key)
  const alternatives = [...(prev?.alternatives ?? [])]
  for (const alt of patch.alternatives ?? []) {
    const i = alternatives.findIndex((a) => a.provider === alt.provider)
    if (alt.releases.length === 0) {
      // Answered-none only removes the slice when the provider was
      // actually reached this round.
      if (i >= 0 && !(patch.unreachable ?? []).includes(alt.provider)) alternatives.splice(i, 1)
      continue
    }
    if (i >= 0) alternatives[i] = alt
    else alternatives.push(alt)
  }
  const entry: SourcePoolEntry = {
    at: patch.at ?? Date.now(),
    streams: patch.streams !== undefined && patch.streams !== null ? patch.streams : prev?.streams ?? null,
    alternatives,
    unreachable: patch.unreachable ?? prev?.unreachable ?? [],
  }
  if (!poolHasReleases(entry)) return prev ?? null
  memory.set(key, entry)
  prune(Date.now())
  persist()
  return entry
}

export function invalidateSourcePool(key?: string) {
  hydrate()
  if (key) memory.delete(key)
  else memory.clear()
  persist()
}
