// PreviewUpdater — inbuilt updater for preview builds ONLY.
//
// Rendered only when IS_PREVIEW_BUILD (VITE_MOVIEBOX_PREVIEW=1, set by
// android-preview.yml; the release workflow never sets it), so stable
// installs never see it and can never update into a preview. The preview
// app is com.playora.app ("Playora Preview") beside stable
// com.moviebox.gui; updating here replaces only the preview app.
//
// Flow: check latest successful core-rebuild preview run -> compare run
// number with this build's baked-in number -> download the artifact APK
// with the tester's on-device GitHub token (never hardcoded) -> system
// installer prompt via installAppUpdate.

import { listen } from '@tauri-apps/api/event'
import { useCallback, useEffect, useState } from 'react'
import {
  checkPreviewBuild,
  clearPreviewToken,
  downloadPreviewBuild,
  formatBytes,
  getPreviewToken,
  installAppUpdate,
  PREVIEW_BUILD_NUMBER,
  PREVIEW_BUILD_SHA,
  savePreviewToken,
  type PreviewBuildInfo,
} from '../../api/moviebox'

export function PreviewUpdater({ showToast }: { showToast: (msg: string) => void }) {
  const [info, setInfo] = useState<PreviewBuildInfo | null>(null)
  const [checking, setChecking] = useState(false)
  const [downloading, setDownloading] = useState(false)
  const [progress, setProgress] = useState<number | null>(null)
  const [tokenSaved, setTokenSaved] = useState(false)
  const [tokenInput, setTokenInput] = useState('')
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    void getPreviewToken()
      .then((t) => setTokenSaved(Boolean(t)))
      .catch(() => {})
  }, [])

  const check = useCallback(async () => {
    setChecking(true)
    setError(null)
    try {
      const token = await getPreviewToken().catch(() => null)
      setTokenSaved(Boolean(token))
      const latest = await checkPreviewBuild(token)
      setInfo(latest)
      showToast(
        latest.run_number > PREVIEW_BUILD_NUMBER
          ? `Preview #${latest.run_number} ready`
          : 'Preview is up to date',
      )
    } catch (e) {
      setError(String(e))
    } finally {
      setChecking(false)
    }
  }, [showToast])

  const update = useCallback(async () => {
    if (!info?.artifact_id) return
    setDownloading(true)
    setProgress(null)
    setError(null)
    let unlisten: (() => void) | null = null
    try {
      const token = await getPreviewToken()
      if (!token) throw new Error('Add your GitHub token first — preview downloads need one')
      unlisten = await listen<{ downloaded: number; total: number }>(
        'preview-download-progress',
        (ev) => {
          if (ev.payload.total > 0) {
            setProgress(Math.round((ev.payload.downloaded / ev.payload.total) * 100))
          }
        },
      ).catch(() => null)
      showToast(`Downloading preview #${info.run_number}…`)
      const dl = await downloadPreviewBuild(token, info.artifact_id)
      const res = await installAppUpdate(dl.path)
      showToast(res.message)
    } catch (e) {
      setError(String(e))
    } finally {
      unlisten?.()
      setDownloading(false)
      setProgress(null)
    }
  }, [info, showToast])

  const saveToken = useCallback(async () => {
    setError(null)
    try {
      await savePreviewToken(tokenInput)
      setTokenInput('')
      setTokenSaved(true)
      showToast('Token saved on this phone')
      void check()
    } catch (e) {
      setError(String(e))
    }
  }, [tokenInput, showToast, check])

  const newer = info != null && info.run_number > PREVIEW_BUILD_NUMBER
  const currentLabel =
    PREVIEW_BUILD_NUMBER > 0
      ? `Preview #${PREVIEW_BUILD_NUMBER}${PREVIEW_BUILD_SHA ? ` · ${PREVIEW_BUILD_SHA}` : ''}`
      : 'Preview build'

  return (
    <div className="bc-surface rounded-2xl px-4 py-3.5 space-y-3">
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0">
          <p className="text-sm font-medium text-white">Preview update</p>
          <p className="text-xs text-zinc-400 truncate">
            {newer
              ? `Preview #${info.run_number} ready${info.artifact_size_bytes ? ` · ${formatBytes(info.artifact_size_bytes)}` : ''}`
              : info
                ? `Up to date · ${currentLabel}`
                : currentLabel}
          </p>
        </div>
        {newer && info.artifact_id ? (
          <button
            type="button"
            disabled={downloading}
            onClick={() => void update()}
            className="h-9 px-4 rounded-full bg-white text-[#07080b] text-xs font-semibold shrink-0 disabled:opacity-50"
          >
            {downloading ? (progress != null ? `${progress}%` : 'Downloading…') : 'Update'}
          </button>
        ) : (
          <button
            type="button"
            disabled={checking || downloading}
            onClick={() => void check()}
            className="h-9 px-4 rounded-full bg-white/[0.08] text-xs text-white font-medium shrink-0 disabled:opacity-50"
          >
            {checking ? 'Checking…' : 'Check'}
          </button>
        )}
      </div>

      {info?.needs_token && !tokenSaved && (
        <p className="text-xs text-zinc-400">
          A GitHub token (Actions: Read on this repo) is needed to download previews. It stays on
          this phone only.
        </p>
      )}
      {!tokenSaved ? (
        <div className="flex gap-2">
          <input
            type="password"
            value={tokenInput}
            onChange={(e) => setTokenInput(e.target.value)}
            placeholder="GitHub token"
            autoComplete="off"
            className="flex-1 min-w-0 h-9 px-3 rounded-full bg-white/[0.06] text-xs text-white placeholder:text-zinc-500 outline-none"
          />
          <button
            type="button"
            disabled={!tokenInput.trim()}
            onClick={() => void saveToken()}
            className="h-9 px-4 rounded-full bg-white/[0.08] text-xs text-white font-medium shrink-0 disabled:opacity-50"
          >
            Save
          </button>
        </div>
      ) : (
        <button
          type="button"
          onClick={() => {
            void clearPreviewToken()
              .then(() => {
                setTokenSaved(false)
                showToast('Token removed')
              })
              .catch((e) => setError(String(e)))
          }}
          className="text-xs text-zinc-500 underline underline-offset-2"
        >
          Remove saved token
        </button>
      )}
      {error && <p className="text-xs text-red-300">{error}</p>}
    </div>
  )
}
