export type NavTab = 'home' | 'library' | 'settings'
export type BrowseFilter = 'all' | 'movie' | 'series' | 'anime'
export type LibraryTab = 'history' | 'downloads'

export const BROWSE_SNAPSHOT_KEY = 'playora.browse_snapshot_v2'
export const ANIME_SNAPSHOT_KEY = 'playora.anime_snapshot_v2'
export const SNAPSHOT_MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000

/**
 * THE canonical series test — use everywhere (detail, play, download
 * sheet, download start). A title is a series when details say
 * series/anime, OR details carry seasons, OR the catalog item says
 * series/anime. Seasons-only checks caused duplicate download entries:
 * with seasons not yet loaded a series was treated as a movie and
 * downloaded as S0E0 under a generic title.
 */
export function isSeriesMedia(
  details?: { media_type?: string | null; seasons?: unknown[] | null } | null,
  item?: { media_type?: string | null } | null,
): boolean {
  return (
    details?.media_type === 'series' ||
    details?.media_type === 'anime' ||
    (details?.seasons?.length ?? 0) > 0 ||
    item?.media_type === 'series' ||
    item?.media_type === 'anime'
  )
}

export function providerLabel(p: string): string {
  switch (p) {
    case 'moviebox':
      return 'MovieBox'
    case 'fourkhdhub':
      return '4KHDHub'
    case 'dramachi':
      return 'Dramachi'
    case 'moviesdrive':
      return 'MoviesDrive'
    case 'hdhub4u':
      return 'HDHub4U'
    case 'uhdmovies':
      return 'UHDMovies'
    case 'bollyflix':
      return 'BollyFlix'
    case 'addons':
      return 'Torrentio / Addons'
    case 'bdix_circleftp':
      return 'CircleFTP'
    case 'bdix_dhakaflix':
      return 'DhakaFlix'
    default:
      return p
  }
}

export function isMagnetUrl(url: string | undefined | null): boolean {
  return Boolean(url && url.trim().toLowerCase().startsWith('magnet:'))
}

export function releaseBestUrl(rel: { mirrors: { resolver_url: string }[] }): string | null {
  return rel.mirrors[0]?.resolver_url ?? null
}

export function formatSpeed(bps: number): string {
  if (!bps || bps <= 0) return '0 B/s'
  if (bps < 1024) return `${bps} B/s`
  if (bps < 1024 * 1024) return `${(bps / 1024).toFixed(0)} KB/s`
  return `${(bps / (1024 * 1024)).toFixed(1)} MB/s`
}
