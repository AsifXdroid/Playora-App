// UpdateInstallPrompt — big, clear update popup for stable + preview.
// Flow: Update available [Install] -> downloading % -> if Android blocks
// installs from this app: [Allow install] opens THIS app's "Install
// unknown apps" settings page directly -> on return, Install is shown
// again and retried automatically. Never a small toast only.

import { listen } from '@tauri-apps/api/event'
import { useCallback, useEffect, useRef, useState } from 'react'
import { installAppUpdate, openInstallSettings } from '../../api/moviebox'

type Phase = 'available' | 'downloading' | 'needs_permission' | 'installing' | 'launched' | 'error'

export function UpdateInstallPrompt({
  title,
  subtitle,
  download,
  onClose,
}: {
  title: string
  subtitle: string
  /** Downloads the APK, returns its local path. */
  download: () => Promise<string>
  onClose: () => void
}) {
  const [phase, setPhase] = useState<Phase>('available')
  const [progress, setProgress] = useState<number | null>(null)
  const [error, setError] = useState<string | null>(null)
  const apkPathRef = useRef<string | null>(null)
  const awaitingReturnRef = useRef(false)
  const busyRef = useRef(false)

  const tryInstall = useCallback(async () => {
    const path = apkPathRef.current
    if (!path || busyRef.current) return
    busyRef.current = true
    setPhase('installing')
    try {
      const res = await installAppUpdate(path)
      if (res.status === 'needs_permission') {
        setPhase('needs_permission')
      } else {
        setPhase('launched')
      }
    } catch (e) {
      setError(String(e))
      setPhase('error')
    } finally {
      busyRef.current = false
    }
  }, [])

  // Returning from the unknown-sources settings page: retry install.
  // If still not allowed, installAppUpdate returns needs_permission and
  // the Allow install step stays on screen.
  useEffect(() => {
    const onReturn = () => {
      if (document.visibilityState !== 'visible') return
      if (!awaitingReturnRef.current) return
      awaitingReturnRef.current = false
      void tryInstall()
    }
    document.addEventListener('visibilitychange', onReturn)
    window.addEventListener('focus', onReturn)
    return () => {
      document.removeEventListener('visibilitychange', onReturn)
      window.removeEventListener('focus', onReturn)
    }
  }, [tryInstall])

  const startInstall = useCallback(async () => {
    if (busyRef.current) return
    if (apkPathRef.current) {
      void tryInstall()
      return
    }
    busyRef.current = true
    setPhase('downloading')
    setProgress(null)
    setError(null)
    const unlisteners: Array<() => void> = []
    try {
      for (const event of ['app-update-progress', 'preview-download-progress']) {
        const un = await listen<{ downloaded: number; total: number }>(event, (ev) => {
          if (ev.payload.total > 0) {
            setProgress(Math.round((ev.payload.downloaded / ev.payload.total) * 100))
          }
        }).catch(() => null)
        if (un) unlisteners.push(un)
      }
      apkPathRef.current = await download()
    } catch (e) {
      setError(String(e))
      setPhase('error')
      busyRef.current = false
      return
    } finally {
      unlisteners.forEach((un) => un())
    }
    busyRef.current = false
    void tryInstall()
  }, [download, tryInstall])

  const allowInstall = useCallback(async () => {
    setError(null)
    try {
      awaitingReturnRef.current = true
      await openInstallSettings()
    } catch (e) {
      awaitingReturnRef.current = false
      setError(String(e))
    }
  }, [])

  const busy = phase === 'downloading' || phase === 'installing'

  return (
    <div className="fixed inset-0 z-[80] bg-black/75 flex items-center justify-center px-5">
      <div className="w-full max-w-sm rounded-3xl bg-[#14161c] border border-white/10 px-6 py-6 space-y-4">
        <div className="space-y-1.5">
          <p className="text-xl font-semibold text-white">
            {phase === 'needs_permission' ? 'Allow install' : 'Update available'}
          </p>
          <p className="text-sm text-zinc-300">{title}</p>
          <p className="text-xs text-zinc-500">{subtitle}</p>
        </div>

        {phase === 'needs_permission' && (
          <p className="text-sm text-zinc-300 leading-relaxed">
            Android needs your permission before Playora can install the update. Tap{' '}
            <span className="text-white font-medium">Allow install</span> — it opens the right
            settings page for this app. Turn on “Allow from this source”, come back, and Install
            will continue.
          </p>
        )}
        {phase === 'launched' && (
          <p className="text-sm text-zinc-300">Installer opened — tap Install there to finish.</p>
        )}
        {error && <p className="text-sm text-red-300">{error}</p>}

        {phase === 'downloading' && (
          <div className="space-y-2">
            <div className="h-2 rounded-full bg-white/10 overflow-hidden">
              <div
                className="h-full bg-white rounded-full transition-all"
                style={{ width: `${progress ?? 5}%` }}
              />
            </div>
            <p className="text-xs text-zinc-400">
              Downloading{progress != null ? ` · ${progress}%` : '…'}
            </p>
          </div>
        )}

        <div className="flex gap-3 pt-1">
          {!busy && phase !== 'launched' && (
            <button
              type="button"
              onClick={onClose}
              className="h-12 px-5 rounded-full bg-white/[0.08] text-sm text-white font-medium"
            >
              Later
            </button>
          )}
          {phase === 'needs_permission' ? (
            <button
              type="button"
              onClick={() => void allowInstall()}
              className="flex-1 h-12 rounded-full bg-white text-[#07080b] text-sm font-semibold"
            >
              Allow install
            </button>
          ) : phase === 'launched' ? (
            <button
              type="button"
              onClick={onClose}
              className="flex-1 h-12 rounded-full bg-white text-[#07080b] text-sm font-semibold"
            >
              Done
            </button>
          ) : (
            <button
              type="button"
              disabled={busy}
              onClick={() => void startInstall()}
              className="flex-1 h-12 rounded-full bg-white text-[#07080b] text-sm font-semibold disabled:opacity-60"
            >
              {phase === 'downloading'
                ? progress != null
                  ? `Downloading ${progress}%`
                  : 'Downloading…'
                : phase === 'installing'
                  ? 'Opening installer…'
                  : phase === 'error'
                    ? 'Try again'
                    : 'Install'}
            </button>
          )}
        </div>
        {phase === 'needs_permission' && (
          <button
            type="button"
            onClick={() => void tryInstall()}
            className="w-full text-center text-xs text-zinc-400 underline underline-offset-2"
          >
            Already allowed? Install now
          </button>
        )}
      </div>
    </div>
  )
}
