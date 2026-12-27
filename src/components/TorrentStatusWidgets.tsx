import { Play, X } from 'lucide-react'
import { useSyncExternalStore } from 'react'
import type { TorrentStreamStatus } from '../api/moviebox'

interface TorrentProgressSnapshot {
  status: TorrentStreamStatus | null
  elapsed: number
}

const listeners = new Set<() => void>()
let snapshot: TorrentProgressSnapshot = { status: null, elapsed: 0 }

function emitChange() {
  for (const listener of listeners) listener()
}

export const torrentProgressStore = {
  subscribe(listener: () => void) {
    listeners.add(listener)
    return () => {
      listeners.delete(listener)
    }
  },
  getSnapshot(): TorrentProgressSnapshot {
    return snapshot
  },
  setStatus(status: TorrentStreamStatus | null) {
    if (snapshot.status === status) return
    snapshot = { ...snapshot, status }
    emitChange()
  },
  setElapsed(elapsed: number) {
    if (snapshot.elapsed === elapsed) return
    snapshot = { ...snapshot, elapsed }
    emitChange()
  },
}

export function useTorrentProgress(): TorrentProgressSnapshot {
  return useSyncExternalStore(torrentProgressStore.subscribe, torrentProgressStore.getSnapshot)
}

export function torrentPhaseLabel(
  status: TorrentStreamStatus | null,
  ready: boolean,
  elapsed = 0,
): string {
  if (ready) return 'Ready — tap to play'
  if (elapsed >= 60 && (!status || status.peers_connected === 0)) {
    return 'No peers found yet'
  }
  if (status && (status.download_speed_bps > 0 || status.downloaded_bytes > 0)) {
    return 'Buffering torrent…'
  }
  if (status && (status.peers_connected > 0 || status.peers_seen > 0)) {
    return 'Connecting to peers…'
  }
  return 'Finding peers…'
}

export function TorrentFloatingPill({
  title,
  ready,
  formatBytes,
  onPlayReady,
  onStop,
}: {
  title: string
  ready: boolean
  formatBytes: (n: number) => string
  onPlayReady: () => void
  onStop: () => void
}) {
  const { status, elapsed } = useTorrentProgress()
  const label = torrentPhaseLabel(status, ready, elapsed)
  const bufferedPct =
    status?.file_size_bytes && status.file_size_bytes > 0
      ? Math.min(100, (status.downloaded_bytes / status.file_size_bytes) * 100)
      : null
  const noPeers = !ready && elapsed >= 60 && (!status || status.peers_connected === 0)
  const detail = ready
    ? title || 'Tap to start playback'
    : noPeers
      ? 'Still searching in the background — or cancel and try another source'
      : status && (status.peers_connected > 0 || status.downloaded_bytes > 0)
        ? `${status.peers_connected} peer${status.peers_connected === 1 ? '' : 's'} · ${formatBytes(status.download_speed_bps)}/s${
            bufferedPct !== null ? ` · ${bufferedPct.toFixed(0)}% buffered` : ` · ${formatBytes(status.downloaded_bytes)}`
          }`
        : `Searching in the background · ${elapsed}s`
  // Circular progress ring: buffered % when known, else a searching sweep.
  const ringPct = ready ? 100 : bufferedPct ?? Math.min(92, elapsed * 1.5)
  const ringC = 2 * Math.PI * 15.5

  return (
    <div className="fixed bottom-[max(4.75rem,calc(env(safe-area-inset-bottom)+4.1rem))] inset-x-4 z-40 flex justify-center pointer-events-none">
      <div className="bc-dock-pill pointer-events-auto rounded-full pl-2 pr-2 py-1.5 flex items-center gap-2.5 max-w-[360px] w-full">
        <button
          type="button"
          onClick={() => {
            if (ready) onPlayReady()
          }}
          className="flex items-center gap-2.5 min-w-0 flex-1 text-left"
        >
          <span className="relative w-10 h-10 shrink-0 flex items-center justify-center">
            <svg className="absolute inset-0 -rotate-90" viewBox="0 0 36 36" aria-hidden>
              <circle cx="18" cy="18" r="15.5" fill="none" stroke="rgba(255,255,255,0.16)" strokeWidth="3" />
              <circle
                cx="18"
                cy="18"
                r="15.5"
                fill="none"
                stroke="#ffffff"
                strokeWidth="3"
                strokeLinecap="round"
                strokeDasharray={ringC}
                strokeDashoffset={ringC * (1 - ringPct / 100)}
                className="transition-[stroke-dashoffset] duration-500"
              />
            </svg>
            {ready ? (
              <Play className="w-4 h-4 fill-current ml-0.5 text-white" />
            ) : (
              <span className="text-[9px] font-bold text-white tabular-nums">
                {bufferedPct !== null ? `${bufferedPct.toFixed(0)}%` : `${elapsed}s`}
              </span>
            )}
          </span>
          <span className="min-w-0 flex-1">
            <span className="block text-xs font-semibold text-white leading-tight truncate">
              {label}
            </span>
            <span className="block text-[11px] text-zinc-400 leading-tight truncate tabular-nums">
              {detail}
            </span>
          </span>
        </button>
        <button
          type="button"
          onClick={onStop}
          aria-label="Cancel torrent"
          className="w-8 h-8 rounded-full bg-white/10 flex items-center justify-center text-zinc-300 hover:text-white shrink-0"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  )
}
