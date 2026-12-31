// Quality ladder foundation (adaptive-quality phase 1, 2026-12-31).
//
// One ladder per strict language tier (Hindi > English > Original,
// never crossed for quality). Rungs are ordered by bitrate
// (size-per-hour), NOT by resolution label alone: Auto climbs
// gradually — a 700 MB 1080p episode steps to the next bitrate
// (same quality, larger copy, or the next quality), never jumps
// straight to the biggest file (user, 2026-12-31). Efficient
// copies are the first rung of their quality. Torrentio stays a
// later option: direct copies sort before torrents at near-equal
// bitrate, dead torrents never enter the ladder. Manual pick is
// untouched — this module only orders; callers decide.
//
// Measurement note: climb suitability is counted later from
// telemetry (stalls/switches); nothing here auto-switches yet.

import type { Release } from '../api/moviebox'
import {
  gbPerHourOf,
  isCamRelease,
  isJunkRelease,
  isTorrentRelease,
  preferredLanguageLabel,
  qualityRank,
  withoutPreviews,
  type ScoreOptions,
} from './smartPick'
import { releaseBestUrl } from './types'

export type LanguageLabel = 'Hindi' | 'English' | 'Original'

export interface LadderRung {
  release: Release
  language: LanguageLabel
  /** Claimed quality label, e.g. "1080p"; null = unknown/Auto. */
  quality: string | null
  qualityRank: number
  /** GB per hour of runtime; 0 = size unknown. */
  gbPerHour: number
  torrent: boolean
  cam: boolean
}

export interface QualityLadder {
  language: LanguageLabel
  /** Ascending bitrate: climb order. */
  rungs: LadderRung[]
}

/** Build ladders per language tier present in the pool, Hindi
 *  first. Junk/previews/dead torrents excluded; near-duplicate
 *  bitrates (within 12%) at the same quality keep the direct /
 *  non-CAM / healthier copy only. */
export function buildQualityLadders(
  releases: Release[],
  opts: ScoreOptions = {},
): QualityLadder[] {
  const pool = withoutPreviews(releases).filter(
    (r) =>
      !isJunkRelease(r, opts) &&
      Boolean(releaseBestUrl(r)?.trim()) &&
      !(isTorrentRelease(r) && (r.seeders ?? 0) <= 0),
  )
  const byLang = new Map<LanguageLabel, LadderRung[]>()
  for (const release of pool) {
    const language = preferredLanguageLabel(release, opts.title)
    const rung: LadderRung = {
      release,
      language,
      quality: release.quality,
      qualityRank: qualityRank(release.quality),
      gbPerHour: gbPerHourOf(release, opts),
      torrent: isTorrentRelease(release),
      cam: isCamRelease(release),
    }
    const list = byLang.get(language) ?? []
    list.push(rung)
    byLang.set(language, list)
  }
  const order: LanguageLabel[] = ['Hindi', 'English', 'Original']
  return order
    .filter((language) => byLang.has(language))
    .map((language) => ({
      language,
      rungs: dedupeRungs(byLang.get(language) ?? []),
    }))
}

function rungPreference(a: LadderRung, b: LadderRung): number {
  // Direct before torrent (Torrentio later), non-CAM before CAM,
  // healthier torrent first, then smaller (efficient) first.
  return (
    Number(a.torrent) - Number(b.torrent) ||
    Number(a.cam) - Number(b.cam) ||
    (b.release.seeders ?? 0) - (a.release.seeders ?? 0) ||
    (a.gbPerHour || Infinity) - (b.gbPerHour || Infinity)
  )
}

function dedupeRungs(rungs: LadderRung[]): LadderRung[] {
  const sorted = [...rungs].sort(
    (a, b) =>
      (a.gbPerHour || Infinity) - (b.gbPerHour || Infinity) ||
      a.qualityRank - b.qualityRank ||
      rungPreference(a, b),
  )
  const kept: LadderRung[] = []
  for (const rung of sorted) {
    const dup = kept.findIndex(
      (k) =>
        k.qualityRank === rung.qualityRank &&
        k.gbPerHour > 0 &&
        rung.gbPerHour > 0 &&
        Math.abs(k.gbPerHour - rung.gbPerHour) / Math.max(k.gbPerHour, rung.gbPerHour) <=
          0.12,
    )
    if (dup === -1) kept.push(rung)
    else if (rungPreference(rung, kept[dup]) < 0) kept[dup] = rung
  }
  // Unknown-size rungs (gbPerHour 0) sort last by quality so the
  // climb never steps onto an unmeasured file before a known one.
  return kept.sort(
    (a, b) =>
      (a.gbPerHour || Infinity) - (b.gbPerHour || Infinity) ||
      a.qualityRank - b.qualityRank,
  )
}

/** Next gradual climb step from the current release: the smallest
 *  rung in the same language whose bitrate is at least 15% above
 *  current (same quality larger copy counts — climb, don't jump).
 *  Null when already at the top or current size is unknown. */
export function nextClimbRung(
  ladder: QualityLadder,
  current: Release,
  opts: ScoreOptions = {},
): LadderRung | null {
  const cur = gbPerHourOf(current, opts)
  if (cur <= 0) return null
  return (
    ladder.rungs.find(
      (r) => r.gbPerHour >= cur * 1.15 && r.release !== current,
    ) ?? null
  )
}

/** Downgrade-rescue step: largest rung in the same language at
 *  most 70% of current bitrate. Null when none / unknown size. */
export function nextDropRung(
  ladder: QualityLadder,
  current: Release,
  opts: ScoreOptions = {},
): LadderRung | null {
  const cur = gbPerHourOf(current, opts)
  if (cur <= 0) return null
  const below = ladder.rungs.filter(
    (r) => r.gbPerHour > 0 && r.gbPerHour <= cur * 0.7 && r.release !== current,
  )
  return below.length > 0 ? below[below.length - 1] : null
}

// --- Network class (user rule, 2026-12-31) ---------------------
// 5G means unlimited data for his audience: treat 5G exactly like
// Wi-Fi, measured speed is the only gate. 4G/unknown cellular
// stays metered. Setting (default on) lets capped-5G users opt
// out. Unknown never blocks playback — it only withholds
// auto-upgrade.

export type NetworkKind = 'wifi' | 'ethernet' | '5g' | '4g' | 'cellular' | 'unknown'
export type NetworkClass = 'unmetered' | 'metered'

export function classifyNetwork(
  kind: NetworkKind,
  treat5gAsUnlimited = true,
): NetworkClass {
  if (kind === 'wifi' || kind === 'ethernet') return 'unmetered'
  if (kind === '5g') return treat5gAsUnlimited ? 'unmetered' : 'metered'
  return 'metered'
}

/** Auto-upgrade (double-stream / bigger file) allowed only on
 *  unmetered class; speed/buffer guards apply on top. */
export function upgradeAllowed(
  kind: NetworkKind,
  treat5gAsUnlimited = true,
): boolean {
  return classifyNetwork(kind, treat5gAsUnlimited) === 'unmetered'
}

