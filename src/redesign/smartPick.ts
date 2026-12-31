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
  const toks = new Set(rawTokens(quality ?? ''))
  const has = (t: string) => toks.has(t)
  if (has('4320p') || has('4320') || has('2160p') || has('2160')) return 4
  if (has('1440p') || has('1440') || has('1080p') || has('1080')) return 3
  if (has('720p') || has('720')) return 2
  if (has('576p') || has('576') || has('480p') || has('480') || has('360p') || has('360')) return 1
  if (has('4k') || has('uhd')) return 4
  return 0
}

/** CAM/HDTC/TS theatre capture: same resolution label, far worse
 *  picture. Token-boundary only ("Camp" / "Wednesday" never match). */
export function isCamRelease(release: Release): boolean {
  const baseName = release.filename.replace(/\.(mkv|mp4|avi|mov|webm|m3u8|mpd|ts)$/i, '')
  const toks = new Set(rawTokens(`${baseName} ${release.quality ?? ''}`))
  return [
    'cam', 'hdcam', 'camrip', 'hdcamrip', 'hdtc', 'hdts',
    'telesync', 'telecine', 'ts', 'tc', 'dvdscr', 'screener', 'scr', 'prehd', 'predvd',
  ].some((t) => toks.has(t)) &&
    !toks.has('web') && !toks.has('webdl') && !toks.has('bluray')
}

/** Size per hour of runtime; 0 when size unknown. */
export function gbPerHourOf(release: Release, opts: ScoreOptions = {}): number {
  const size = release.size_bytes ?? 0
  if (!size) return 0
  const minutes =
    opts.runtimeMinutes && opts.runtimeMinutes > 0 ? opts.runtimeMinutes : opts.isEpisode ? 25 : 120
  return size / GB / (minutes / 60)
}

/** Efficient copy (user, 2026-12-31): a 700 MB 1080p episode is
 *  good — same quality+language, smaller sane size wins. Sane =
 *  at/above the junk floor for the claimed quality; below it the
 *  file is likely a preview/bad encode, not efficiency. */
export function isEfficientCopy(release: Release, opts: ScoreOptions = {}): boolean {
  const g = gbPerHourOf(release, opts)
  return g >= 0.4 && g <= 1.9 && qualityRank(release.quality) >= 2 && !isCamRelease(release)
}

// --- Audio-language signals (phase 1) -------------------------------
// Backend `language` is authoritative when it names a language (or
// Original): the filename is never re-parsed over it, so a title
// word cannot invent Hindi/English and a real backend Hindi cannot
// be lost. Filename fallback only when backend said nothing/vague
// (multi/dual name no language): subtitle phrases are scrubbed
// ("ENG SUB" is not English audio), title words are subtracted
// (known title sequence + title-region guard + known bigrams:
// Hindi Medium / Johnny English / English Vinglish), [HI] and
// Hinglish count as Hindi, JAP as Japanese. Bare flag emoji do
// NOT count here — addons only, where the backend already stamped
// the label. Hindi > English > Original, strict; no multi/dual
// labels ever.

const SUB_WORDS = new Set(['sub', 'subs', 'subtitle', 'subtitles', 'subbed', 'subtitled'])
const LANG_TOKENS = new Set([
  'hindi', 'hin', 'hinglish', 'english', 'eng', 'tamil', 'tam', 'telugu', 'tel',
  'kannada', 'kan', 'malayalam', 'mal', 'bengali', 'bangla', 'marathi',
  'punjabi', 'pun', 'gujarati', 'guj', 'urdu', 'urd', 'japanese', 'jap', 'jpn',
  'korean', 'kor', 'chinese', 'mandarin', 'cantonese', 'spanish', 'french',
  'german', 'italian', 'portuguese', 'russian', 'arabic', 'turkish', 'thai',
  'indonesian', 'vietnamese', 'polish', 'dutch', 'swedish', 'danish',
  'norwegian', 'finnish',
])
const TITLE_BIGRAMS: [string, string][] = [
  ['hindi', 'medium'],
  ['johnny', 'english'],
  ['english', 'vinglish'],
]

function rawTokens(text: string): string[] {
  return text.toLowerCase().split(/[^a-z0-9]+/).filter(Boolean)
}

/** Tokens with subtitle-language phrases and title bigrams removed. */
function scrubbedTokens(text: string): string[] {
  const positioned = [...text.toLowerCase().matchAll(/[a-z0-9]+/g)].map((m) => ({
    tok: m[0],
    at: m.index ?? 0,
  }))
  const toks = positioned.map((p) => p.tok)
  const drop = new Set<number>()
  toks.forEach((t, i) => {
    if (
      (t.endsWith('sub') && t.length > 3 && LANG_TOKENS.has(t.slice(0, -3))) ||
      (t.startsWith('sub') && t.length > 3 && LANG_TOKENS.has(t.slice(3)))
    ) {
      drop.add(i)
      return
    }
    if (SUB_WORDS.has(t)) {
      drop.add(i)
      if (i > 0 && (LANG_TOKENS.has(toks[i - 1]) || toks[i - 1] === 'hi')) drop.add(i - 1)
      // "Subtitles: English" / leading "[SUB] ENG": the following
      // language is the subtitle language. "English Sub Hindi Dub"
      // keeps Hindi — no colon, not leading.
      const between =
        i + 1 < toks.length
          ? text.slice(positioned[i].at + t.length, positioned[i + 1].at)
          : ''
      if (
        i + 1 < toks.length &&
        (LANG_TOKENS.has(toks[i + 1]) || toks[i + 1] === 'hi') &&
        (i === 0 || /[:=]/.test(between))
      ) {
        drop.add(i + 1)
      }
    }
  })
  for (const [a, b] of TITLE_BIGRAMS) {
    for (let i = 0; i + 1 < toks.length; i++) {
      if (toks[i] === a && toks[i + 1] === b) {
        drop.add(LANG_TOKENS.has(a) ? i : i + 1)
      }
    }
  }
  return toks.filter((_, i) => !drop.has(i))
}

function bracketHi(text: string): boolean {
  return /\[(hi)\]|\(hi\)|\{hi\}/i.test(text)
}

function tokensToLangSet(toks: string[], bracketedHi: boolean): Set<string> {
  const set = new Set(toks)
  if (bracketedHi && set.has('hi')) set.add('hindi')
  // "hi DUB" tag shape.
  for (let i = 0; i + 1 < toks.length; i++) {
    if (toks[i] === 'hi' && ['dub', 'dubbed', 'audio'].includes(toks[i + 1])) {
      set.add('hindi')
    }
  }
  if (set.has('hinglish') || set.has('hin')) set.add('hindi')
  if (set.has('eng')) set.add('english')
  if (set.has('jap') || set.has('jpn')) set.add('japanese')
  return set
}

/** Authoritative backend language set, or null when the backend
 *  said nothing / only a vague multi/dual claim. */
function backendLanguageSet(release: Release): Set<string> | null {
  const raw = (release.language ?? '').trim()
  if (!raw) return null
  const set = tokensToLangSet(scrubbedTokens(raw), bracketHi(raw))
  const named = [...set].some((t) => LANG_TOKENS.has(t))
  if (named || set.has('original') || set.has('orig')) return set
  return null
}

const MARKER_TOKENS = new Set([
  '480p', '720p', '1080p', '2160p', '4k', 'uhd', 'web', 'webdl', 'bluray',
  'brrip', 'hdrip', 'hdtc', 'cam', 'hevc', 'x264', 'x265', 'h264', 'h265',
  'season', 'episode', 'complete', 'nf', 'amzn', 'dsnp', 'hmax',
])

function isMarker(tok: string): boolean {
  return (
    MARKER_TOKENS.has(tok) ||
    /^s\d{1,2}e\d{1,3}$/.test(tok) ||
    /^s\d{1,2}$/.test(tok) ||
    /^(19|20)\d{2}$/.test(tok)
  )
}

/** Filename language set with title words subtracted. */
function filenameLanguageSet(release: Release, title?: string | null): Set<string> {
  let toks = scrubbedTokens(release.filename)
  // Subtract the known title sequence once: "Hindi Medium 2017
  // Hindi Dub" keeps only the tag Hindi.
  if (title) {
    const titleToks = rawTokens(title)
    if (titleToks.length > 0 && titleToks.length <= toks.length) {
      outer: for (let i = 0; i + titleToks.length <= toks.length; i++) {
        for (let j = 0; j < titleToks.length; j++) {
          if (toks[i + j] !== titleToks[j]) continue outer
        }
        toks = [...toks.slice(0, i), ...toks.slice(i + titleToks.length)]
        break
      }
    }
  }
  // Title-region guard: a language word before the first release
  // marker, followed by another title word, is part of the title
  // ("The English Patient 1996"), not audio. A language word right
  // before a marker or a dub/audio tag is a tag ("Movie Hindi
  // 1080p", "Hindi Dubbed …") and stays.
  const firstMarker = toks.findIndex(isMarker)
  const bracketed = new Set(
    [...release.filename.matchAll(/[[({]([^\])}]*)[\])}]/g)].flatMap((m) =>
      rawTokens(m[1]),
    ),
  )
  const kept = toks.filter((tok, i) => {
    if (!LANG_TOKENS.has(tok) || bracketed.has(tok)) return true
    if (firstMarker !== -1 && i > firstMarker) return true
    const next = toks[i + 1]
    if (!next || isMarker(next)) return true
    if (['dub', 'dubbed', 'audio'].includes(next)) return true
    if (LANG_TOKENS.has(next)) return true
    // Followed by a plain title word inside the title region.
    return firstMarker === -1 ? i === toks.length - 1 : false
  })
  return tokensToLangSet(kept, bracketHi(release.filename))
}

function languageSet(release: Release, title?: string | null): Set<string> {
  return backendLanguageSet(release) ?? filenameLanguageSet(release, title)
}

/** Hindi only when actually named — "Multi/Dual Audio" claims name
 *  no language and must never imply Hindi (user, 2026-12-30). */
export function isHindi(release: Release, title?: string | null): boolean {
  return languageSet(release, title).has('hindi')
}

export function isEnglish(release: Release, title?: string | null): boolean {
  return languageSet(release, title).has('english')
}

/** The one language shown for a release (user rule, 2026-12-30):
 *  Hindi if present, else English, else original audio. Multi/dual
 *  labels are never shown. */
export function preferredLanguageLabel(
  release: Release,
  title?: string | null,
  preferredLanguage?: string | null,
): 'Hindi' | 'English' | 'Original' {
  const prefEn = /^(en|english)$/i.test((preferredLanguage ?? '').trim())
  if (prefEn && isEnglish(release, title)) return 'English'
  if (isHindi(release, title)) return 'Hindi'
  if (isEnglish(release, title)) return 'English'
  return 'Original'
}

/** All audio languages present, preferred first — dropdown chips.
 *  Never a multi/dual label. */
export function audioLanguages(
  release: Release,
  title?: string | null,
  preferredLanguage?: string | null,
): Array<'Hindi' | 'English' | 'Original'> {
  const langs: Array<'Hindi' | 'English'> = []
  if (isHindi(release, title)) langs.push('Hindi')
  if (isEnglish(release, title)) langs.push('English')
  if (langs.length === 0) return ['Original']
  const prefEn = /^(en|english)$/i.test((preferredLanguage ?? '').trim())
  return prefEn ? langs.reverse() : langs
}

/** Conditional Hindi grace for Next/prefetch (phase 6): how long
 *  to wait for pending alternatives before playing what streams
 *  already gave. Best non-Hindi + no manual pick = ~2.5 s, so a
 *  late Hindi provider wins over starting English and switching
 *  language mid-episode (Hindi > English > Original, strict).
 *  Hindi Best already in hand, or the manual pick already
 *  resolved in the pool, = immediate. A manual preference that
 *  has not resolved yet keeps its longer wait — the manual pick
 *  may live in alternatives and manual always wins. Nothing
 *  playable yet = the long wait. Late alternatives still merge
 *  into the pool either way (phase 3). */
export function hindiGraceMs(opts: {
  hasPlayable: boolean
  manualResolved: boolean
  hasManualPreference: boolean
  bestIsHindi: boolean
}): number {
  if (!opts.hasPlayable) return 8000
  if (opts.manualResolved) return 0
  if (opts.hasManualPreference) return 4000
  if (opts.bestIsHindi) return 0
  return 2500
}

/** Language preference tier: default Hindi > English > Original;
 *  when preferredLanguage is English, English > Hindi > Original.
 *  A dead torrent (0 seeders) sinks below every playable tier —
 *  a preferred-language label on a dead torrent must not become Best. */
export function languageTier(
  release: Release,
  title?: string | null,
  preferredLanguage?: string | null,
): number {
  const prefEn = /^(en|english)$/i.test((preferredLanguage ?? '').trim())
  const hindi = isHindi(release, title)
  const english = isEnglish(release, title)
  const tier = prefEn
    ? (english ? 0 : hindi ? 1 : 2)
    : (hindi ? 0 : english ? 1 : 2)
  // Unknown seed count is unverified, not proof of a dead torrent.
  const deadTorrent = isTorrentRelease(release) && release.seeders === 0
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
  /** Clean title, subtracted from filenames before language
   *  matching so title words are never read as audio. */
  title?: string | null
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

  // Language order defaults to Hindi > English > Original; when
  // preferredLanguage is English, English > Hindi > Original.
  const prefEn = /^(en|english)$/i.test((opts.preferredLanguage ?? '').trim())
  if (prefEn) {
    if (isEnglish(release, opts.title)) score += 40
    else if (isHindi(release, opts.title)) score += 15
  } else if (isHindi(release, opts.title)) {
    score += 40
  } else if (isEnglish(release, opts.title)) {
    score += 15
  } else if (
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
  // CAM penalty inside the tier: 720p CAM loses to 480p WEB-DL,
  // 1080p CAM loses to 720p WEB-DL (signal-truth phase 1).
  if (isCamRelease(release)) score -= 35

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
    else if (gbPerHour > 2.6 && gbPerHour <= 3.2) score += 4
    else if (gbPerHour > 3.2 && gbPerHour <= 5) score -= 12
    else if (gbPerHour > 5) score -= Math.min(48, 12 + (gbPerHour - 5) * 8)
    else if (gbPerHour < 0.35) score -= 6 // likely a preview / bad encode
    else score += 4
    // Efficient-copy preference: within sane sizes, smaller at the
    // same quality scores higher (700 MB 1080p episode > 1.5 GB
    // 1080p episode). Gradual, capped, never crosses language tier
    // (tier sort runs first) and never rewards junk-floor files.
    if (gbPerHour >= 0.4 && gbPerHour <= 2.6 && q >= 2) {
      score += Math.round(10 * (1 - (gbPerHour - 0.4) / 2.2))
    }
  }

  // Torrent health.
  if (torrent) {
    // Smooth seeder scale (B, user 2026-12-29): few-seeder reasonable
    // files are no longer buried by a cliff.
    const seeders = release.seeders ?? -1 // unknown != dead
    if (seeders >= 100) score += 18
    else if (seeders >= 30) score += 14
    else if (seeders >= 10) score += 10
    else if (seeders >= 5) score += 4
    else if (seeders > 0) score -= 18 // weak torrent: stalls, never Best over direct
    else if (seeders === 0) score -= 25 // dead torrent
    else score -= 8 // unknown seeders: unverified, not dead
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
  /** 0 = direct (or clearly-better torrent), 1 = healthy torrent,
   *  2 = weak torrent, 3 = dead torrent. Torrentio is a later
   *  option (user, 2026-12-30): near-equal quality/size, the
   *  other source wins — torrent delay/problems. */
  playClass: number
}

/** Junk that pollutes ranges/Best (phone screenshots 2026-12-30:
 *  1.98 MB samples, 175 GB packs): tiny files, samples/trailers,
 *  season/complete packs. Excluded from ranking unless nothing
 *  else exists. */
export function isJunkRelease(release: Release, opts: ScoreOptions = {}): boolean {
  const name = release.filename.toLowerCase()
  if (/\b(sample|trailer|teaser|preview)\b/.test(name)) return true
  if (/\b(complete|season)\s*pack\b|\bpack\b.*\bs\d{1,2}\b/.test(name)) return true
  // Archive/.m2ts filename is never a playable Best.
  const namePath = name.split(/[?#]/)[0].trim()
  if (/\.(zip|tar|rar|7z|tgz|m2ts|iso)$/.test(namePath)) return true
  // Mirror junk: every mirror is an archive/search/login page.
  // One good mirror among junk mirrors keeps the release alive.
  const mirrors = release.mirrors ?? []
  if (mirrors.length > 0 && mirrors.every((m) => isJunkMirror(m.resolver_url, m.label))) {
    return true
  }
  const size = release.size_bytes ?? 0
  if (size > 0) {
    const floor = (opts.isEpisode ? 50 : 100) * 1024 * 1024
    if (size < floor) return true
    if (size > 30 * GB) return true // pack/REMUX bundle, never Best on phone
  }
  return false
}

/** Archive/search/login mirror: a page, not a file. Magnets and
 *  media URLs are never junk mirrors. */
function isJunkMirror(url: string, label: string): boolean {
  const u = (url ?? '').trim().toLowerCase()
  if (!u || u.startsWith('magnet:')) return false
  const path = u.split(/[?#]/)[0]
  if (/\.(zip|tar|rar|7z|tgz|m2ts|iso)$/.test(path)) return true
  if (path.includes('search-recover') || /\/search(\/|$)/.test(path)) return true
  if (path.includes('/login') || path.includes('login.php') || path.includes('/register')) return true
  const l = (label ?? '').toLowerCase()
  if (/\b(zip|archive|login|register)\b/.test(l) && !/\.(mkv|mp4|m3u8|mpd|avi|mov|webm)$/.test(path)) {
    return true
  }
  return false
}

/** Effective language tier for ranking: an unknown-size +
 *  unknown-seeder torrent is unverified on both axes, so it
 *  sinks below a known direct copy in the adjacent language
 *  tier (Hindi unknown torrent < English known direct). Known
 *  size or seeders keep the torrent in its own tier. */
function effectiveTier(release: Release, opts: ScoreOptions): number {
  const tier = languageTier(release, opts.title, opts.preferredLanguage)
  if (
    isTorrentRelease(release) &&
    (release.seeders === null || release.seeders === undefined) &&
    !(release.size_bytes && release.size_bytes > 0)
  ) {
    return tier + 1
  }
  return tier
}

function gbPerHour(release: Release, opts: ScoreOptions): number {
  const size = release.size_bytes ?? 0
  if (!size) return 0
  const minutes =
    opts.runtimeMinutes && opts.runtimeMinutes > 0 ? opts.runtimeMinutes : opts.isEpisode ? 25 : 120
  return size / GB / (minutes / 60)
}

export function rankReleases(releases: Release[], opts: ScoreOptions = {}): RankedRelease[] {
  const base = opts.forDownload
    ? withoutPreviews(releases).filter(isDownloadableRelease)
    : withoutPreviews(releases)
  const clean = base.filter((r) => !isJunkRelease(r, opts))
  // A release with no playable URL/mirror can never be Best —
  // ranking is metadata-only and Play would discover it by failing.
  // No junk Best fallback (dead-Best fix): when only junk/no-URL
  // releases exist, there is no Best at all — returning the junk
  // as Best made Play start a sample/archive/search page.
  const pool = clean.filter((r) => Boolean(releaseBestUrl(r)?.trim()))
  // Direct playable copy beats torrent (2026-12-30 screenshots:
  // 4-seeder 2160p torrent and 4.3 GB torrent were Best over direct
  // Hindi 1080p). Torrentio is a later option (user, 2026-12-30
  // 12:59): near-equal quality (same or one rank) and near size,
  // the other source always wins. A torrent only joins the direct
  // class when it is clearly better: >=2 quality ranks above the
  // best direct copy in its language tier, healthy seeders, sane
  // size-per-hour — or when it is the only option in the tier.
  const tierOf = (r: Release) => effectiveTier(r, opts)
  const bestDirectQ = new Map<number, number>()
  for (const r of pool) {
    if (isTorrentRelease(r)) continue
    const t = tierOf(r)
    bestDirectQ.set(t, Math.max(bestDirectQ.get(t) ?? 0, qualityRank(r.quality)))
  }
  const healthyTorrentTier = new Set<number>()
  for (const r of pool) {
    if (isTorrentRelease(r) && (r.seeders ?? 0) >= 20) healthyTorrentTier.add(tierOf(r))
  }
  const playClass = (r: Release): number => {
    if (!isTorrentRelease(r)) {
      // Bloated direct (>4 GB/h) loses class to healthy torrent same tier.
      return gbPerHour(r, opts) > 4 && healthyTorrentTier.has(tierOf(r)) ? 1 : 0
    }
    if (r.seeders === 0) return 3
    const seeders = r.seeders ?? -1
    if (seeders < 0) return 2 // unknown seeders
    const directQ = bestDirectQ.get(tierOf(r))
    const gph = gbPerHour(r, opts)
    const clearlyBetter =
      directQ !== undefined &&
      qualityRank(r.quality) >= directQ + 2 &&
      seeders >= 30 &&
      gph > 0 &&
      gph <= 3
    if (clearlyBetter) return 0
    return seeders >= 10 ? 1 : 2
  }
  const tieGph = (r: Release): number => {
    const g = gbPerHour(r, opts)
    return g > 0 ? g : Number.POSITIVE_INFINITY
  }
  const tieKey = (r: Release): string => `${r.provider}:${r.filename}:${r.size_bytes ?? 0}`
  const ranked = pool
    .map((release) => ({
      release,
      score: scoreRelease(release, opts),
      isBest: false,
      torrent: isTorrentRelease(release),
      playClass: playClass(release),
    }))
    .sort(
      (a, b) =>
        tierOf(a.release) - tierOf(b.release) ||
        a.playClass - b.playClass ||
        Number(isCamRelease(a.release)) - Number(isCamRelease(b.release)) ||
        b.score - a.score ||
        tieGph(a.release) - tieGph(b.release) ||
        tieKey(a.release).localeCompare(tieKey(b.release)),
    )
  if (ranked.length > 0) ranked[0].isBest = true
  return ranked
}

export function bestRelease(releases: Release[], opts: ScoreOptions = {}): Release | null {
  return rankReleases(releases, opts)[0]?.release ?? null
}

/**
 * Fallback order after a source fails (user, 2026-12-30): preferred
 * language tier first (default Hindi > English > Original), and
 * inside each language tier direct copies before Torrentio (later
 * option — delay/problems), same provider first among equals.
 */
export function fallbackCandidates(
  releases: Release[],
  failed: Release,
  opts: ScoreOptions = {},
): RankedRelease[] {
  const tierOf = (r: Release) => effectiveTier(r, opts)
  const sorted = rankReleases(releases, opts).sort(
    (a, b) =>
      tierOf(a.release) - tierOf(b.release) ||
      a.playClass - b.playClass ||
      Number(isCamRelease(a.release)) - Number(isCamRelease(b.release)) ||
      Number(b.release.provider === failed.provider) -
        Number(a.release.provider === failed.provider) ||
      b.score - a.score,
  )
  // At most two same-provider attempts before other providers get
  // a turn — five mirrors of one dead host must not burn the whole
  // fallback chain (reliability audit, 2026-12-30).
  const same = sorted.filter((r) => r.release.provider === failed.provider)
  const others = sorted.filter((r) => r.release.provider !== failed.provider)
  if (same.length <= 2 || others.length === 0) return sorted
  const headTier = tierOf(sorted[0].release)
  const head = sorted.filter((r) => tierOf(r.release) === headTier)
  const headSame = head.filter((r) => r.release.provider === failed.provider)
  if (headSame.length <= 2) return sorted
  const deferred = headSame.slice(2)
  const kept = sorted.filter((r) => !deferred.includes(r))
  const insertAt = kept.findIndex((r) => tierOf(r.release) > headTier)
  if (insertAt === -1) return [...kept, ...deferred]
  return [...kept.slice(0, insertAt), ...deferred, ...kept.slice(insertAt)]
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
