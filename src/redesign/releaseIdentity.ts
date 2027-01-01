// Release identity + mirror-preserving dedupe (content-yield
// phase 3, pool integrity). The same file offered by two providers
// (or twice by one) is one row — but the duplicate copy's mirrors,
// seeders and language must survive into that row, or fallback
// loses a working mirror and a Hindi label can vanish behind an
// earlier unlabelled copy. Identity is infohash (+file index),
// else a shared mirror URL, else normalised filename + size +
// quality — never filename alone (same name, different size/encode
// are different options he may want).

import type { Release, SourceMirror } from '../api/moviebox'
import { preferredLanguageLabel } from './smartPick'

function infohashKey(rel: Release): string | null {
  for (const mirror of rel.mirrors ?? []) {
    const m = mirror.resolver_url.match(/btih:([a-z0-9]+)/i)
    if (m) return `hash:${m[1].toLowerCase()}:${rel.file_idx ?? ''}`
  }
  return null
}

function fileKey(rel: Release): string {
  const name = rel.filename.toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim()
  return `file:${name}:${rel.size_bytes ?? 0}:${(rel.quality ?? '').toLowerCase()}`
}

/** Stable identity key (infohash first, else filename+size+quality). */
export function releaseIdentityKey(rel: Release): string {
  return infohashKey(rel) ?? fileKey(rel)
}

function sameRelease(a: Release, b: Release): boolean {
  const ha = infohashKey(a)
  const hb = infohashKey(b)
  if (ha && hb) return ha === hb
  // A shared mirror URL is the same file whatever the filename says.
  const urls = new Set((a.mirrors ?? []).map((m) => m.resolver_url))
  if ((b.mirrors ?? []).some((m) => urls.has(m.resolver_url))) return true
  if (ha || hb) return false
  return fileKey(a) === fileKey(b)
}

const LANG_RANK = { Hindi: 0, English: 1, Original: 2 } as const

function isHttpMirror(m: SourceMirror): boolean {
  const u = m.resolver_url.trim().toLowerCase()
  return m.direct_file !== false && (u.startsWith('http://') || u.startsWith('https://'))
}

/** Merge a duplicate copy into the kept row: mirrors unioned by
 *  URL (direct HTTP mirrors promoted ahead of magnets so a merged
 *  direct+torrent copy is treated as direct), seeders max, better
 *  language wins (Hindi > English > Original, strict — a
 *  duplicate's Hindi must survive), missing fields filled. */
export function mergeReleaseCopy(kept: Release, dup: Release, title?: string | null): Release {
  const mirrors: SourceMirror[] = [...(kept.mirrors ?? [])]
  for (const mirror of dup.mirrors ?? []) {
    const i = mirrors.findIndex((m) => m.resolver_url === mirror.resolver_url)
    if (i < 0) mirrors.push(mirror)
    else if (mirrors[i].headers.length === 0 && mirror.headers.length > 0)
      mirrors[i] = mirror
  }
  const directMirrors = mirrors.filter(isHttpMirror)
  const otherMirrors = mirrors.filter((m) => !isHttpMirror(m))
  const orderedMirrors = directMirrors.length > 0 ? [...directMirrors, ...otherMirrors] : mirrors

  const keptLang = preferredLanguageLabel(kept, title)
  const dupLang = preferredLanguageLabel(dup, title)
  const language =
    LANG_RANK[dupLang] < LANG_RANK[keptLang]
      ? (dup.language ?? dupLang)
      : kept.language
  return {
    ...kept,
    mirrors: orderedMirrors,
    language,
    seeders:
      kept.seeders == null
        ? (dup.seeders ?? null)
        : dup.seeders == null
          ? kept.seeders
          : Math.max(kept.seeders, dup.seeders),
    size_bytes: kept.size_bytes ?? dup.size_bytes,
    quality: kept.quality ?? dup.quality,
    codec: kept.codec ?? dup.codec,
    resource_id: kept.resource_id ?? dup.resource_id,
    file_idx: kept.file_idx ?? dup.file_idx,
    season: kept.season ?? dup.season,
    episode: kept.episode ?? dup.episode,
  }
}

/** Dedupe a release list, merging duplicates into the first copy. */
export function dedupeReleaseList(releases: Release[], title?: string | null): Release[] {
  const out: Release[] = []
  for (const rel of releases) {
    const i = out.findIndex((x) => sameRelease(x, rel))
    if (i >= 0) out[i] = mergeReleaseCopy(out[i], rel, title)
    else out.push(rel)
  }
  return out
}
