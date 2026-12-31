// SettingsScreen — complete, calm, grouped Playora mobile settings.
// Organized into clear sections with minimal clutter:
//   - Performance & Display (Low-Spec Mode + Refresh Rate)
//   - Playback (Quality, Auto-next, Captions, Language, Size, Speed)
//   - Sources & Addons (Default source, Auto-switch, Torrentio, Live Health)
//   - Storage (Download folder only — no Clear all; history is per-item in Library)
//   - Updates & About

import {
  Activity,
  ChevronRight,
  Download,
  Gauge,
  HardDrive,
  Layers,
  Play,
  RotateCw,
  Trash2,
} from 'lucide-react'
import { useState } from 'react'
import type {
  AppUpdateInfo,
  PlayerPrefs,
  SourceHealthSnapshot,
  UiAddon,
  UiSettings,
} from '../../api/moviebox'
import { IS_PREVIEW_BUILD } from '../../api/moviebox'
import type { RefreshRateInfo, RefreshRateMode } from '../../api/refreshRate'
import { PreviewUpdater } from '../components/PreviewUpdater'
import type { PerfModePref } from '../../utils/perfMode'
import { providerLabel } from '../types'

interface SettingsScreenProps {
  perfPref: PerfModePref
  activePerfTier: 'low' | 'balanced'
  onPerfPrefChange: (pref: PerfModePref) => void
  settings: UiSettings | null
  onSaveSettings: (
    activeProvider: string,
    autoSwitch: boolean,
    providerToggles?: Record<string, boolean>,
    treat5gAsUnlimited?: boolean,
  ) => void
  playerPrefs: PlayerPrefs | null
  onSavePlayerPrefs: (prefs: PlayerPrefs) => void
  addons: UiAddon[]
  onInstallPreset: (preset: string) => void
  onRemoveAddon: (manifestUrl: string) => void
  sourceHealth: SourceHealthSnapshot[]
  onRefreshHealth: () => void
  refreshInfo: RefreshRateInfo | null
  refreshMode: RefreshRateMode | null
  onSetRefreshMode: (mode: RefreshRateMode) => void
  updateInfo: AppUpdateInfo | null
  checkingUpdate: boolean
  onCheckUpdate: () => void
  onInstallUpdate: () => void
  showToast: (msg: string) => void
}

type SettingsSection = 'main' | 'playback' | 'sources' | 'display'

/** Clean folder name only — never show the whole file path (user rule). */
function folderDisplayName(dir: string): string {
  const parts = dir.replace(/\\/g, '/').split('/').filter(Boolean)
  const base = parts[parts.length - 1] ?? ''
  if (!base || base.toLowerCase() === 'playora') return 'Playora downloads'
  return base
}

const PROVIDERS = ['moviebox', 'fourkhdhub', 'dramachi', 'addons']
const QUALITIES = ['auto', '480p', '720p', '1080p']
const SPEEDS = [0.75, 1, 1.25, 1.5, 2]
const CAPTION_SIZES = [85, 100, 115, 130]
const CAPTION_LANGS = [
  { code: '', label: 'Auto' },
  { code: 'en', label: 'English' },
  { code: 'hi', label: 'Hindi' },
  { code: 'es', label: 'Spanish' },
  { code: 'ja', label: 'Japanese' },
]

function SectionHeader({ icon: Icon, title }: { icon: typeof Play; title: string }) {
  return (
    <div className="flex items-center gap-2 px-1 text-xs font-semibold uppercase tracking-wider text-zinc-400">
      <Icon className="w-3.5 h-3.5" />
      <span>{title}</span>
    </div>
  )
}

export function SettingsScreen({
  perfPref,
  activePerfTier,
  onPerfPrefChange,
  settings,
  onSaveSettings,
  playerPrefs,
  onSavePlayerPrefs,
  addons,
  onInstallPreset,
  onRemoveAddon,
  sourceHealth,
  onRefreshHealth,
  refreshInfo,
  refreshMode,
  onSetRefreshMode,
  updateInfo,
  checkingUpdate,
  onCheckUpdate,
  onInstallUpdate,
  showToast,
}: SettingsScreenProps) {
  const [section, setSection] = useState<SettingsSection>('main')
  const [busyAddon, setBusyAddon] = useState(false)

  const handlePreset = (preset: string) => {
    setBusyAddon(true)
    onInstallPreset(preset)
    window.setTimeout(() => setBusyAddon(false), 1200)
  }

  // Sub-pages keep Settings calm and uncluttered (one focused group per view)
  if (section !== 'main') {
    return (
      <div className="min-h-full bg-[#07080b] px-4 pt-[max(1rem,env(safe-area-inset-top))] pb-28 space-y-4 max-w-2xl mx-auto">
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setSection('main')}
            className="h-9 px-3.5 rounded-full bc-surface text-xs font-medium text-zinc-200 active:scale-95 transition-transform"
          >
            ← Settings
          </button>
          <h1 className="text-base font-semibold text-white capitalize">{section}</h1>
        </div>

        {section === 'display' && (
          <div className="space-y-4">
            <section className="bc-surface rounded-2xl p-4 space-y-3">
              <div>
                <p className="text-sm font-medium text-white">Performance mode</p>
                <p className="text-xs text-zinc-400 mt-0.5">
                  Active:{' '}
                  <span className="text-zinc-200 font-medium">
                    {activePerfTier === 'low' ? 'Low-Spec (0 blur, fastest)' : 'Balanced (soft blur)'}
                  </span>
                </p>
              </div>
              <div className="grid grid-cols-3 gap-1.5 bg-white/[0.04] p-1 rounded-full">
                {(['auto', 'low', 'balanced'] as PerfModePref[]).map((mode) => (
                  <button
                    key={mode}
                    type="button"
                    onClick={() => onPerfPrefChange(mode)}
                    className={`h-9 rounded-full text-xs font-medium capitalize transition-colors ${
                      perfPref === mode ? 'bg-white text-[#07080b]' : 'text-zinc-400 hover:text-white'
                    }`}
                  >
                    {mode === 'low' ? 'Low-Spec' : mode}
                  </button>
                ))}
              </div>
            </section>

            {refreshInfo && refreshMode && (
              <section className="bc-surface rounded-2xl p-4 space-y-3">
                <div>
                  <p className="text-sm font-medium text-white">Display refresh rate</p>
                  <p className="text-xs text-zinc-400">
                    Panel max {refreshInfo.maxRefreshRate}Hz · Currently {refreshInfo.currentRefreshRate}Hz
                  </p>
                </div>
                <div className="grid grid-cols-3 gap-1.5 bg-white/[0.04] p-1 rounded-full">
                  {(['auto', '60', 'max'] as RefreshRateMode[]).map((m) => (
                    <button
                      key={m}
                      type="button"
                      onClick={() => onSetRefreshMode(m)}
                      className={`h-9 rounded-full text-xs font-medium capitalize transition-colors ${
                        refreshMode === m ? 'bg-white text-[#07080b]' : 'text-zinc-400 hover:text-white'
                      }`}
                    >
                      {m === '60' ? '60Hz' : m}
                    </button>
                  ))}
                </div>
              </section>
            )}
          </div>
        )}

        {section === 'playback' && playerPrefs && (
          <div className="space-y-4">
            <section className="bc-surface rounded-2xl p-4 space-y-3">
              <p className="text-sm font-medium text-white">Default quality</p>
              <div className="grid grid-cols-4 gap-1.5 bg-white/[0.04] p-1 rounded-full">
                {QUALITIES.map((q) => (
                  <button
                    key={q}
                    type="button"
                    onClick={() => onSavePlayerPrefs({ ...playerPrefs, quality: q })}
                    className={`h-8 rounded-full text-xs font-medium uppercase ${
                      playerPrefs.quality === q ? 'bg-white text-[#07080b]' : 'text-zinc-400'
                    }`}
                  >
                    {q}
                  </button>
                ))}
              </div>
            </section>

            <section className="bc-surface rounded-2xl p-4 space-y-3">
              <p className="text-sm font-medium text-white">Playback speed</p>
              <div className="grid grid-cols-5 gap-1 bg-white/[0.04] p-1 rounded-full">
                {SPEEDS.map((s) => (
                  <button
                    key={s}
                    type="button"
                    onClick={() => onSavePlayerPrefs({ ...playerPrefs, speed: s })}
                    className={`h-8 rounded-full text-xs font-medium ${
                      playerPrefs.speed === s ? 'bg-white text-[#07080b]' : 'text-zinc-400'
                    }`}
                  >
                    {s}×
                  </button>
                ))}
              </div>
            </section>

            <section className="bc-surface rounded-2xl p-4 space-y-3.5">
              <label className="flex items-center justify-between gap-3">
                <div>
                  <p className="text-sm text-zinc-100">Auto-play next episode</p>
                  <p className="text-xs text-zinc-400">Continue seamlessly on series & anime</p>
                </div>
                <input
                  type="checkbox"
                  checked={playerPrefs.auto_next}
                  onChange={(e) => onSavePlayerPrefs({ ...playerPrefs, auto_next: e.target.checked })}
                  className="w-5 h-5 accent-white"
                />
              </label>

              <label className="flex items-center justify-between gap-3 pt-3 border-t border-white/[0.06]">
                <div>
                  <p className="text-sm text-zinc-100">Captions</p>
                  <p className="text-xs text-zinc-400">Auto-select preferred subtitle track</p>
                </div>
                <input
                  type="checkbox"
                  checked={playerPrefs.captions_enabled}
                  onChange={(e) =>
                    onSavePlayerPrefs({ ...playerPrefs, captions_enabled: e.target.checked })
                  }
                  className="w-5 h-5 accent-white"
                />
              </label>

              <div className="pt-2 space-y-2">
                <p className="text-xs text-zinc-400">Preferred subtitle language</p>
                <div className="flex flex-wrap gap-1.5">
                  {CAPTION_LANGS.map((l) => (
                    <button
                      key={l.code || 'auto'}
                      type="button"
                      onClick={() =>
                        onSavePlayerPrefs({ ...playerPrefs, caption_language: l.code })
                      }
                      className={`h-8 px-3 rounded-full text-xs font-medium ${
                        (playerPrefs.caption_language || '') === l.code
                          ? 'bg-white text-[#07080b]'
                          : 'bg-white/[0.07] text-zinc-300'
                      }`}
                    >
                      {l.label}
                    </button>
                  ))}
                </div>
              </div>

              <div className="pt-2 space-y-2">
                <p className="text-xs text-zinc-400">Caption size</p>
                <div className="grid grid-cols-4 gap-1.5 bg-white/[0.04] p-1 rounded-full">
                  {CAPTION_SIZES.map((sz) => (
                    <button
                      key={sz}
                      type="button"
                      onClick={() => onSavePlayerPrefs({ ...playerPrefs, caption_size: sz })}
                      className={`h-8 rounded-full text-xs font-medium ${
                        playerPrefs.caption_size === sz ? 'bg-white text-[#07080b]' : 'text-zinc-400'
                      }`}
                    >
                      {sz}%
                    </button>
                  ))}
                </div>
              </div>
            </section>
          </div>
        )}

        {section === 'sources' && (
          <div className="space-y-4">
            {settings && (
              <section className="bc-surface rounded-2xl p-4 space-y-3.5">
                <div>
                  <p className="text-sm font-medium text-white">Primary provider</p>
                  <p className="text-xs text-zinc-400">Used first before adaptive fallbacks</p>
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {PROVIDERS.map((p) => {
                    const active = settings.active_provider === p
                    return (
                      <button
                        key={p}
                        type="button"
                        onClick={() => onSaveSettings(p, settings.auto_switch)}
                        className={`h-8 px-3 rounded-full text-xs font-medium transition-colors ${
                          active ? 'bg-white text-[#07080b]' : 'bg-white/[0.07] text-zinc-300'
                        }`}
                      >
                        {providerLabel(p)}
                      </button>
                    )
                  })}
                </div>
                {(['moviebox', 'fourkhdhub', 'dramachi', 'moviesdrive', 'hdhub4u', 'bollyflix', 'uhdmovies', 'addons'] as const).map((p) => (
                  <label
                    key={p}
                    className="flex items-center justify-between gap-3 pt-2 border-t border-white/[0.06]"
                  >
                    <div>
                      <p className="text-sm text-zinc-100">{providerLabel(p)}</p>
                      <p className="text-xs text-zinc-400">Hindi movies, series & anime source</p>
                    </div>
                    <input
                      type="checkbox"
                      checked={settings.provider_toggles?.[p] ?? true}
                      onChange={(e) =>
                        onSaveSettings(settings.active_provider, settings.auto_switch, {
                          ...(settings.provider_toggles ?? {}),
                          [p]: e.target.checked,
                        })
                      }
                      className="w-5 h-5 accent-white"
                    />
                  </label>
                ))}
                <label className="flex items-center justify-between gap-3 pt-2 border-t border-white/[0.06]">
                  <div>
                    <p className="text-sm text-zinc-100">Auto-switch provider</p>
                    <p className="text-xs text-zinc-400">Fallback automatically if a source fails</p>
                  </div>
                  <input
                    type="checkbox"
                    checked={settings.auto_switch}
                    onChange={(e) => onSaveSettings(settings.active_provider, e.target.checked)}
                    className="w-5 h-5 accent-white"
                  />
                </label>
                <label className="flex items-center justify-between gap-3 pt-2 border-t border-white/[0.06]">
                  <div>
                    <p className="text-sm text-zinc-100">Treat 5G as unlimited</p>
                    <p className="text-xs text-zinc-400">5G works like Wi-Fi for upgrades & warnings</p>
                  </div>
                  <input
                    type="checkbox"
                    checked={settings.treat_5g_as_unlimited ?? true}
                    onChange={(e) => onSaveSettings(settings.active_provider, settings.auto_switch, settings.provider_toggles, e.target.checked)}
                    className="w-5 h-5 accent-white"
                  />
                </label>
              </section>
            )}

            <section className="bc-surface rounded-2xl p-4 space-y-3">
              <div className="flex items-center justify-between gap-2">
                <div>
                  <p className="text-sm font-medium text-white">Torrentio & addons</p>
                  <p className="text-xs text-zinc-400">Free Stremio stream addons</p>
                </div>
                <button
                  type="button"
                  disabled={busyAddon}
                  onClick={() => handlePreset('torrentio')}
                  className="h-8 px-3 rounded-full bg-white text-[#07080b] text-xs font-semibold disabled:opacity-50"
                >
                  + Torrentio
                </button>
              </div>
              {addons.length === 0 ? (
                <p className="text-xs text-zinc-500">No addons installed.</p>
              ) : (
                <div className="space-y-1.5">
                  {addons.map((a) => (
                    <div
                      key={a.manifest_url}
                      className="px-3 py-2.5 rounded-xl bg-white/[0.04] flex items-center justify-between gap-2 text-xs"
                    >
                      <div className="min-w-0">
                        <p className="text-zinc-100 font-medium truncate">{a.name}</p>
                        <p className="text-zinc-500">{a.enabled ? 'Enabled' : 'Disabled'}</p>
                      </div>
                      <button
                        type="button"
                        onClick={() => onRemoveAddon(a.manifest_url)}
                        aria-label={`Remove ${a.name}`}
                        className="w-8 h-8 rounded-full bg-white/[0.06] flex items-center justify-center text-zinc-400 hover:text-rose-300 shrink-0"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </section>

            {/* Live playora-core SourceRouter health diagnostics */}
            <section className="bc-surface rounded-2xl p-4 space-y-3">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <Activity className="w-4 h-4 text-zinc-400" />
                  <p className="text-sm font-medium text-white">Source health</p>
                </div>
                <button
                  type="button"
                  onClick={onRefreshHealth}
                  aria-label="Refresh health"
                  className="w-8 h-8 rounded-full bg-white/[0.07] flex items-center justify-center text-zinc-300"
                >
                  <RotateCw className="w-3.5 h-3.5" />
                </button>
              </div>
              {sourceHealth.length === 0 ? (
                <p className="text-xs text-zinc-500">Tap refresh to inspect router health.</p>
              ) : (
                <div className="space-y-1.5">
                  {sourceHealth.map((h) => (
                    <div
                      key={h.provider}
                      className="px-3 py-2 rounded-xl bg-white/[0.04] flex items-center justify-between text-xs"
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        <span
                          className={`w-2 h-2 rounded-full shrink-0 ${
                            h.state === 'closed'
                              ? 'bg-white'
                              : h.state === 'half_open'
                                ? 'bg-amber-400'
                                : 'bg-rose-400'
                          }`}
                        />
                        <span className="text-zinc-200 truncate">{h.label}</span>
                      </div>
                      <span className="text-zinc-400 tabular-nums shrink-0">
                        {h.ewma_latency_ms}ms · {h.success_count} ok · {h.failure_count} fail{h.consecutive_failures > 0 ? ` · ${h.consecutive_failures} in a row` : ''}{h.cooldown_remaining_secs > 0 ? ` · cooling ${h.cooldown_remaining_secs}s` : ''}{h.last_error ? <span className="block text-rose-300/80 max-w-[180px] truncate">{h.last_error}</span> : null}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </section>
          </div>
        )}
      </div>
    )
  }

  // Main calm Settings hub
  return (
    <div className="min-h-full bg-[#07080b] px-4 pt-[max(1rem,env(safe-area-inset-top))] pb-28 space-y-5 max-w-2xl mx-auto">
      <h1 className="text-xl font-semibold tracking-tight text-white px-0.5">Settings</h1>

      {/* Grouped navigation cards */}
      <div className="bc-surface rounded-2xl divide-y divide-white/[0.06] overflow-hidden">
        <button
          type="button"
          onClick={() => setSection('display')}
          className="w-full px-4 py-3.5 flex items-center justify-between text-left active:bg-white/[0.04]"
        >
          <div className="flex items-center gap-3 min-w-0">
            <Gauge className="w-4 h-4 text-zinc-400 shrink-0" />
            <div className="min-w-0">
              <p className="text-sm font-medium text-white">Display & Performance</p>
              <p className="text-xs text-zinc-400 truncate">
                {activePerfTier === 'low' ? 'Low-Spec Mode' : 'Balanced'}
                {refreshMode ? ` · ${refreshMode === '60' ? '60Hz' : refreshMode}` : ''}
              </p>
            </div>
          </div>
          <ChevronRight className="w-4 h-4 text-zinc-500 shrink-0" />
        </button>

        <button
          type="button"
          onClick={() => setSection('playback')}
          className="w-full px-4 py-3.5 flex items-center justify-between text-left active:bg-white/[0.04]"
        >
          <div className="flex items-center gap-3 min-w-0">
            <Play className="w-4 h-4 text-zinc-400 shrink-0" />
            <div className="min-w-0">
              <p className="text-sm font-medium text-white">Playback & Subtitles</p>
              <p className="text-xs text-zinc-400 truncate">
                {playerPrefs
                  ? `${playerPrefs.quality.toUpperCase()} · ${playerPrefs.speed}× · Captions ${playerPrefs.captions_enabled ? 'on' : 'off'}`
                  : 'Quality, speed & captions'}
              </p>
            </div>
          </div>
          <ChevronRight className="w-4 h-4 text-zinc-500 shrink-0" />
        </button>

        <button
          type="button"
          onClick={() => {
            setSection('sources')
            onRefreshHealth()
          }}
          className="w-full px-4 py-3.5 flex items-center justify-between text-left active:bg-white/[0.04]"
        >
          <div className="flex items-center gap-3 min-w-0">
            <Layers className="w-4 h-4 text-zinc-400 shrink-0" />
            <div className="min-w-0">
              <p className="text-sm font-medium text-white">Sources & Addons</p>
              <p className="text-xs text-zinc-400 truncate">
                {settings ? providerLabel(settings.active_provider) : 'Providers'} · {addons.length} addon{addons.length === 1 ? '' : 's'}
              </p>
            </div>
          </div>
          <ChevronRight className="w-4 h-4 text-zinc-500 shrink-0" />
        </button>
      </div>

      {/* Storage & Data */}
      <div className="space-y-2">
        <SectionHeader icon={HardDrive} title="Storage" />
        <div className="bc-surface rounded-2xl divide-y divide-white/[0.06] overflow-hidden">
          {settings?.download_dir && (
            <div className="px-4 py-3">
              <p className="text-xs text-zinc-400">Download folder</p>
              <p className="text-xs text-zinc-200 truncate mt-0.5">
                {folderDisplayName(settings.download_dir)}
              </p>
            </div>
          )}
        </div>
      </div>

      {/* Updates & About */}
      <div className="space-y-2">
        <SectionHeader icon={Download} title="App" />
        {IS_PREVIEW_BUILD ? (
          <PreviewUpdater showToast={showToast} />
        ) : (
        <div className="bc-surface rounded-2xl px-4 py-3.5 flex items-center justify-between gap-3">
          <div className="min-w-0">
            <p className="text-sm font-medium text-white">Updates</p>
            <p className="text-xs text-zinc-400 truncate">
              {updateInfo?.update_available
                ? `v${updateInfo.latest_version} available`
                : updateInfo
                  ? `Up to date · v${updateInfo.current_version}`
                  : 'Playora Mobile · v1.2.0'}
            </p>
          </div>
          {updateInfo?.update_available ? (
            <button
              type="button"
              onClick={onInstallUpdate}
              className="h-9 px-4 rounded-full bg-white text-[#07080b] text-xs font-semibold shrink-0"
            >
              Update
            </button>
          ) : (
            <button
              type="button"
              disabled={checkingUpdate}
              onClick={onCheckUpdate}
              className="h-9 px-4 rounded-full bg-white/[0.08] text-xs text-white font-medium shrink-0 disabled:opacity-50"
            >
              {checkingUpdate ? 'Checking…' : 'Check'}
            </button>
          )}
        </div>
        )}
        <p className="text-center text-xs text-zinc-500 pt-1">
          Playora Mobile · playora-core · Wyzie requires an API key (sub.wyzie.io/redeem)
        </p>
      </div>
    </div>
  )
}
