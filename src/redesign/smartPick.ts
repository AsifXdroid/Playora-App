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

export function isHindi(release: Release): boolean {
  const hay = `${release.language ?? ''} ${release.filename}`.toLowerCase()
  return hay.includes('hindi') || hay.includes('hin ') || hay.includes('[hin]')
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
}

export function scoreRelease(release: Release, opts: ScoreOptions = {}): number {
  let score = 0
  const torrent = isTorrentRelease(release)

  // Language: Hindi auto-preferred (settled), then user's chosen language.
  if (isHindi(release)) score += 40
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

  // Size: 2–5 GB comfort range scores best; huge files sink.
  const size = release.size_bytes
  if (size && size > 0) {
    const gb = size / GB
    if (gb >= 1.5 && gb <= 5) score += 22
    else if (gb > 5 && gb <= 8) score += 10
    else if (gb > 8) score -= Math.min(24, (gb - 8) * 3)
    else if (gb < 0.4) score -= 6 // likely a preview / bad encode
  }

  // Torrent health.
  if (torrent) {
    const seeders = release.seeders ?? 0
    if (seeders >= 100) score += 18
    else if (seeders >= 30) score += 12
    else if (seeders >= 10) score += 6
    else if (seeders > 0) score += 2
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
    .sort((a, b) => b.score - a.score)
  if (ranked.length > 0) ranked[0].isBest = true
  return ranked
}

export function bestRelease(releases: Release[], opts: ScoreOptions = {}): Release | null {
  return rankReleases(releases, opts)[0]?.release ?? null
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
