// Trace for the Torrentio-later rule (user, 2026-12-30 12:59):
// near-equal quality/size -> other source wins, Torrentio later;
// torrent only when clearly better (>=2 quality ranks, healthy
// seeders, sane size) or the only option.
// Run: npx esbuild scripts/smartpick-trace.ts --bundle --platform=node \
//        --outfile=/tmp/smartpick-trace.mjs && node /tmp/smartpick-trace.mjs
import { bestRelease, fallbackCandidates, isJunkRelease, rankReleases } from '../src/redesign/smartPick'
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

// 8. English preference: English beats Hindi when user selects English.
check(
  'preferredLanguage=english picks English over Hindi',
  bestRelease(
    [rel('moviesdrive', '1080p', 1.4, { language: 'Hindi' }), rel('hdhub4u', '1080p', 1.4, { language: 'English' })],
    { ...movie, preferredLanguage: 'english' },
  ),
  'hdhub4u',
)

// 9. Unknown-size torrent must NOT jump into playClass=0 over direct 480p.
const unknownSizeTorrent: Release = {
  ...rel('addons', '2160p', 0, { torrent: true, seeders: 100, language: 'Hindi' }),
  size_bytes: null,
}
const unkRanked = rankReleases([rel('moviebox', '480p', 0.5), unknownSizeTorrent], movie)
if (unkRanked[0].release.provider !== 'moviebox' || unkRanked[1].playClass === 0) {
  console.log('FAIL unknown-size torrent jumped to playClass=0:', unkRanked.map((r) => `${r.release.provider}:${r.playClass}`))
  failures++
} else {
  console.log('PASS unknown-size torrent stays behind direct (playClass=' + unkRanked[1].playClass + ')')
}

// 10. Dead torrent (0 seeders) scores strictly below weak torrent (2 seeders).
const deadVsWeak = rankReleases(
  [
    rel('addons', '1080p', 1.4, { torrent: true, seeders: 0, language: 'Hindi' }),
    rel('addons', '1080p', 1.4, { torrent: true, seeders: 2, language: 'Hindi' }),
  ],
  movie,
)
if (!(deadVsWeak[0].release.seeders === 2 && deadVsWeak[0].score > deadVsWeak[1].score)) {
  console.log('FAIL dead vs weak torrent score:', deadVsWeak.map((r) => `s=${r.release.seeders} score=${r.score}`))
  failures++
} else {
  console.log(`PASS weak torrent (${deadVsWeak[0].score}) > dead torrent (${deadVsWeak[1].score})`)
}

// 11. Expanded CAM token (TS/DVDSCR) penalized behind clean 480p.
const tsCam: Release = {
  ...rel('moviesdrive', '1080p', 1.4, { language: 'Hindi' }),
  filename: 'Movie 2026 Hindi 1080p TS.mkv',
}
check(
  '1080p TS loses to clean 480p',
  bestRelease([tsCam, rel('moviebox', '480p', 0.5, { language: 'Hindi' })], movie),
  'moviebox',
)

// 12. Video file ending in .ts is NOT misclassified as CAM.
const mpegTs: Release = {
  ...rel('moviesdrive', '1080p', 1.4, { language: 'Hindi' }),
  filename: 'Movie.2026.Hindi.1080p.ts',
}
check(
  '1080p .ts extension still beats clean 480p',
  bestRelease([mpegTs, rel('moviebox', '480p', 0.5, { language: 'Hindi' })], movie),
  'moviesdrive',
)

// 13. Bloated direct 6.6GB/24m loses to healthy 1.7GB torrent same tier.
check('bloated direct loses to healthy torrent',
  bestRelease([rel('fourkhdhub','1080p',6.6,{language:'Hindi'}), rel('addons','1080p',1.7,{torrent:true,seeders:50,language:'Hindi'})], {runtimeMinutes:24,isEpisode:true}),
  'addons')
// 14. Unknown seeders beats dead.
const unkSeed = rankReleases([rel('addons','1080p',1.4,{torrent:true,seeders:null,language:'Hindi'}), rel('addons','1080p',1.4,{torrent:true,seeders:0,language:'Hindi'})], movie)
if (unkSeed[0].release.seeders !== null) { console.log('FAIL unknown seeders'); failures++ } else console.log('PASS unknown seeders > dead')
// 15. No junk Best fallback: only sample/archive/search releases -> none.
const junkOnly: Release[] = [
  { ...rel('addons', '1080p', 0.01, { language: 'Hindi' }), filename: 'Movie.Sample.mkv' },
  { ...rel('moviesdrive', '1080p', 1.4, { language: 'Hindi' }), filename: 'Movie.1080p.zip' },
  {
    ...rel('moviesdrive', '1080p', 1.4, { language: 'Hindi' }),
    mirrors: [{ label: 'Download', resolver_url: 'https://hubcloud.ist/drive/search-recover.php?q=x', headers: [], direct_file: false }],
  },
]
if (bestRelease(junkOnly, movie) !== null || rankReleases(junkOnly, movie).length !== 0) {
  console.log('FAIL junk Best fallback:', bestRelease(junkOnly, movie)?.filename)
  failures++
} else console.log('PASS no junk Best fallback')
// Junk mirror among good mirrors does not kill the release.
const mixedMirrors: Release = {
  ...rel('moviesdrive', '1080p', 1.4, { language: 'Hindi' }),
  mirrors: [
    { label: 'Login', resolver_url: 'https://example.com/login', headers: [], direct_file: false },
    { label: 'Drive', resolver_url: 'https://cdn.example.com/file.mkv', headers: [], direct_file: true },
  ],
}
if (isJunkRelease(mixedMirrors, movie)) { console.log('FAIL mixed mirrors junk'); failures++ }
else console.log('PASS mixed mirrors not junk')

// 16. Unknown size+seeder Hindi torrent sinks below known English direct.
const unknownTorrent: Release = {
  ...rel('addons', '1080p', 0, { torrent: true, language: 'Hindi' }),
  size_bytes: null,
  seeders: null,
}
check(
  'unknown Hindi torrent vs known English direct',
  bestRelease([unknownTorrent, rel('hdhub4u', '720p', 1.2, { language: 'English' })], movie),
  'hdhub4u',
)
// Known-size Hindi torrent (seeders unknown) stays in Hindi tier.
const knownSizeTorrent: Release = { ...unknownTorrent, size_bytes: Math.round(1.4 * GB) }
check(
  'known-size Hindi torrent vs English direct',
  bestRelease([knownSizeTorrent, rel('hdhub4u', '720p', 1.2, { language: 'English' })], movie),
  'addons',
)

if (failures > 0) {
  console.error(`${failures} trace failure(s)`)
  process.exit(1)
}
console.log('All Torrentio-later + Trial 8 traces pass.')
