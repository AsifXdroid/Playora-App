// Trace for the Torrentio-later rule (user, 2026-12-30 12:59):
// near-equal quality/size -> other source wins, Torrentio later;
// torrent only when clearly better (>=2 quality ranks, healthy
// seeders, sane size) or the only option.
// Run: npx esbuild scripts/smartpick-trace.ts --bundle --platform=node \
//        --outfile=/tmp/smartpick-trace.mjs && node /tmp/smartpick-trace.mjs
import { bestRelease, fallbackCandidates, rankReleases } from '../src/redesign/smartPick'
import type { ProviderKind, Release } from '../src/api/moviebox'

const GB = 1024 * 1024 * 1024
let failures = 0

function rel(
  provider: ProviderKind,
  quality: string,
  sizeGb: number,
  opts: { torrent?: boolean; seeders?: number; language?: string } = {},
): Release {
  return {
    provider,
    filename: `${provider}-${quality}-${opts.language ?? 'Hindi'}.mkv`,
    quality,
    codec: null,
    language: opts.language ?? 'Hindi',
    size_bytes: Math.round(sizeGb * GB),
    season: null,
    episode: null,
    seeders: opts.seeders ?? null,
    mirrors: [
      {
        label: quality,
        resolver_url: opts.torrent ? 'magnet:?xt=urn:btih:abc' : `https://${provider}.example/file.mkv`,
        headers: [],
        direct_file: !opts.torrent,
      },
    ],
  }
}

function check(name: string, got: Release | null | undefined, wantProvider: ProviderKind) {
  const ok = got?.provider === wantProvider
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}: best=${got?.provider} ${got?.quality} (want ${wantProvider})`)
  if (!ok) failures++
}

const movie = { runtimeMinutes: 120 }

// 1. Same quality, near size, torrent hugely seeded -> direct wins.
check(
  'same 1080p Hindi, direct 1.4GB vs torrent 1.45GB/500 seeders',
  bestRelease(
    [rel('addons', '1080p', 1.45, { torrent: true, seeders: 500 }), rel('moviesdrive', '1080p', 1.4)],
    movie,
  ),
  'moviesdrive',
)

// 2. One rank up, near size -> direct still wins.
check(
  'direct 720p Hindi vs torrent 1080p Hindi/200 seeders',
  bestRelease(
    [rel('addons', '1080p', 1.6, { torrent: true, seeders: 200 }), rel('hdhub4u', '720p', 1.2)],
    movie,
  ),
  'hdhub4u',
)

// 3. Clearly better torrent (>=2 ranks, healthy, sane size) -> torrent
//    Best, instant-upgrade starts the direct copy and swaps up.
check(
  'direct 480p Hindi vs torrent 2160p Hindi/100 seeders',
  bestRelease(
    [rel('moviebox', '480p', 0.5), rel('addons', '2160p', 5, { torrent: true, seeders: 100 })],
    movie,
  ),
  'addons',
)

// 4. Torrent only option -> torrent Best.
check(
  'torrent only',
  bestRelease([rel('addons', '1080p', 1.5, { torrent: true, seeders: 50 })], movie),
  'addons',
)

// 5. Fallback: direct failed -> other direct before near-equal torrent.
const failedDirect = rel('hdhub4u', '1080p', 1.4)
check(
  'fallback after direct fail',
  fallbackCandidates(
    [rel('addons', '1080p', 1.45, { torrent: true, seeders: 500 }), rel('moviesdrive', '1080p', 1.4)],
    failedDirect,
    movie,
  )[0]?.release,
  'moviesdrive',
)

// 6. Fallback: torrent failed -> direct before another torrent
//    (same-provider must not keep Torrentio first).
const failedTorrent = rel('addons', '1080p', 1.45, { torrent: true, seeders: 500 })
check(
  'fallback after torrent fail',
  fallbackCandidates(
    [rel('addons', '1080p', 1.5, { torrent: true, seeders: 400 }), rel('moviesdrive', '1080p', 1.4)],
    failedTorrent,
    movie,
  )[0]?.release,
  'moviesdrive',
)

// 7. Rank order trace: direct class ahead of healthy torrent class.
const ranked = rankReleases(
  [rel('addons', '1080p', 1.45, { torrent: true, seeders: 500 }), rel('moviesdrive', '1080p', 1.4)],
  movie,
)
console.log(
  'ranked:',
  ranked.map((r) => `${r.release.provider} class=${r.playClass} score=${r.score.toFixed(0)}`).join(' | '),
)
if (!(ranked[0].playClass === 0 && ranked[1].playClass === 1)) {
  console.log('FAIL playClass order')
  failures++
}

if (failures > 0) {
  console.error(`${failures} trace failure(s)`)
  process.exit(1)
}
console.log('All Torrentio-later traces pass.')
