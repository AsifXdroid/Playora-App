// Smart source picker — one Best score across every provider's releases,
// so the user never has to compare a raw torrent list himself.
// Ranking: Hindi audio first, quality, size inside his 2–5 GB comfort
// range, seeders for torrents, captions known. Direct (non-magnet)
// releases outrank torrents for downloads; for Play a healthy torrent
// can still win when it is clearly better.

import type { Release } from '../api/moviebox'
import { isMagnetUrl, releaseBestUrl } from './types'

const GB = 1024 * 1024 * 1024

export function qualityRank(quality: string | null | undefined): number {
  const q = (quality ?? '').toLowerCase()
  if (q.includes('2160') || q.includes('4k')) return 4
  if (q.includes('1080')) return 3
  if (q.includes('720')) return 2
  if (q.includes('480') || q.includes('360')) return 1
  return 0
}

function languageTokens(release: Release): Set<string> {
  return new Set(
    `${release.language ?? ''} ${release.filename}`
      .toLowerCase()
      .split(/[^a-z]+/)
      .filter(Boolean),
  )
}

/** Hindi only when actually named — "Multi/Dual Audio" claims name
 *  no language and must never imply Hindi (user, 2026-12-30). */
export function isHindi(release: Release): boolean {
  const t = languageTokens(release)
  return t.has('hindi') || t.has('hin')
}

export function isEnglish(release: Release): boolean {
  const t = languageTokens(release)
  return t.has('english') || t.has('eng')
}

/** The one language shown for a release (user rule, 2026-12-30):
 *  Hindi if present, else English, else original audio. Multi/dual
 *  labels are never shown. */
export function preferredLanguageLabel(release: Release): 'Hindi' | 'English' | 'Original' {
  if (isHindi(release)) return 'Hindi'
  if (isEnglish(release)) return 'English'
  return 'Original'
}

/** Language preference tier: Hindi > English > original. A dead
 *  torrent (0 seeders) sinks below every playable tier — a Hindi
 *  label on a dead torrent must not become Best. */
export function languageTier(release: Release): number {
  const tier = isHindi(release) ? 0 : isEnglish(release) ? 1 : 2
  const deadTorrent = isTorrentRelease(release) && (release.seeders ?? 0) <= 0
  return deadTorrent ? tier + 3 : tier
}

/** MovieBox 15-min preview: tagged [Preview] in filename/label, or /preview/ URL.
 *  Previews are never shown and never picked (user, 2026-12-28). */
export function isPreviewRelease(release: Release): boolean {
  if (/\[preview\]/i.test(release.filename)) return true
  return release.mirrors.some(
    (m) => /\[preview\]/i.test(m.label) || m.resolver_url.toLowerCase().includes('/preview/'),
  )
}

export function withoutPreviews(releases: Release[]): Release[] {
  return releases.filter((r) => !isPreviewRelease(r))
}

export function isTorrentRelease(release: Release): boolean {
  return isMagnetUrl(releaseBestUrl(release))
}

/** Streaming-manifest URL (HLS/DASH): plays fine, cannot be saved as a
 *  file — picking one as a download fails instantly on Android. */
function isStreamingManifestUrl(url: string, label = ''): boolean {
  const u = url.trim().toLowerCase()
  if (u.startsWith('magnet:')) return false
  const path = u.split(/[?#]/)[0]
  if (path.endsWith('.m3u8') || path.endsWith('.mpd')) return true
  if (/\/(hls|dash)\//.test(path) || path.includes('manifest.mpd')) return true
  return /\b(hls|dash)\b/.test(label.toLowerCase())
}

/**
 * Can this release be downloaded as a file? The backend starts from the
 * first mirror, so a release whose primary mirror (or filename) is an
 * HLS/DASH manifest is not downloadable, whatever its other mirrors say.
 */
export function isDownloadableRelease(release: Release): boolean {
  if (isPreviewRelease(release)) return false
  const name = release.filename.trim().toLowerCase()
  if (name.endsWith('.m3u8') || name.endsWith('.mpd')) return false
  const primary = release.mirrors[0]
  if (!primary) return false
  return !isStreamingManifestUrl(primary.resolver_url, primary.label)
}

export interface ScoreOptions {
  /** Download picks: torrents sink unless the user explicitly chose one. */
  forDownload?: boolean
  preferredQuality?: string | null
  preferredLanguage?: string | null
  hasCaptions?: boolean
  /** Runtime of the title/episode; size reasonableness is per hour. */
  runtimeMinutes?: number | null
  /** Episode (vs movie) — runtime default when metadata has none. */
  isEpisode?: boolean
}

/** Parse metadata duration strings ("1h 32m", "23m", "92 min", "1:32:00"). */
export function parseRuntimeMinutes(duration: string | null | undefined): number | null {
  if (!duration) return null
  const d = duration.trim().toLowerCase()
  const colon = d.match(/^(\d+):(\d{2})(?::(\d{2}))?$/)
  if (colon) {
    return colon[3]
      ? Number(colon[1]) * 60 + Number(colon[2])
      : Number(colon[1])
  }
  const h = d.match(/(\d+(?:\.\d+)?)\s*h/)
  const m = d.match(/(\d+)\s*m/)
  if (h || m) return (h ? Number(h[1]) * 60 : 0) + (m ? Number(m[1]) : 0)
  const bare = d.match(/^(\d+)$/)
  return bare ? Number(bare[1]) : null
}

export function runtimeScoreOpts(
  duration: string | null | undefined,
  isEpisode: boolean,
): Pick<ScoreOptions, 'runtimeMinutes' | 'isEpisode'> {
  return { runtimeMinutes: parseRuntimeMinutes(duration), isEpisode }
}

export function scoreRelease(release: Release, opts: ScoreOptions = {}): number {
  let score = 0
  const torrent = isTorrentRelease(release)

  // Language order Hindi > English > original (user, 2026-12-30)
  // is enforced as a tier in rankReleases; bonuses keep the same
  // order inside fallback scoring.
  if (isHindi(release)) score += 40
  else if (isEnglish(release)) score += 15
  else if (
    opts.preferredLanguage &&
    (release.language ?? '').toLowerCase().includes(opts.preferredLanguage.toLowerCase())
  ) {
    score += 25
  }

  // Quality: 1080p is the sweet spot; 4K only slightly ahead (size cost).
  const q = qualityRank(release.quality)
  score += [0, 8, 20, 34, 38][q]
  if (opts.preferredQuality && qualityRank(opts.preferredQuality) === q && q > 0) {
    score += 12
  }

  // Size per hour (A, user 2026-12-29): comfort 0.8–2.6 GB/h — a
  // 23-min episode is happy at 0.3–1.0 GB, a 2-hour movie at
  // 1.6–5.2 GB. Oversized is penalised, never hidden: if it is the
  // only option it is still Best. Unknown runtime: episode 25m,
  // movie 2h defaults.
  const size = release.size_bytes
  if (size && size > 0) {
    const minutes =
      opts.runtimeMinutes && opts.runtimeMinutes > 0
        ? opts.runtimeMinutes
        : opts.isEpisode
          ? 25
          : 120
    const gbPerHour = size / GB / (minutes / 60)
    if (gbPerHour >= 0.8 && gbPerHour <= 2.6) score += 22
    else if (gbPerHour >= 0.5 && gbPerHour < 0.8) score += 14
    else if (gbPerHour > 2.6 && gbPerHour <= 4) score += 10
    else if (gbPerHour > 4 && gbPerHour <= 6) score += 0
    else if (gbPerHour > 6) score -= Math.min(40, (gbPerHour - 6) * 8)
    else if (gbPerHour < 0.35) score -= 6 // likely a preview / bad encode
    else score += 4
  }

  // Torrent health.
  if (torrent) {
    // Smooth seeder scale (B, user 2026-12-29): few-seeder reasonable
    // files are no longer buried by a cliff.
    const seeders = release.seeders ?? 0
    if (seeders >= 100) score += 18
    else if (seeders >= 30) score += 14
    else if (seeders >= 10) score += 10
    else if (seeders >= 5) score += 7
    else if (seeders > 0) score += 4
    else score -= 14 // dead torrent — never the smart pick
    if (opts.forDownload) score -= 45 // direct files win downloads
  } else {
    score += 6 // direct stream: starts instantly
  }

  if (opts.hasCaptions) score += 3
  return score
}

export interface RankedRelease {
  release: Release
  score: number
  isBest: boolean
  torrent: boolean
}

export function rankReleases(releases: Release[], opts: ScoreOptions = {}): RankedRelease[] {
  // Downloads: HLS/DASH manifests are excluded entirely — never Best,
  // never listed — on every platform. Play ranking keeps them.
  const pool = opts.forDownload
    ? withoutPreviews(releases).filter(isDownloadableRelease)
    : withoutPreviews(releases)
  const ranked = pool
    .map((release) => ({
      release,
      score: scoreRelease(release, opts),
      isBest: false,
      torrent: isTorrentRelease(release),
    }))
    .sort((a, b) => languageTier(a.release) - languageTier(b.release) || b.score - a.score)
  if (ranked.length > 0) ranked[0].isBest = true
  return ranked
}

export function bestRelease(releases: Release[], opts: ScoreOptions = {}): Release | null {
  return rankReleases(releases, opts)[0]?.release ?? null
}

/**
 * Fallback order after a source fails (user, 2026-12-30): same
 * provider first inside each language tier (fresh mirror / another
 * copy from the provider he picked), then Hindi > English >
 * original — never silently drop from Hindi to a Japanese torrent
 * while a Hindi copy exists. Backend already re-probes every
 * mirror of the failed release before this chain runs.
 */
export function fallbackCandidates(
  releases: Release[],
  failed: Release,
  opts: ScoreOptions = {},
): RankedRelease[] {
  return rankReleases(releases, opts).sort(
    (a, b) =>
      languageTier(a.release) - languageTier(b.release) ||
      Number(b.release.provider === failed.provider) -
        Number(a.release.provider === failed.provider) ||
      b.score - a.score,
  )
}

/** Plain-language reason a download failed, from the backend status. */
export function plainDownloadReason(status: string): string {
  const raw = status.replace(/^failed:?\s*/i, '').trim()
  const low = raw.toLowerCase()
  if (!raw || low === 'failed') return 'Download failed. Try again.'
  if (low.includes('404') || low.includes('not found') || low.includes('expired')) {
    return 'Link expired. Retry to get a fresh link.'
  }
  if (low.includes('403') || low.includes('429')) return 'Source is busy or blocked. Try again in a bit.'
  if (low.includes('network') || low.includes('connect') || low.includes('timeout') || low.includes('timed out')) {
    return 'No connection while downloading. Check internet and retry.'
  }
  if (low.includes('dash') || low.includes('hls')) return 'This source cannot be downloaded. Pick another source.'
  if (low.includes('space') || low.includes('storage')) return 'Not enough storage on the device.'
  return raw.length > 110 ? `${raw.slice(0, 110)}…` : raw
}
