// Trace for pool integrity (content-yield phase 3): merge-not-put,
// unreachable preserved, incomplete rounds stored stale, checked
// answered-none slices removed, mirror/seeders/Hindi-preserving
// dedupe, filename-alone never dedupes.
// Run: npx esbuild scripts/pool-integrity-trace.ts --bundle
//   --platform=node --outfile=/tmp/pool-integrity-trace.mjs
//   && node /tmp/pool-integrity-trace.mjs
import type { ProviderKind, Release, SwitchCandidate } from '../src/api/moviebox'
import { dedupeReleaseList, mergeReleaseCopy } from '../src/redesign/releaseIdentity'
import {
  getSourcePool,
  isPoolFresh,
  mergeSourcePool,
  putSourcePool,
} from '../src/redesign/sourcePoolCache'

// sourcePoolCache persists via window.localStorage; stub for node.
;(globalThis as Record<string, unknown>).window = {
  localStorage: {
    getItem: () => null,
    setItem: () => {},
  },
}

let failures = 0
function check(name: string, ok: boolean) {
  console.log(`${ok ? 'ok' : 'FAIL'} ${name}`)
  if (!ok) failures++
}

function rel(
  provider: ProviderKind,
  filename: string,
  opts: {
    size?: number
    language?: string | null
    seeders?: number | null
    mirrors?: string[]
    quality?: string
  } = {},
): Release {
  return {
    provider,
    filename,
    quality: opts.quality ?? '1080p',
    codec: null,
    language: opts.language ?? null,
    size_bytes: opts.size ?? 2_000_000_000,
    season: 1,
    episode: 1,
    seeders: opts.seeders ?? null,
    mirrors: (opts.mirrors ?? [`https://${provider}.example/file.mkv`]).map((u) => ({
      label: 'Source',
      resolver_url: u,
      headers: [],
      direct_file: true,
    })),
  }
}

function cand(provider: ProviderKind, releases: Release[]): SwitchCandidate {
  return {
    provider,
    releases,
    confidence: 0.95,
    details: {
      id: { provider, value: `${provider}-1` },
      title: 'Show',
      media_type: 'series',
      year: '2024',
      description: null,
      tagline: null,
      imdb_rating: null,
      director: null,
      stars: null,
      prints: null,
      audios: null,
      poster_url: null,
      duration: null,
      genres: [],
      seasons: [],
      dubs: [],
    },
  }
}

// --- dedupe: mirrors/seeders/Hindi survive; filename alone does not merge
const hash = 'magnet:?xt=urn:btih:ABC123'
const merged = dedupeReleaseList([
  rel('addons', 'Show S01E01 1080p.mkv', { mirrors: [hash], seeders: 5 }),
  rel('moviesdrive', 'Show S01E01 Hindi 1080p.mkv', {
    language: 'Hindi',
    seeders: 42,
    mirrors: [hash, 'https://hubcloud.example/xyz'],
  }),
])
check('infohash duplicate merges to one row', merged.length === 1)
check('duplicate mirror survives', merged[0].mirrors.length === 2)
check('seeders take max', merged[0].seeders === 42)
check('Hindi label survives dedupe', merged[0].language === 'Hindi')
check(
  'direct HTTP mirror promoted ahead of magnet',
  merged[0].mirrors[0].resolver_url.startsWith('https://'),
)

const distinct = dedupeReleaseList([
  rel('moviesdrive', 'Show S01E01.mkv', {
    size: 1_000_000_000,
    quality: '720p',
    mirrors: ['https://hubcloud.example/720'],
  }),
  rel('moviesdrive', 'Show S01E01.mkv', {
    size: 2_000_000_000,
    quality: '1080p',
    mirrors: ['https://hubcloud.example/1080'],
  }),
])
check('same filename, different size/quality stay separate', distinct.length === 2)

const copy = mergeReleaseCopy(
  rel('hdhub4u', 'Show.mkv', { language: 'English' }),
  rel('moviesdrive', 'Show.mkv', { language: 'Hindi' }),
)
check('Hindi beats English in copy merge', copy.language === 'Hindi')
check('copy merge unions mirrors', copy.mirrors.length === 2)

// --- pool merge: unreachable slice preserved, incomplete not fresh
const key = 'show|s1e1'
putSourcePool(key, {
  at: Date.now(),
  streams: null,
  alternatives: [
    cand('moviesdrive', [rel('moviesdrive', 'Show Hindi.mkv', { language: 'Hindi' })]),
    cand('hdhub4u', [rel('hdhub4u', 'Show English.mkv', { language: 'English' })]),
  ],
  unreachable: [],
})
// Next/prefetch grace timeout: only streams arrived, alternatives
// unknown (unreachable undefined, complete false).
const afterGrace = mergeSourcePool(key, {
  streams: null,
  alternatives: [],
  unreachable: undefined,
  checked: undefined,
  complete: false,
})
check(
  'grace timeout keeps cached Hindi slice',
  !!afterGrace?.alternatives.some((a) => a.provider === 'moviesdrive'),
)
check('incomplete round is not fresh', !!afterGrace && !isPoolFresh(afterGrace))

// Late alternatives: moviesdrive unreachable this round, hdhub4u
// answered none (checked, absent) -> Hindi slice kept, English gone.
const afterLate = mergeSourcePool(key, {
  alternatives: [],
  unreachable: ['moviesdrive'],
  checked: ['moviesdrive', 'hdhub4u'],
  complete: false,
})
check(
  'unreachable provider keeps cached slice',
  !!afterLate?.alternatives.some((a) => a.provider === 'moviesdrive'),
)
check(
  'checked answered-none slice removed, not resurrected',
  !afterLate?.alternatives.some((a) => a.provider === 'hdhub4u'),
)
check('unreachable preserved in cache', afterLate?.unreachable.includes('moviesdrive') === true)
check('unreachable round is not fresh', !!afterLate && !isPoolFresh(afterLate))

// Complete round earns freshness and clears unreachable.
const afterComplete = mergeSourcePool(key, {
  alternatives: [
    cand('moviesdrive', [rel('moviesdrive', 'Show Hindi.mkv', { language: 'Hindi' })]),
  ],
  unreachable: [],
  checked: ['moviesdrive'],
  complete: true,
})
check('complete round is fresh', !!afterComplete && isPoolFresh(afterComplete))
check('complete round clears unreachable', afterComplete?.unreachable.length === 0)
check('pool readable back', getSourcePool(key)?.alternatives.length === 1)

console.log(failures === 0 ? 'all pool-integrity checks passed' : `${failures} FAILURES`)
process.exit(failures === 0 ? 0 : 1)
