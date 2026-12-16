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

function useTorrentProgress(): TorrentProgressSnapshot {
  return useSyncExternalStore(torrentProgressStore.subscribe, torrentProgressStore.getSnapshot)
}

export function TorrentActiveSummary({ formatBytes }: { formatBytes: (n: number) => string }) {
  const { status: torrentStatus } = useTorrentProgress()
  return (
    <p className="flex-1 min-w-[200px] text-xs text-zinc-300">
      Torrent stream active
      {torrentStatus?.file_name ? ` — ${torrentStatus.file_name}` : ''}
      {torrentStatus?.file_size_bytes
        ? ` · ${formatBytes(torrentStatus.downloaded_bytes)} of ${formatBytes(torrentStatus.file_size_bytes)}`
        : torrentStatus
          ? ` · ${formatBytes(torrentStatus.downloaded_bytes)} downloaded`
          : ''}
      {torrentStatus && torrentStatus.download_speed_bps > 0
        ? ` · ${formatBytes(torrentStatus.download_speed_bps)}/s`
        : ''}
      {torrentStatus && torrentStatus.peers_connected > 0
        ? ` · ${torrentStatus.peers_connected} peers`
        : ''}
    </p>
  )
}

export function TorrentModalProgress({ formatBytes }: { formatBytes: (n: number) => string }) {
  const { status: torrentStatus, elapsed: torrentStartElapsed } = useTorrentProgress()
  return (
    <>
      <div className="flex items-center justify-center gap-2">
        <span className="inline-block w-3.5 h-3.5 rounded-full border-2 border-white/25 border-t-white animate-spin" />
        <p className="text-sm font-medium text-white">
          {torrentStatus && (torrentStatus.download_speed_bps > 0 || torrentStatus.downloaded_bytes > 0)
            ? 'Buffering stream…'
            : torrentStatus && (torrentStatus.peers_connected > 0 || torrentStatus.peers_seen > 0)
              ? 'Connecting to peers…'
              : 'Finding peers…'}
        </p>
      </div>
      <p className="mt-2 font-mono text-[11px] text-[#8A8F98]">
        {torrentStatus && (torrentStatus.peers_connected > 0 || torrentStatus.downloaded_bytes > 0)
          ? `${torrentStatus.peers_connected} peer${torrentStatus.peers_connected === 1 ? '' : 's'} · ${formatBytes(torrentStatus.download_speed_bps)}/s · ${formatBytes(torrentStatus.downloaded_bytes)} buffered`
          : `Checking trackers & DHT · ${torrentStartElapsed}s`}
      </p>
    </>
  )
}

export function TorrentPillProgress({
  torrentReady,
  torrentTitle,
  formatBytes,
}: {
  torrentReady: boolean
  torrentTitle: string
  formatBytes: (n: number) => string
}) {
  const { status: torrentStatus } = useTorrentProgress()
  return (
    <span className="relative z-10 overflow-hidden text-left">
      <span className="block pl-3 text-sm font-semibold text-white whitespace-nowrap leading-tight">
        {torrentReady
          ? 'Ready to play'
          : torrentStatus && (torrentStatus.download_speed_bps > 0 || torrentStatus.downloaded_bytes > 0)
            ? 'Buffering torrent…'
            : torrentStatus && (torrentStatus.peers_connected > 0 || torrentStatus.peers_seen > 0)
              ? 'Connecting to peers…'
              : 'Finding peers…'}
      </span>
      <span className="block pl-3 text-xs text-[#A0A5B0] truncate max-w-[180px] leading-tight">
        {torrentReady
          ? torrentTitle || 'Tap to start playback'
          : torrentStatus && (torrentStatus.peers_connected > 0 || torrentStatus.downloaded_bytes > 0)
            ? `${torrentStatus.peers_connected} peer${torrentStatus.peers_connected === 1 ? '' : 's'} · ${formatBytes(torrentStatus.download_speed_bps)}/s`
            : torrentTitle || 'Tap for options'}
      </span>
    </span>
  )
}
