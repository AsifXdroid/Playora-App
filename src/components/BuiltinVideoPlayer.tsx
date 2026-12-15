import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { getCurrentWindow } from '@tauri-apps/api/window'
import Hls from 'hls.js'
import { MediaPlayer, type MediaPlayerClass } from 'dashjs'
import {
  ArrowLeft,
  Captions,
  ExternalLink,
  Maximize,
  Minimize,
  Pause,
  PictureInPicture2,
  Play,
  RotateCcw,
  RotateCw,
  Settings2,
  SkipBack,
  SkipForward,
  Sliders,
  Volume2,
  VolumeX,
} from 'lucide-react'
import { AnimatePresence, motion } from 'framer-motion'
import {
  builtinMpvCommand,
  builtinMpvState,
  type BuiltinPlayPayload,
  type BuiltinQualityOption,
  type PlayerPrefs,
  saveWatchProgress,
} from '../api/moviebox'
import { GlassCard } from './liquid-glass/glass-card'
import popcornLogo from '../assets/popcorn-logo.webp'

// The app's standard pop-in (same values as SPRING_SOFT in App.tsx):
// every popup, sheet and bar in the app opens this way, including the
// player settings panel (item 14).
const POP_SPRING = { type: 'spring' as const, stiffness: 360, damping: 32, mass: 0.85 }

export interface BuiltinPlayerCustomConfig {
  accent: 'playora' | 'white' | 'sky' | 'amber' | 'rose'
  surface: 'glass' | 'minimal' | 'solid'
  seekStep: 5 | 10 | 15 | 30
  autoHideMs: 2500 | 4000 | 6000
  aspectMode: 'contain' | 'cover' | 'fill'
  brightness: number
  contrast: number
  saturation: number
  subTheme: 'default' | 'yellow' | 'boxed' | 'cinema'
  subScale: number
  subBottomPx: number
  /** Last audio language the user picked by hand (e.g. "eng"); the
   * player prefers it on the next title. Null = Hindi default. */
  preferredAudioLang: string | null
}

// Playora's brand red — same #FF3B30 as the resume-play button and
// confirm buttons across the app.
const DEFAULT_CUSTOM_CONFIG: BuiltinPlayerCustomConfig = {
  accent: 'playora',
  surface: 'glass',
  seekStep: 10,
  autoHideMs: 4000,
  aspectMode: 'contain',
  brightness: 100,
  contrast: 100,
  saturation: 100,
  subTheme: 'default',
  subScale: 100,
  subBottomPx: 76,
  preferredAudioLang: null,
}

const ACCENT_HEX: Record<BuiltinPlayerCustomConfig['accent'], string> = {
  playora: '#FF3B30',
  white: '#FFFFFF',
  sky: '#38BDF8',
  amber: '#FBBF24',
  rose: '#FB7185',
}

// Plain-words message when a format needs FFmpeg and it is not
// available (no bundled copy, none on PATH). Shown by the player
// from the probe result — never a bare spinner or a silent 503.
const FFMPEG_MISSING_MSG =
  'This video format needs FFmpeg to play, and FFmpeg is not installed on this computer. Install FFmpeg, or open it in MPV instead.'

// Same wording as the mpv "player didn't start" path in App.tsx:
// shown by the builtin watchdog when ~30 s pass with no data at all.
const PLAYER_DIDNT_START_MSG =
  'The player didn’t start — check your connection, then try again.'

interface ProbedTrack {
  index: number
  stream_index: number
  lang: string | null
  title: string | null
  codec: string | null
  channels: number | null
  text_supported: boolean
}

interface ProbeResponse {
  ffmpeg_available: boolean
  duration_seconds: number
  video_codec: string | null
  audio_tracks: ProbedTrack[]
  subtitle_tracks: ProbedTrack[]
}

interface AudioChoice {
  id: number
  label: string
  meta?: string
  isHindi?: boolean
}

interface QualityChoice {
  id: string
  label: string
  source: 'abr' | 'release'
  abrIndex?: number
  release?: BuiltinQualityOption
}

interface SubtitleChoice {
  id: string
  label: string
  url: string | null
  nativeIndex?: number
  /** Image subtitles (PGS/DVD/DVB) can't be rendered as text — shown
   * greyed out with a plain note instead of silently dropped. */
  disabled?: boolean
  note?: string
}

interface VttCue {
  start: number
  end: number
  text: string
}

// The player's customisation lives in the app's shared PlayerPrefs
// (builtin_player_custom JSON, saved via onUpdatePrefs) — not in its
// own localStorage key — so it syncs with Settings like every other
// player pref. Caption style/size map to the app's caption_theme /
// caption_size prefs in both directions.
function loadCustomConfig(prefs: PlayerPrefs): BuiltinPlayerCustomConfig {
  const base: BuiltinPlayerCustomConfig = {
    ...DEFAULT_CUSTOM_CONFIG,
    autoHideMs: 4000,
    subTheme: prefs.caption_theme === 'yellow' ? 'yellow' : prefs.caption_theme === 'large' ? 'boxed' : 'default',
    subScale: prefs.caption_size || 100,
  }
  try {
    const raw = prefs.builtin_player_custom
    if (!raw) return base
    const parsed = JSON.parse(raw) as Partial<BuiltinPlayerCustomConfig>
    // Green accents are gone app-wide: a stored emerald accent
    // becomes white instead of pointing at a removed key.
    if ((parsed as { accent?: string }).accent === 'emerald') parsed.accent = 'white'
    return { ...base, ...parsed }
  } catch {
    return base
  }
}

function captionThemeForSubTheme(subTheme: BuiltinPlayerCustomConfig['subTheme']): string {
  if (subTheme === 'yellow') return 'yellow'
  if (subTheme === 'boxed') return 'large'
  return 'default'
}

function formatTime(secs: number): string {
  if (!Number.isFinite(secs) || secs < 0) return '0:00'
  const total = Math.floor(secs)
  const h = Math.floor(total / 3600)
  const m = Math.floor((total % 3600) / 60)
  const s = total % 60
  if (h > 0) {
    return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
  }
  return `${m}:${String(s).padStart(2, '0')}`
}

function parseVttTimestamp(raw: string): number {
  const clean = raw.trim().replace(',', '.')
  const parts = clean.split(':').map((p) => Number(p))
  if (parts.some((n) => Number.isNaN(n))) return 0
  if (parts.length === 3) return parts[0] * 3600 + parts[1] * 60 + parts[2]
  if (parts.length === 2) return parts[0] * 60 + parts[1]
  return parts[0] || 0
}

function parseWebVtt(raw: string): VttCue[] {
  const cues: VttCue[] = []
  const lines = raw.replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n')
  let i = 0
  while (i < lines.length) {
    const line = lines[i].trim()
    if (line.includes('-->')) {
      const [startRaw, endRaw] = line.split('-->').map((s) => s.trim().split(/\s+/)[0])
      const start = parseVttTimestamp(startRaw)
      const end = parseVttTimestamp(endRaw)
      i++
      const textLines: string[] = []
      while (i < lines.length && lines[i].trim() !== '') {
        textLines.push(lines[i].replace(/<[^>]+>/g, ''))
        i++
      }
      const text = textLines.join('\n').trim()
      if (text && end > start) {
        cues.push({ start, end, text })
      }
    } else {
      i++
    }
  }
  return cues
}

function formatTrackLabel(lang: string | null, title: string | null, fallback: string): string {
  let langName = lang || ''
  if (langName) {
    try {
      langName = new Intl.DisplayNames(['en'], { type: 'language' }).of(langName) || langName
    } catch {
      // Keep raw tag when DisplayNames doesn't recognize 3-letter ISO-639-2 codes
    }
  }
  if (title && langName && !title.toLowerCase().includes(langName.toLowerCase())) {
    return `${langName} (${title})`
  }
  return title || langName || fallback
}

// Playora glass surface: the kit's GlassCard (the same premium glass
// as the menus, nav and toasts) for the big bars and popovers when the
// glass surface is picked; the plain dark surfaces otherwise.
// Defined at module level (not inside the component) so React
// keeps the same component identity across renders — otherwise the
// bar would remount on every timeupdate.
const PlayerBar: React.FC<{
  surface: BuiltinPlayerCustomConfig['surface']
  nativeVideo?: boolean
  radius?: number
  className?: string
  children: React.ReactNode
}> = ({ surface, nativeVideo = false, radius = 999, className = '', children }) => {
  if (surface === 'glass' && !nativeVideo) {
    return (
      <GlassCard
        className={`${radius >= 100 ? 'rounded-full' : 'rounded-[18px]'} ${className}`}
      >
        {children}
      </GlassCard>
    )
  }
  const fallback =
    surface === 'glass'
      ? 'bg-[#0B0D12]/72 backdrop-blur-lg border border-white/15 shadow-[0_18px_48px_rgba(0,0,0,0.65)]'
      : surface === 'solid'
        ? 'bg-[#0C0E12]/95 border border-white/15'
        : 'bg-black/45 backdrop-blur-md border border-white/10'
  return (
    <div className={`${radius >= 100 ? 'rounded-full' : 'rounded-[18px]'} ${fallback} ${className}`}>
      {children}
    </div>
  )
}

interface BuiltinVideoPlayerProps {
  session: BuiltinPlayPayload
  playerPrefs: PlayerPrefs
  hasMpvFallback: boolean
  onClose: () => void
  onNextEpisode?: () => void
  onPrevEpisode?: () => void
  onFallbackMpv?: () => void
  onUpdatePrefs?: (patch: Partial<PlayerPrefs>) => void
  onProgressSaved?: () => void
}

export const BuiltinVideoPlayer: React.FC<BuiltinVideoPlayerProps> = ({
  session,
  playerPrefs,
  hasMpvFallback,
  onClose,
  onNextEpisode,
  onPrevEpisode,
  onFallbackMpv,
  onUpdatePrefs,
  onProgressSaved,
}) => {
  const isLibmpv = session.backend === 'libmpv'
  const eofHandledRef = useRef(false)
  const containerRef = useRef<HTMLDivElement | null>(null)
  const videoRef = useRef<HTMLVideoElement | null>(null)
  const hlsRef = useRef<Hls | null>(null)
  // Fatal hls.js network errors retried so far for the current load.
  // Uncapped startLoad() retries spin forever on a dead stream.
  const hlsNetRetriesRef = useRef(0)
  const dashRef = useRef<MediaPlayerClass | null>(null)
  const audioCtxRef = useRef<AudioContext | null>(null)
  const gainNodeRef = useRef<GainNode | null>(null)
  const sourceNodeRef = useRef<MediaElementAudioSourceNode | null>(null)

  const [custom, setCustom] = useState<BuiltinPlayerCustomConfig>(() => loadCustomConfig(playerPrefs))
  const updateCustom = useCallback(
    (patch: Partial<BuiltinPlayerCustomConfig>) => {
      setCustom((prev) => {
        const next = { ...prev, ...patch }
        // Persist into the shared PlayerPrefs (debounced save in App)
        // and keep the app's caption prefs in sync with the player's
        // caption style/size, so Settings and player never disagree.
        const prefsPatch: Partial<PlayerPrefs> = {
          builtin_player_custom: JSON.stringify(next),
        }
        if (patch.subTheme !== undefined) {
          prefsPatch.caption_theme = captionThemeForSubTheme(next.subTheme)
        }
        if (patch.subScale !== undefined) {
          prefsPatch.caption_size = next.subScale
        }
        onUpdatePrefs?.(prefsPatch)
        return next
      })
    },
    [onUpdatePrefs],
  )

  // Active source (can switch when user picks a release quality)
  const [activeStreamUrl, setActiveStreamUrl] = useState(session.stream_url)
  const [activeRemuxUrl, setActiveRemuxUrl] = useState(session.remux_url)
  const [activeProbeUrl, setActiveProbeUrl] = useState(session.probe_url)
  const [activeSubTrackBase, setActiveSubTrackBase] = useState(session.sub_track_base)
  const [activeKind, setActiveKind] = useState<'hls' | 'dash' | 'video' | 'remux'>(session.stream_kind)
  const [useTranscodeVideo, setUseTranscodeVideo] = useState(false)
  const [remuxOffset, setRemuxOffset] = useState(0)
  const [remuxAudioIdx, setRemuxAudioIdx] = useState(0)
  const [remuxReloadNonce, setRemuxReloadNonce] = useState(0)

  // Playback state
  const [playing, setPlaying] = useState(false)
  const [buffering, setBuffering] = useState(true)
  const [currentTime, setCurrentTime] = useState(session.resume_seconds || 0)
  const [duration, setDuration] = useState(0)
  const [bufferedEnd, setBufferedEnd] = useState(0)
  // Volume 0–200: 100 and below is plain video.volume; above 100 is
  // the boost. The boost part persists as the shared volume_boost_pct
  // pref (100 = off); the rest persists as the plain volume pref.
  const [volumePct, setVolumePct] = useState(() =>
    (playerPrefs.volume_boost_pct ?? 100) > 100
      ? playerPrefs.volume_boost_pct
      : Math.round((playerPrefs.volume ?? 1) * 100),
  )
  const [muted, setMuted] = useState(false)
  const [speed, setSpeed] = useState(() => playerPrefs.speed || 1)
  const [isFullscreen, setIsFullscreen] = useState(false)
  const [errorMsg, setErrorMsg] = useState<string | null>(null)
  const [modeNote, setModeNote] = useState<string | null>(null)
  // Watchdog state: whether this error came from the "no data at
  // all" timer (Retry / Dismiss, like the mpv path), and whether any
  // data has arrived since the current engine attach.
  const [startFailed, setStartFailed] = useState(false)
  const [hasData, setHasData] = useState(false)
  const hasDataRef = useRef(false)
  const markDataReceived = useCallback(() => {
    if (!hasDataRef.current) {
      hasDataRef.current = true
      setHasData(true)
    }
  }, [])

  // UI visibility & menus
  const [controlsVisible, setControlsVisible] = useState(true)
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [settingsTab, setSettingsTab] = useState<'playback' | 'tracks' | 'customize'>('playback')
  const [seekHud, setSeekHud] = useState<string | null>(null)
  const [hoverTime, setHoverTime] = useState<{ x: number; time: number } | null>(null)
  const [autoNextCountdown, setAutoNextCountdown] = useState<number | null>(null)

  // Tracks & qualities
  const [probed, setProbed] = useState<ProbeResponse | null>(null)
  const [abrQualities, setAbrQualities] = useState<QualityChoice[]>([])
  const [selectedQualityId, setSelectedQualityId] = useState<string>('auto')
  const [audioChoices, setAudioChoices] = useState<AudioChoice[]>([])
  const [selectedAudioId, setSelectedAudioId] = useState<number>(0)
  const [subtitleChoices, setSubtitleChoices] = useState<SubtitleChoice[]>([])
  const [selectedSubId, setSelectedSubId] = useState<string>(
    session.subtitle_url ? 'ext-0' : 'off',
  )
  const [captionsEnabled, setCaptionsEnabled] = useState<boolean>(playerPrefs.captions_enabled)
  const [vttCues, setVttCues] = useState<VttCue[]>([])
  const [nativeCueText, setNativeCueText] = useState<string>('')

  const hideTimerRef = useRef<number | null>(null)
  const seekHudTimerRef = useRef<number | null>(null)
  const lastSavedPosRef = useRef<number>(0)
  const resumeAppliedRef = useRef<boolean>(false)
  const clickTimerRef = useRef<number | null>(null)

  const displayTime = activeKind === 'remux' ? remuxOffset + currentTime : currentTime
  const totalDuration = useMemo(() => {
    if (activeKind === 'remux') {
      return probed && probed.duration_seconds > 0 ? probed.duration_seconds : duration
    }
    return duration > 0 ? duration : probed?.duration_seconds || 0
  }, [activeKind, duration, probed])

  // Reset per-session state whenever session_id changes
  useEffect(() => {
    setActiveStreamUrl(session.stream_url)
    setActiveRemuxUrl(session.remux_url)
    setActiveProbeUrl(session.probe_url)
    setActiveSubTrackBase(session.sub_track_base)
    setActiveKind(session.stream_kind)
    setUseTranscodeVideo(false)
    setRemuxOffset(session.stream_kind === 'remux' && session.resume_seconds > 0 ? session.resume_seconds : 0)
    setRemuxAudioIdx(0)
    setRemuxReloadNonce(0)
    setErrorMsg(null)
    setModeNote(null)
    setStartFailed(false)
    hasDataRef.current = false
    setHasData(false)
    hlsNetRetriesRef.current = 0
    setBuffering(true)
    setCurrentTime(session.resume_seconds || 0)
    setDuration(0)
    setBufferedEnd(0)
    setProbed(null)
    setAbrQualities([])
    setSelectedQualityId('auto')
    setAudioChoices([])
    setSelectedAudioId(0)
    setAutoNextCountdown(null)
    resumeAppliedRef.current = false
    lastSavedPosRef.current = 0
    setSelectedSubId(session.subtitle_url ? 'ext-0' : 'off')
    setVttCues([])
    setNativeCueText('')
    containerRef.current?.focus()
  }, [session])

  // Persist watch progress helper
  const persistProgress = useCallback(
    (force = false) => {
      if (session.is_live || !session.subject_id) return
      const pos = Math.floor(displayTime)
      const dur = Math.floor(totalDuration)
      if (pos <= 0) return
      if (!force && Math.abs(pos - lastSavedPosRef.current) < 10) return
      lastSavedPosRef.current = pos
      void saveWatchProgress(
        session.provider,
        session.subject_id,
        session.season,
        session.episode,
        pos,
        dur,
        session.title,
      )
        .then(() => {
          if (force) onProgressSaved?.()
        })
        .catch(() => {})
    },
    [displayTime, onProgressSaved, session, totalDuration],
  )

  // Save final progress on unmount
  useEffect(() => {
    return () => {
      persistProgress(true)
    }
  }, [persistProgress])

  // Probe stream metadata (duration, MKV audio/sub tracks) via ffprobe endpoint
  useEffect(() => {
    if (isLibmpv || !activeProbeUrl || session.is_live) return
    let cancelled = false
    fetch(activeProbeUrl)
      .then((r) => (r.ok ? r.json() : null))
      .then((data: ProbeResponse | null) => {
        if (cancelled || !data) return
        setProbed(data)
        if (data.audio_tracks.length > 0 && activeKind === 'remux') {
          setAudioChoices(
            data.audio_tracks.map((t) => ({
              id: t.index,
              label: formatTrackLabel(t.lang, t.title, `Track ${t.index + 1}`),
              meta: [t.codec?.toUpperCase(), t.channels ? (t.channels >= 6 ? '5.1' : `${t.channels}ch`) : null]
                .filter(Boolean)
                .join(' · '),
              isHindi: ['hin', 'hi'].includes((t.lang || '').toLowerCase()),
            })),
          )
          // Auto-prefer the language the user picked by hand before,
          // else Hindi (Playora's default), else the first track.
          const preferred = data.audio_tracks.find(
            (t) =>
              custom.preferredAudioLang &&
              (t.lang || '').toLowerCase() === custom.preferredAudioLang.toLowerCase(),
          )
          const hin = data.audio_tracks.find((t) =>
            ['hin', 'hi'].includes((t.lang || '').toLowerCase()),
          )
          const pick = preferred ?? hin
          if (pick && pick.index !== 0) {
            setSelectedAudioId(pick.index)
            setRemuxOffset((prev) => prev + Math.floor(videoRef.current?.currentTime || 0))
            setRemuxAudioIdx(pick.index)
          }
        }
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [activeProbeUrl, activeKind, session.is_live])

  // Build subtitle track list (external + probed embedded tracks).
  // Image subtitles (PGS/DVD/DVB) cannot be rendered as text in a
  // WebView — they stay listed, greyed out, with a plain note and a
  // pointer to MPV, instead of silently disappearing.
  useEffect(() => {
    const list: SubtitleChoice[] = []
    if (session.subtitle_url) {
      list.push({ id: 'ext-0', label: 'External Subtitles', url: session.subtitle_url })
    }
    if (probed && activeSubTrackBase) {
      for (const st of probed.subtitle_tracks) {
        if (!st.text_supported) {
          list.push({
            id: `emb-${st.index}`,
            label: formatTrackLabel(st.lang, st.title, `Subtitle ${st.index + 1}`),
            url: null,
            disabled: true,
            note: 'Image subtitles — shown in MPV only',
          })
          continue
        }
        list.push({
          id: `emb-${st.index}`,
          label: formatTrackLabel(st.lang, st.title, `Subtitle ${st.index + 1}`),
          url: `${activeSubTrackBase}/${st.index}.vtt`,
        })
      }
    }
    setSubtitleChoices(list)
  }, [probed, activeSubTrackBase, session.subtitle_url])

  // Fetch active WebVTT cues for custom React subtitle rendering
  useEffect(() => {
    if (!captionsEnabled || selectedSubId === 'off') {
      setVttCues([])
      return
    }
    const chosen = subtitleChoices.find((s) => s.id === selectedSubId)
    if (!chosen?.url) {
      setVttCues([])
      return
    }
    let cancelled = false
    fetch(chosen.url)
      .then((r) => (r.ok ? r.text() : ''))
      .then((txt) => {
        if (!cancelled && txt) {
          setVttCues(parseWebVtt(txt))
        }
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [captionsEnabled, selectedSubId, subtitleChoices])

  // Auto-hide controls timer
  const bumpControls = useCallback(() => {
    setControlsVisible(true)
    if (hideTimerRef.current) window.clearTimeout(hideTimerRef.current)
    if (settingsOpen || !playing) return
    hideTimerRef.current = window.setTimeout(() => {
      setControlsVisible(false)
    }, custom.autoHideMs)
  }, [custom.autoHideMs, playing, settingsOpen])

  useEffect(() => {
    if (!playing || settingsOpen) {
      setControlsVisible(true)
      if (hideTimerRef.current) window.clearTimeout(hideTimerRef.current)
    } else {
      bumpControls()
    }
  }, [playing, settingsOpen, bumpControls])

  // Persist a volume change (0–200) into the shared prefs: the plain
  // part as volume, the boost part as volume_boost_pct (100 = off).
  const commitVolume = useCallback(
    (pct: number) => {
      const clamped = Math.max(0, Math.min(200, pct))
      onUpdatePrefs?.({
        volume: Math.min(clamped, 100) / 100,
        volume_boost_pct: Math.max(clamped, 100),
      })
    },
    [onUpdatePrefs],
  )

  const setVolume = useCallback(
    (pct: number) => {
      const clamped = Math.max(0, Math.min(200, pct))
      setMuted(false)
      setVolumePct(clamped)
      commitVolume(clamped)
    },
    [commitVolume],
  )

  // Apply volume & WebAudio gain boost (0..200%). The gain graph only
  // runs while the volume is above 100%: at 100 or below the source
  // routes straight to the speakers, so no WebAudio work runs for
  // normal listening at all.
  useEffect(() => {
    if (isLibmpv) {
      const clampedPct = Math.max(0, Math.min(200, volumePct))
      void builtinMpvCommand('set_volume', clampedPct).catch(() => {})
      void builtinMpvCommand('set_mute', muted).catch(() => {})
      return
    }
    const video = videoRef.current
    if (!video) return
    const clampedPct = Math.max(0, Math.min(200, volumePct))
    video.muted = muted || clampedPct === 0
    if (clampedPct <= 100) {
      video.volume = clampedPct / 100
      try {
        const ctx = audioCtxRef.current
        const src = sourceNodeRef.current
        const gain = gainNodeRef.current
        if (ctx && src && gain) {
          if (ctx.state === 'suspended') {
            void ctx.resume()
          }
          src.disconnect()
          src.connect(ctx.destination)
        }
      } catch {
        // Routing already direct — nothing to change
      }
    } else {
      video.volume = 1
      try {
        if (!audioCtxRef.current) {
          const ctx = new AudioContext()
          const src = ctx.createMediaElementSource(video)
          const gain = ctx.createGain()
          src.connect(gain)
          gain.connect(ctx.destination)
          audioCtxRef.current = ctx
          sourceNodeRef.current = src
          gainNodeRef.current = gain
        }
        if (audioCtxRef.current.state === 'suspended') {
          void audioCtxRef.current.resume()
        }
        const src = sourceNodeRef.current
        const gain = gainNodeRef.current
        if (src && gain) {
          try {
            src.disconnect()
          } catch {
            // Already disconnected
          }
          src.connect(gain)
          gain.gain.value = clampedPct / 100
        }
      } catch {
        // Fallback if WebAudio blocked on this stream
      }
    }
  }, [isLibmpv, volumePct, muted])

  // Apply playback speed
  useEffect(() => {
    if (isLibmpv) {
      void builtinMpvCommand('set_speed', speed).catch(() => {})
      return
    }
    if (videoRef.current) {
      videoRef.current.playbackRate = speed
    }
  }, [isLibmpv, speed])

  // Sync subtitle selection & visibility to libmpv
  useEffect(() => {
    if (!isLibmpv) return
    if (!captionsEnabled || selectedSubId === 'off') {
      void builtinMpvCommand('set_sub_visible', false).catch(() => {})
      return
    }
    void builtinMpvCommand('set_sub_visible', true).catch(() => {})
    if (selectedSubId.startsWith('mpv-')) {
      const sid = Number.parseInt(selectedSubId.slice(4), 10)
      if (Number.isFinite(sid)) {
        void builtinMpvCommand('set_subtitle', sid).catch(() => {})
      }
    }
  }, [isLibmpv, captionsEnabled, selectedSubId])

  // Sync Fit/Zoom/Fill and video color sliders to libmpv
  useEffect(() => {
    if (!isLibmpv) return
    void builtinMpvCommand('set_aspect', custom.aspectMode).catch(() => {})
  }, [isLibmpv, custom.aspectMode])

  useEffect(() => {
    if (!isLibmpv) return
    void builtinMpvCommand('set_color', {
      brightness: custom.brightness,
      contrast: custom.contrast,
      saturation: custom.saturation,
    }).catch(() => {})
  }, [isLibmpv, custom.brightness, custom.contrast, custom.saturation])

  // Track OS / DOM fullscreen changes
  useEffect(() => {
    const onFs = () => setIsFullscreen(Boolean(document.fullscreenElement))
    document.addEventListener('fullscreenchange', onFs)
    getCurrentWindow()
      .isFullscreen()
      .then(setIsFullscreen)
      .catch(() => {})
    return () => document.removeEventListener('fullscreenchange', onFs)
  }, [])

  // Attach playback engine (libmpv GLArea OR hls.js / dash.js / native <video> / ffmpeg remux)
  useEffect(() => {
    if (isLibmpv) {
      eofHandledRef.current = false
      setErrorMsg(null)
      setBuffering(true)
      setStartFailed(false)
      hasDataRef.current = false
      setHasData(false)

      let cancelled = false
      let lastAudioSig = ''
      let lastSubSig = ''
      const poll = async () => {
        try {
          const st = await builtinMpvState()
          if (cancelled) return
          setPlaying(!st.paused)
          setBuffering(st.buffering)
          setCurrentTime(st.position)
          if (st.duration > 0) setDuration(st.duration)
          if (st.position > 0) markDataReceived()
          if (st.error) {
            setErrorMsg(st.error)
            setBuffering(false)
          }
          if (st.audio_tracks.length > 0) {
            const audioSig = st.audio_tracks.map((t) => `${t.id}:${t.title}:${t.lang}`).join('|')
            if (audioSig !== lastAudioSig) {
              lastAudioSig = audioSig
              setAudioChoices(
                st.audio_tracks.map((t) => ({
                  id: t.id,
                  label: t.title,
                  meta: t.lang ? t.lang.toUpperCase() : undefined,
                  isHindi: ['hin', 'hi'].includes(t.lang.toLowerCase()),
                })),
              )
            }
            if (st.current_aid !== null) setSelectedAudioId(st.current_aid)
          }
          if (st.subtitle_tracks.length > 0) {
            const subSig = st.subtitle_tracks.map((t) => `${t.id}:${t.title}:${t.lang}`).join('|')
            if (subSig !== lastSubSig) {
              lastSubSig = subSig
              setSubtitleChoices(
                st.subtitle_tracks.map((t) => ({
                  id: `mpv-${t.id}`,
                  label: t.title,
                  url: null,
                })),
              )
            }
            if (st.current_sid !== null && st.sub_visible) {
              setSelectedSubId(`mpv-${st.current_sid}`)
            }
          }
          if (st.eof && !eofHandledRef.current) {
            eofHandledRef.current = true
            setPlaying(false)
            persistProgress(true)
            if (session.auto_next && session.next_season && session.next_episode && onNextEpisode) {
              setAutoNextCountdown(10)
            }
          } else if (!st.paused && st.position > 0) {
            persistProgress(false)
          }
        } catch {
          // Ignore transient poll failures
        }
      }
      void poll()
      const timer = window.setInterval(() => void poll(), 250)
      return () => {
        cancelled = true
        window.clearInterval(timer)
      }
    }

    const video = videoRef.current
    if (!video) return

    // Clean up previous engines
    if (hlsRef.current) {
      hlsRef.current.destroy()
      hlsRef.current = null
    }
    if (dashRef.current) {
      dashRef.current.reset()
      dashRef.current = null
    }

    setErrorMsg(null)
    setBuffering(true)
    // New attempt, new watchdog window: a seek / audio switch /
    // remux fallback that hangs must surface an error too.
    setStartFailed(false)
    hasDataRef.current = false
    setHasData(false)
    hlsNetRetriesRef.current = 0

    const tryRemuxFallback = (reason: string) => {
      // No ffmpeg at all: a remux cannot work, so say so plainly
      // instead of spinning into a 503 and a confusing error.
      if (probed && probed.ffmpeg_available === false) {
        setErrorMsg(FFMPEG_MISSING_MSG)
        setBuffering(false)
        return false
      }
      if (activeKind !== 'remux' && activeRemuxUrl) {
        setModeNote(reason)
        setRemuxOffset(Math.floor(video.currentTime || session.resume_seconds || 0))
        setActiveKind('remux')
        return true
      }
      if (activeKind === 'remux' && !useTranscodeVideo) {
        setModeNote('Transcoding video to H.264 for compatibility…')
        setUseTranscodeVideo(true)
        return true
      }
      return false
    }

    if (activeKind === 'hls') {
      if (Hls.isSupported()) {
        const hls = new Hls({
          enableWorker: true,
          lowLatencyMode: session.is_live,
          backBufferLength: 60,
        })
        hlsRef.current = hls
        hls.loadSource(activeStreamUrl)
        hls.attachMedia(video)

        hls.on(Hls.Events.MANIFEST_PARSED, () => {
          const levels = hls.levels.map((lvl, idx) => ({
            id: `abr-${idx}`,
            label: lvl.height ? `${lvl.height}p` : `${Math.round(lvl.bitrate / 1000)}k`,
            source: 'abr' as const,
            abrIndex: idx,
          }))
          setAbrQualities(levels)
          if (hls.audioTracks.length > 0) {
            setAudioChoices(
              hls.audioTracks.map((t, idx) => ({
                id: idx,
                label: t.name || t.lang || `Audio ${idx + 1}`,
                isHindi: ['hin', 'hi'].includes((t.lang || '').toLowerCase()),
              })),
            )
            setSelectedAudioId(hls.audioTrack)
          }
          if (!resumeAppliedRef.current && session.resume_seconds > 0 && !session.is_live) {
            resumeAppliedRef.current = true
            video.currentTime = session.resume_seconds
          }
          void video.play().catch(() => {})
        })

        hls.on(Hls.Events.AUDIO_TRACK_SWITCHED, (_, data) => {
          setSelectedAudioId(data.id)
        })

        hls.on(Hls.Events.ERROR, (_, data) => {
          if (!data.fatal) return
          if (data.type === Hls.ErrorTypes.NETWORK_ERROR) {
            // Uncapped startLoad() retries spin forever on a dead
            // stream (the player never errors, the loader never
            // stops). Three tries, then the remux fallback, then a
            // plain error — same shape as the other fatal branches.
            if (hlsNetRetriesRef.current < 3) {
              hlsNetRetriesRef.current += 1
              hls.startLoad()
            } else if (probed && probed.ffmpeg_available === false) {
              setErrorMsg(FFMPEG_MISSING_MSG)
              setBuffering(false)
            } else if (!tryRemuxFallback('Switched to FFmpeg compatibility stream')) {
              setErrorMsg('The video stream could not be loaded — check your connection, then try again.')
              setBuffering(false)
            }
          } else if (data.type === Hls.ErrorTypes.MEDIA_ERROR) {
            hls.recoverMediaError()
          } else if (!tryRemuxFallback('Switched to FFmpeg compatibility stream')) {
            setErrorMsg(`HLS playback error (${data.details})`)
            setBuffering(false)
          }
        })
      } else if (video.canPlayType('application/vnd.apple.mpegurl')) {
        video.src = activeStreamUrl
        void video.play().catch(() => {})
      } else if (!tryRemuxFallback('Playing HLS via FFmpeg compatibility stream')) {
        setErrorMsg('HLS playback is not supported in this WebView')
        setBuffering(false)
      }
    } else if (activeKind === 'dash') {
      const dash = MediaPlayer().create()
      dashRef.current = dash
      dash.initialize(video, activeStreamUrl, true)
      dash.on('streamInitialized', () => {
        const reps = dash.getRepresentationsByType('video') || []
        if (reps.length > 0) {
          setAbrQualities(
            reps.map((r, idx) => ({
              id: `abr-${idx}`,
              label: r.height ? `${r.height}p` : `${Math.round((r.bitrateInKbit || 0))}k`,
              source: 'abr' as const,
              abrIndex: idx,
            })),
          )
        }
        const aTracks = dash.getTracksFor('audio') || []
        if (aTracks.length > 0) {
          setAudioChoices(
            aTracks.map((t, idx) => ({
              id: idx,
              label: formatTrackLabel(t.lang || null, null, `Audio ${idx + 1}`),
              isHindi: ['hin', 'hi'].includes((t.lang || '').toLowerCase()),
            })),
          )
        }
        if (!resumeAppliedRef.current && session.resume_seconds > 0) {
          resumeAppliedRef.current = true
          dash.seek(session.resume_seconds)
        }
      })
      dash.on('error', () => {
        if (!tryRemuxFallback('Switched DASH stream to FFmpeg compatibility stream')) {
          setErrorMsg('MPEG-DASH playback failed')
          setBuffering(false)
        }
      })
    } else if (activeKind === 'remux') {
      if (!activeRemuxUrl) {
        setErrorMsg('FFmpeg remux endpoint unavailable')
        setBuffering(false)
        return
      }
      if (probed && probed.ffmpeg_available === false) {
        setErrorMsg(FFMPEG_MISSING_MSG)
        setBuffering(false)
        return
      }
      const params = new URLSearchParams()
      if (remuxOffset > 0) params.set('t', String(Math.floor(remuxOffset)))
      params.set('a', String(remuxAudioIdx))
      // Tell the remux the selected track's codec: AAC is copied
      // as-is (no re-encode, no channel loss); anything else is
      // re-encoded to AAC keeping the source channels.
      const audioCodec = probed?.audio_tracks[remuxAudioIdx]?.codec
      if (audioCodec) params.set('ac', audioCodec)
      if (useTranscodeVideo) params.set('v', 'h264')
      video.src = `${activeRemuxUrl}?${params.toString()}`
      video.load()
      void video.play().catch(() => {})
    } else {
      // Direct MP4 / WebM
      video.src = activeStreamUrl
      video.load()
      void video.play().catch(() => {})
    }

    return () => {
      if (hlsRef.current) {
        hlsRef.current.destroy()
        hlsRef.current = null
      }
      if (dashRef.current) {
        dashRef.current.reset()
        dashRef.current = null
      }
      video.removeAttribute('src')
      video.load()
    }
  }, [
    activeKind,
    activeStreamUrl,
    activeRemuxUrl,
    remuxOffset,
    remuxAudioIdx,
    remuxReloadNonce,
    useTranscodeVideo,
    session.is_live,
    session.resume_seconds,
    // NOTE: `probed` is intentionally NOT a dep — re-running this
    // engine when the probe arrives would destroy and restart the
    // stream. The probe is read from the closure at attach time; the
    // video-error handler (recreated each render) reads fresh probe
    // state for the ffmpeg-missing case.
  ])

  // Never spin forever: if the player mounts (or restarts after a
  // seek / audio switch / remux fallback) and ~30 s pass with no data
  // at all — no canPlay, no playback, no time advancing — say so
  // plainly with Retry / Dismiss. Mirrors the 30 s mpv "player
  // didn't start" timer in App.tsx, which only runs when
  // player !== 'builtin'. Re-arms on every attach (deps below match
  // the attach effect's attempt-changing deps).
  useEffect(() => {
    if (hasData || errorMsg) return
    const timer = window.setTimeout(() => {
      if (hasDataRef.current) return
      setStartFailed(true)
      setErrorMsg(PLAYER_DIDNT_START_MSG)
      setBuffering(false)
    }, 30_000)
    return () => window.clearTimeout(timer)
  }, [hasData, errorMsg, activeKind, remuxOffset, remuxAudioIdx, remuxReloadNonce, useTranscodeVideo])

  // Native <video> event wiring
  const handleLoadedMetadata = () => {
    const video = videoRef.current
    if (!video) return
    if (Number.isFinite(video.duration) && video.duration > 0 && activeKind !== 'remux') {
      setDuration(video.duration)
    }
    // Metadata arrived: the stream is producing data.
    markDataReceived()
    video.playbackRate = speed
    if (
      activeKind === 'video' &&
      !resumeAppliedRef.current &&
      session.resume_seconds > 0 &&
      !session.is_live
    ) {
      resumeAppliedRef.current = true
      video.currentTime = session.resume_seconds
    }
  }

  const handleVideoError = () => {
    const video = videoRef.current
    if (!video || !video.error) return
    if (activeKind === 'video' && activeRemuxUrl) {
      if (probed && probed.ffmpeg_available === false) {
        setBuffering(false)
        setErrorMsg(FFMPEG_MISSING_MSG)
        return
      }
      setModeNote('Remuxing audio/container with FFmpeg for WebView playback…')
      setRemuxOffset(Math.floor(video.currentTime || session.resume_seconds || 0))
      setActiveKind('remux')
      return
    }
    if (activeKind === 'remux' && !useTranscodeVideo) {
      setModeNote('Transcoding video stream to H.264…')
      setUseTranscodeVideo(true)
      return
    }
    setBuffering(false)
    setErrorMsg(
      probed && probed.ffmpeg_available === false
        ? FFMPEG_MISSING_MSG
        : video.error.message ||
            'This video format could not be decoded in the built-in player (ensure ffmpeg is installed, or open in MPV).',
    )
  }

  const handleTimeUpdate = () => {
    const video = videoRef.current
    if (!video) return
    setCurrentTime(video.currentTime)
    // Time is actually advancing: data is flowing.
    if (video.currentTime > 0) markDataReceived()
    if (video.buffered.length > 0) {
      const bEnd = video.buffered.end(video.buffered.length - 1)
      setBufferedEnd(activeKind === 'remux' ? remuxOffset + bEnd : bEnd)
    }
    persistProgress(false)

    // Check native textTracks fallback (e.g. embedded HLS/DASH captions)
    if (captionsEnabled && selectedSubId === 'off' && video.textTracks.length > 0) {
      const active = Array.from(video.textTracks).find((t) => t.mode === 'showing' || t.mode === 'hidden')
      if (active?.activeCues && active.activeCues.length > 0) {
        const lines = Array.from(active.activeCues).map((c) => ('text' in c ? String((c as VTTCue).text) : ''))
        setNativeCueText(lines.filter(Boolean).join('\n'))
      } else {
        setNativeCueText('')
      }
    } else {
      setNativeCueText('')
    }
  }

  // Auto-next countdown when episode finishes
  useEffect(() => {
    if (autoNextCountdown === null) return
    if (autoNextCountdown <= 0) {
      setAutoNextCountdown(null)
      onNextEpisode?.()
      return
    }
    const timer = window.setTimeout(() => {
      setAutoNextCountdown((n) => (n !== null ? n - 1 : null))
    }, 1000)
    return () => window.clearTimeout(timer)
  }, [autoNextCountdown, onNextEpisode])

  const handleEnded = () => {
    setPlaying(false)
    persistProgress(true)
    if (session.auto_next && session.next_season && session.next_episode && onNextEpisode) {
      setAutoNextCountdown(10)
    }
  }

  // Playback actions
  const togglePlay = useCallback(() => {
    if (isLibmpv) {
      void builtinMpvCommand('toggle_pause').catch(() => {})
      if (playing) persistProgress(true)
      bumpControls()
      return
    }
    const video = videoRef.current
    if (!video) return
    if (video.paused) {
      void video.play().catch(() => {})
    } else {
      video.pause()
      persistProgress(true)
    }
    bumpControls()
  }, [bumpControls, isLibmpv, persistProgress, playing])

  const seekTo = useCallback(
    (targetSecs: number) => {
      if (session.is_live) return
      const clamped = Math.max(0, totalDuration > 0 ? Math.min(totalDuration, targetSecs) : targetSecs)
      if (isLibmpv) {
        setCurrentTime(clamped)
        void builtinMpvCommand('seek', clamped).catch(() => {})
        bumpControls()
        return
      }
      const video = videoRef.current
      if (!video) return
      if (activeKind === 'remux') {
        setBuffering(true)
        setRemuxOffset(Math.floor(clamped))
        setCurrentTime(0)
        setRemuxReloadNonce((n) => n + 1)
      } else {
        video.currentTime = clamped
        setCurrentTime(clamped)
      }
      bumpControls()
    },
    [activeKind, bumpControls, isLibmpv, session.is_live, totalDuration],
  )

  const seekRelative = useCallback(
    (delta: number) => {
      seekTo(displayTime + delta)
      setSeekHud(`${delta > 0 ? '+' : ''}${delta}s`)
      if (seekHudTimerRef.current) window.clearTimeout(seekHudTimerRef.current)
      seekHudTimerRef.current = window.setTimeout(() => setSeekHud(null), 900)
    },
    [displayTime, seekTo],
  )

  const exitFullscreenIfActive = useCallback(async () => {
    try {
      const win = getCurrentWindow()
      if (await win.isFullscreen()) {
        await win.setFullscreen(false)
      }
    } catch {
      // Non-Tauri or unsupported
    }
    if (document.fullscreenElement) {
      await document.exitFullscreen().catch(() => {})
    }
    setIsFullscreen(false)
  }, [])

  const toggleFullscreen = useCallback(async () => {
    try {
      const win = getCurrentWindow()
      const current = await win.isFullscreen()
      await win.setFullscreen(!current)
      setIsFullscreen(!current)
      return
    } catch {
      // Fallback to DOM fullscreen
    }
    const el = containerRef.current
    if (!el) return
    if (document.fullscreenElement) {
      void document.exitFullscreen().catch(() => {})
    } else {
      void el.requestFullscreen().catch(() => {})
    }
  }, [])

  const handleClose = useCallback(() => {
    void exitFullscreenIfActive()
    persistProgress(true)
    onClose()
  }, [exitFullscreenIfActive, onClose, persistProgress])

  const togglePip = useCallback(() => {
    const video = videoRef.current
    if (!video) return
    if (document.pictureInPictureElement) {
      void document.exitPictureInPicture().catch(() => {})
    } else if (document.pictureInPictureEnabled) {
      void video.requestPictureInPicture().catch(() => {})
    }
  }, [])

  // Keyboard shortcuts
  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const tag = (e.target as HTMLElement)?.tagName
    if (tag === 'INPUT' || tag === 'TEXTAREA') return
    switch (e.key) {
      case ' ':
      case 'k':
      case 'K':
        e.preventDefault()
        togglePlay()
        break
      case 'ArrowLeft':
      case 'j':
      case 'J':
        e.preventDefault()
        seekRelative(-custom.seekStep)
        break
      case 'ArrowRight':
      case 'l':
      case 'L':
        e.preventDefault()
        seekRelative(custom.seekStep)
        break
      case 'ArrowUp':
        e.preventDefault()
        setVolume(Math.min(200, volumePct + 10))
        break
      case 'ArrowDown':
        e.preventDefault()
        setVolume(Math.max(0, volumePct - 10))
        break
      case 'm':
      case 'M':
        e.preventDefault()
        setMuted((m) => !m)
        break
      case 'f':
      case 'F':
        e.preventDefault()
        void toggleFullscreen()
        break
      case 'c':
      case 'C':
        e.preventDefault()
        setCaptionsEnabled((c) => {
          const next = !c
          onUpdatePrefs?.({ captions_enabled: next })
          return next
        })
        break
      case '[':
        e.preventDefault()
        setSpeed((s) => Math.max(0.5, Number((s - 0.25).toFixed(2))))
        break
      case ']':
        e.preventDefault()
        setSpeed((s) => Math.min(2, Number((s + 0.25).toFixed(2))))
        break
      case 'Escape':
        if (settingsOpen) {
          e.preventDefault()
          setSettingsOpen(false)
        } else if (isFullscreen) {
          e.preventDefault()
          void exitFullscreenIfActive()
        } else {
          e.preventDefault()
          handleClose()
        }
        break
    }
  }

  // Quality options combined (ABR levels or release sources)
  const qualityChoices: QualityChoice[] = useMemo(() => {
    const choices: QualityChoice[] = [{ id: 'auto', label: 'Auto', source: 'abr', abrIndex: -1 }]
    if (abrQualities.length > 0) {
      return [...choices, ...abrQualities]
    }
    if (session.quality_options.length > 0) {
      return session.quality_options.map((q, idx) => ({
        id: `rel-${idx}-${q.label}`,
        label: q.label,
        source: 'release' as const,
        release: q,
      }))
    }
    return choices
  }, [abrQualities, session.quality_options])

  const handleSelectQuality = (q: QualityChoice) => {
    setSelectedQualityId(q.id)
    if (q.source === 'abr') {
      if (hlsRef.current) {
        hlsRef.current.currentLevel = q.abrIndex ?? -1
      } else if (dashRef.current) {
        if ((q.abrIndex ?? -1) < 0) {
          dashRef.current.updateSettings({ streaming: { abr: { autoSwitchBitrate: { video: true } } } })
        } else {
          dashRef.current.updateSettings({ streaming: { abr: { autoSwitchBitrate: { video: false } } } })
          dashRef.current.setRepresentationForTypeByIndex('video', q.abrIndex!, true)
        }
      }
      return
    }
    if (q.release) {
      if (isLibmpv) {
        void builtinMpvCommand('load_url', q.release.streamUrl).catch(() => {})
        setModeNote(`Switched quality to ${q.label}`)
        return
      }
      const pos = Math.floor(displayTime)
      resumeAppliedRef.current = false
      setActiveStreamUrl(q.release.streamUrl)
      setActiveRemuxUrl(q.release.remuxUrl)
      setActiveProbeUrl(q.release.probeUrl)
      setActiveSubTrackBase(q.release.subTrackBase)
      setActiveKind(q.release.streamKind)
      setUseTranscodeVideo(false)
      if (q.release.streamKind === 'remux') {
        setRemuxOffset(pos)
      }
      setModeNote(`Switched quality to ${q.label}`)
    }
  }

  const handleSelectAudio = (id: number) => {
    setSelectedAudioId(id)
    if (isLibmpv) {
      void builtinMpvCommand('set_audio', id).catch(() => {})
      return
    }
    // Remember a hand-picked language for the next title (Hindi is
    // the default when nothing was picked).
    const pickedLang = probed?.audio_tracks[id]?.lang ?? null
    if (pickedLang) {
      updateCustom({ preferredAudioLang: pickedLang })
    }
    if (hlsRef.current) {
      hlsRef.current.audioTrack = id
    } else if (dashRef.current) {
      const tracks = dashRef.current.getTracksFor('audio')
      if (tracks[id]) dashRef.current.setCurrentTrack(tracks[id])
    } else if (activeKind === 'remux') {
      // A remux audio switch restarts ffmpeg at the current spot —
      // it cannot be seamless. Say so while it re-buffers instead
      // of leaving a bare spinner.
      setBuffering(true)
      setModeNote('Switching audio…')
      setRemuxOffset(Math.floor(displayTime))
      setRemuxAudioIdx(id)
      setRemuxReloadNonce((n) => n + 1)
    }
  }

  // Active subtitle cue text for current displayTime
  const activeSubtitleText = useMemo(() => {
    if (!captionsEnabled) return ''
    if (selectedSubId !== 'off' && vttCues.length > 0) {
      const matches = vttCues.filter((c) => displayTime >= c.start && displayTime <= c.end)
      return matches.map((m) => m.text).join('\n')
    }
    return nativeCueText
  }, [captionsEnabled, selectedSubId, vttCues, displayTime, nativeCueText])

  // Single vs double-click on video surface
  const handleVideoSurfaceClick = (e: React.MouseEvent<HTMLVideoElement>) => {
    if (settingsOpen) {
      setSettingsOpen(false)
      return
    }
    if (e.detail === 2) {
      if (clickTimerRef.current) {
        window.clearTimeout(clickTimerRef.current)
        clickTimerRef.current = null
      }
      const rect = e.currentTarget.getBoundingClientRect()
      const isLeft = e.clientX - rect.left < rect.width / 2
      seekRelative(isLeft ? -custom.seekStep : custom.seekStep)
      return
    }
    if (clickTimerRef.current) window.clearTimeout(clickTimerRef.current)
    clickTimerRef.current = window.setTimeout(() => {
      clickTimerRef.current = null
      togglePlay()
    }, 180)
  }

  const accentColor = ACCENT_HEX[custom.accent]
  const progressPct = totalDuration > 0 ? Math.min(100, Math.max(0, (displayTime / totalDuration) * 100)) : 0
  const bufferedPct = totalDuration > 0 ? Math.min(100, Math.max(0, (bufferedEnd / totalDuration) * 100)) : 0

  const subStyleClass =
    custom.subTheme === 'yellow'
      ? 'text-[#FDE047] drop-shadow-[0_2px_4px_rgba(0,0,0,0.95)]'
      : custom.subTheme === 'boxed'
        ? 'text-white bg-black/80 px-3 py-1 rounded-lg border border-white/15'
        : custom.subTheme === 'cinema'
          ? 'text-amber-50 font-serif drop-shadow-[0_2px_6px_rgba(0,0,0,0.95)]'
          : 'text-white bg-black/50 px-2.5 py-0.5 rounded-sm drop-shadow-[0_2px_4px_rgba(0,0,0,0.9)]'

  const aspectLabel =
    custom.aspectMode === 'contain' ? 'Fit' : custom.aspectMode === 'cover' ? 'Zoom' : 'Fill'

  const cycleAspect = () => {
    const order: BuiltinPlayerCustomConfig['aspectMode'][] = ['contain', 'cover', 'fill']
    const next = order[(order.indexOf(custom.aspectMode) + 1) % order.length]
    updateCustom({ aspectMode: next })
  }

  const [scrubbing, setScrubbing] = useState(false)

  const hideCursor = playing && !controlsVisible && !settingsOpen && !errorMsg

  // What the remux does to the audio, in plain words for the Audio tab.
  // AAC is copied as-is; anything else is converted to AAC but keeps
  // its channels (5.1 stays 5.1) — never silently flattened to stereo.
  const selectedAudioTrack = probed?.audio_tracks[remuxAudioIdx]
  const audioConvertNote =
    activeKind === 'remux' && selectedAudioTrack
      ? selectedAudioTrack.codec?.toLowerCase() === 'aac'
        ? 'Audio copied as-is (AAC)'
        : `Audio converted to AAC · original ${selectedAudioTrack.codec?.toUpperCase() ?? 'unknown'}${selectedAudioTrack.channels ? (selectedAudioTrack.channels >= 6 ? ' 5.1' : ` ${selectedAudioTrack.channels}ch`) : ''}`
      : null

  return (
    <div
      ref={containerRef}
      data-builtin-player="true"
      tabIndex={0}
      onKeyDown={handleKeyDown}
      onMouseMove={bumpControls}
      onMouseLeave={() => {
        if (playing && !settingsOpen) setControlsVisible(false)
      }}
      className={`fixed inset-0 z-100 ${isLibmpv ? 'bg-transparent' : 'bg-black'} select-none outline-hidden ${
        hideCursor ? 'cursor-none' : ''
      }`}
    >
      {/* Video Element (or transparent click surface over native libmpv GLArea) */}
      {isLibmpv ? (
        <div
          onClick={(e) => handleVideoSurfaceClick(e as unknown as React.MouseEvent<HTMLVideoElement>)}
          className={`w-full h-full bg-transparent ${hideCursor ? 'cursor-none' : 'cursor-pointer'}`}
        />
      ) : (
        <video
          ref={videoRef}
          playsInline
          crossOrigin="anonymous"
          onClick={handleVideoSurfaceClick}
          onLoadedMetadata={handleLoadedMetadata}
          onTimeUpdate={handleTimeUpdate}
          onPlay={() => setPlaying(true)}
          onPause={() => {
            setPlaying(false)
            persistProgress(true)
          }}
          onWaiting={() => setBuffering(true)}
          onPlaying={() => {
            setBuffering(false)
            markDataReceived()
          }}
          onCanPlay={() => {
            setBuffering(false)
            markDataReceived()
          }}
          onEnded={handleEnded}
          onError={handleVideoError}
          style={{
            objectFit: custom.aspectMode,
            filter: `brightness(${custom.brightness}%) contrast(${custom.contrast}%) saturate(${custom.saturation}%)`,
          }}
          className={`w-full h-full bg-black ${hideCursor ? 'cursor-none' : 'cursor-pointer'}`}
        />
      )}

      {/* Top & Bottom scrim gradients when controls are visible */}
      <div
        className={`pointer-events-none absolute inset-x-0 top-0 h-28 bg-linear-to-b from-black/75 via-black/30 to-transparent transition-opacity duration-200 ${
          controlsVisible ? 'opacity-100' : 'opacity-0'
        }`}
      />
      <div
        className={`pointer-events-none absolute inset-x-0 bottom-0 h-36 bg-linear-to-t from-black/85 via-black/40 to-transparent transition-opacity duration-200 ${
          controlsVisible ? 'opacity-100' : 'opacity-0'
        }`}
      />

      {/* Custom React Subtitle Overlay */}
      {activeSubtitleText && (
        <div
          className="pointer-events-none absolute inset-x-6 flex justify-center text-center z-10"
          style={{ bottom: `${custom.subBottomPx}px` }}
        >
          <span
            className={`whitespace-pre-line font-medium leading-snug max-w-[85%] ${subStyleClass}`}
            style={{ fontSize: `${(16 * custom.subScale) / 100}px` }}
          >
            {activeSubtitleText}
          </span>
        </div>
      )}

      {/* Buffering Pill Loader */}
      {buffering && !errorMsg && (
        <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-2 z-10">
          <div className="loader" />
          {modeNote && (
            <span className="text-[11px] px-3 py-1 rounded-full bg-black/70 text-zinc-200 border border-white/10">
              {modeNote}
            </span>
          )}
        </div>
      )}

      {/* Double-click / Skip Seek HUD */}
      {seekHud && (
        <div className="pointer-events-none absolute inset-0 flex items-center justify-center z-20">
          <PlayerBar surface={custom.surface} nativeVideo={isLibmpv} className="px-4 py-2 text-sm font-semibold text-white">{seekHud}</PlayerBar>
        </div>
      )}

      {/* Error Overlay */}
      {errorMsg && (
        <div className="absolute inset-0 z-30 flex items-center justify-center bg-black/85 p-6">
          <div className="max-w-md w-full rounded-[18px] border border-white/15 bg-[#111318] p-5 text-center space-y-4">
            <p className="text-sm font-medium text-white">Playback issue</p>
            <p className="text-xs text-[#8A8F98] leading-relaxed">{errorMsg}</p>
            <div className="flex flex-wrap items-center justify-center gap-2">
              <button
                onClick={() => {
                  setErrorMsg(null)
                  setStartFailed(false)
                  if (isLibmpv) {
                    setBuffering(true)
                    void builtinMpvCommand('load_url', activeStreamUrl).catch(() => {})
                  } else {
                    setRemuxReloadNonce((n) => n + 1)
                  }
                }}
                className="h-8 px-4 rounded-full bg-white text-[#08090A] hover:bg-zinc-200 text-xs font-medium"
              >
                Retry
              </button>
              {startFailed && (
                <button
                  onClick={onClose}
                  className="h-8 px-4 rounded-full bg-white/8 hover:bg-white/15 text-xs text-white"
                >
                  Dismiss
                </button>
              )}
              {activeKind !== 'remux' && activeRemuxUrl && (
                <button
                  onClick={() => {
                    setErrorMsg(null)
                    setActiveKind('remux')
                  }}
                  className="h-8 px-4 rounded-full bg-white/8 hover:bg-white/15 text-xs text-white"
                >
                  Force FFmpeg Remux
                </button>
              )}
              {hasMpvFallback && onFallbackMpv && (
                <button
                  onClick={onFallbackMpv}
                  className="h-8 px-4 rounded-full bg-white/8 hover:bg-white/15 text-xs text-white inline-flex items-center gap-1.5"
                >
                  <ExternalLink className="w-3.5 h-3.5" /> Open in MPV
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      {/* Auto-Next Countdown Overlay */}
      {autoNextCountdown !== null && (
        <div className="absolute inset-0 z-30 flex items-center justify-center bg-black/75 p-6">
          <PlayerBar radius={18} surface={custom.surface} nativeVideo={isLibmpv} className="px-6 py-5 text-center space-y-3 max-w-sm">
            <p className="text-xs uppercase tracking-wider text-[#8A8F98]">Up Next</p>
            <p className="text-sm font-medium text-white">
              S{String(session.next_season).padStart(2, '0')}E{String(session.next_episode).padStart(2, '0')} in{' '}
              {autoNextCountdown}s
            </p>
            <div className="flex items-center justify-center gap-2 pt-1">
              <button
                onClick={() => setAutoNextCountdown(null)}
                className="h-8 px-4 rounded-full bg-white/8 hover:bg-white/15 text-xs text-white"
              >
                Cancel
              </button>
              <button
                onClick={() => {
                  setAutoNextCountdown(null)
                  onNextEpisode?.()
                }}
                className="h-8 px-4 rounded-full bg-white text-[#08090A] hover:bg-zinc-200 text-xs font-medium"
              >
                Play Now
              </button>
            </div>
          </PlayerBar>
        </div>
      )}

      {/* Center Transport Controls (mobile ExoPlayer-style) —
          bare icons, no glass pill behind them (user 2026-12-14:
          the previous player was good; glass only on the
          settings panel when it opens). The bottom scrim keeps
          the white icons readable. */}
      {controlsVisible && !buffering && !errorMsg && autoNextCountdown === null && (
        <div className="pointer-events-none absolute inset-0 z-10 flex items-center justify-center gap-10 sm:gap-16">
          {!session.is_live && (
            <button
              type="button"
              title={`Back ${custom.seekStep}s`}
              onClick={(e) => {
                e.stopPropagation()
                seekRelative(-custom.seekStep)
              }}
              className="pointer-events-auto w-12 h-12 flex flex-col items-center justify-center text-white transition-transform active:scale-90"
            >
              <span className="flex flex-col items-center justify-center drop-shadow-[0_2px_4px_rgba(0,0,0,0.9)]">
                <RotateCcw className="w-5 h-5" />
                <span className="text-[9px] font-mono leading-none mt-0.5">{custom.seekStep}</span>
              </span>
            </button>
          )}
          <button
            type="button"
            title={playing ? 'Pause (Space)' : 'Play (Space)'}
            onClick={(e) => {
              e.stopPropagation()
              togglePlay()
            }}
            className="pointer-events-auto w-16 h-16 flex items-center justify-center text-white transition-transform active:scale-95"
          >
            {playing ? (
              <Pause className="w-7 h-7 fill-current drop-shadow-[0_2px_4px_rgba(0,0,0,0.9)]" />
            ) : (
              <Play className="w-7 h-7 fill-current ml-1 drop-shadow-[0_2px_4px_rgba(0,0,0,0.9)]" />
            )}
          </button>
          {!session.is_live && (
            <button
              type="button"
              title={`Forward ${custom.seekStep}s`}
              onClick={(e) => {
                e.stopPropagation()
                seekRelative(custom.seekStep)
              }}
              className="pointer-events-auto w-12 h-12 flex flex-col items-center justify-center text-white transition-transform active:scale-90"
            >
              <span className="flex flex-col items-center justify-center drop-shadow-[0_2px_4px_rgba(0,0,0,0.9)]">
                <RotateCw className="w-5 h-5" />
                <span className="text-[9px] font-mono leading-none mt-0.5">{custom.seekStep}</span>
              </span>
            </button>
          )}
        </div>
      )}

      {/* Top Overlay Bar (Back + Popcorn + Title + Settings) */}
      <div
        className={`absolute inset-x-0 top-0 z-20 px-4 py-3.5 flex items-center gap-3 transition-opacity duration-200 ${
          controlsVisible ? 'opacity-100' : 'opacity-0 pointer-events-none'
        }`}
      >
        {/* Back is a bare icon — no plate/circle behind it, same as
            every back button in the app. */}
        <button
          type="button"
          title="Back (Esc)"
          aria-label="Back"
          onClick={() => handleClose()}
          className="w-11 h-11 flex items-center justify-center text-white shrink-0"
        >
          <ArrowLeft className="w-6 h-6 drop-shadow" />
        </button>

        <img src={popcornLogo} alt="Playora" className="w-7 h-7 rounded-full shrink-0" />

        <div className="min-w-0 flex items-center gap-2">
          <span className="text-sm font-semibold text-white truncate drop-shadow-sm">
            {session.display_title}
          </span>
          {session.is_live && (
            <span className="px-1.5 py-0.5 rounded-sm text-[10px] font-semibold bg-rose-500/25 text-rose-200 border border-rose-400/40 shrink-0">
              LIVE
            </span>
          )}
          {activeKind === 'remux' && (
            <span className="px-1.5 py-0.5 rounded-sm text-[10px] font-mono bg-white/10 text-zinc-200 shrink-0">
              {useTranscodeVideo ? 'H264' : 'REMUX'}
            </span>
          )}
        </div>

        {/* Top-bar buttons are bare icons, like the back button —
            no glass plates (user 2026-12-14). The top scrim
            gradient keeps the white icons readable. */}
        <div className="ml-auto flex items-center gap-2">
          {hasMpvFallback && onFallbackMpv && (
            <button
              type="button"
              title="Open in external MPV"
              onClick={() => {
                void exitFullscreenIfActive()
                onFallbackMpv()
              }}
              className="w-9 h-9 flex items-center justify-center text-zinc-200 hover:text-white shrink-0"
            >
              <ExternalLink className="w-4 h-4 drop-shadow" />
            </button>
          )}
          {typeof document !== 'undefined' && document.pictureInPictureEnabled && (
            <button
              type="button"
              title="Picture-in-Picture"
              onClick={() => void togglePip()}
              className="w-9 h-9 flex items-center justify-center text-zinc-200 hover:text-white shrink-0"
            >
              <PictureInPicture2 className="w-4 h-4 drop-shadow" />
            </button>
          )}
          <button
            type="button"
            title="Player Settings & Customise"
            onClick={() => setSettingsOpen((o) => !o)}
            className="w-9 h-9 flex items-center justify-center text-white hover:text-white shrink-0"
          >
            <Settings2 className="w-4 h-4 drop-shadow" />
          </button>
          <button
            type="button"
            title={isFullscreen ? 'Exit fullscreen (F)' : 'Fullscreen (F)'}
            onClick={() => void toggleFullscreen()}
            className="w-9 h-9 flex items-center justify-center text-white hover:text-white shrink-0"
          >
            {isFullscreen ? <Minimize className="w-4 h-4 drop-shadow" /> : <Maximize className="w-4 h-4 drop-shadow" />}
          </button>
        </div>
      </div>

      {/* Settings & Customise Popover — pops in with the app's
          standard pop-in (item 14), same as every other popup. */}
      <AnimatePresence>
        {settingsOpen && (
          <motion.div
            initial={{ opacity: 0, y: 14, scale: 0.97 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 8, scale: 0.97 }}
            transition={POP_SPRING}
            className="absolute right-3 top-14 z-30 w-80 max-w-[calc(100%-24px)] max-h-[calc(100%-8.5rem)] flex flex-col"
          >
            <PlayerBar
              radius={18}
              nativeVideo={isLibmpv}
              className="max-h-full p-3.5 flex flex-col overflow-hidden"
              surface={custom.surface}
            >
          <div
            onClick={(e) => e.stopPropagation()}
            className="flex flex-col overflow-hidden max-h-full"
          >
            <div className="flex items-center gap-1 pb-2.5 border-b border-white/8">
              {(
                [
                  { id: 'playback', label: 'Playback' },
                  { id: 'tracks', label: 'Audio & Subs' },
                  { id: 'customize', label: 'Customise' },
                ] as const
              ).map((tab) => (
                <button
                  key={tab.id}
                  onClick={() => setSettingsTab(tab.id)}
                  className={`flex-1 py-1.5 rounded-full text-[11px] font-medium transition-colors ${
                    settingsTab === tab.id
                      ? 'bg-white text-[#08090A]'
                      : 'text-[#8A8F98] hover:text-white bg-white/4'
                  }`}
                >
                  {tab.label}
                </button>
              ))}
            </div>

            <div className="flex-1 overflow-y-auto pt-3 space-y-3.5 pr-1 text-xs">
              {settingsTab === 'playback' && (
                <>
                  <div className="space-y-1.5">
                    <p className="text-[11px] uppercase tracking-wider text-[#8A8F98]">Quality</p>
                    <div className="flex flex-wrap gap-1.5">
                      {qualityChoices.map((q) => (
                        <button
                          key={q.id}
                          onClick={() => handleSelectQuality(q)}
                          className={`px-2.5 py-1 rounded-full text-[11px] transition-colors ${
                            selectedQualityId === q.id
                              ? 'bg-white text-[#08090A] font-medium'
                              : 'bg-white/[0.07] text-white hover:bg-white/[0.14]'
                          }`}
                        >
                          {q.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="space-y-1.5">
                    <p className="text-[11px] uppercase tracking-wider text-[#8A8F98]">Speed</p>
                    <div className="flex flex-wrap gap-1.5">
                      {[0.5, 0.75, 1, 1.25, 1.5, 2].map((sp) => (
                        <button
                          key={sp}
                          onClick={() => {
                            setSpeed(sp)
                            onUpdatePrefs?.({ speed: sp })
                          }}
                          className={`px-2.5 py-1 rounded-full text-[11px] transition-colors ${
                            Math.abs(speed - sp) < 0.02
                              ? 'bg-white text-[#08090A] font-medium'
                              : 'bg-white/[0.07] text-white hover:bg-white/[0.14]'
                          }`}
                        >
                          {sp}×
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="space-y-1.5">
                    <p className="text-[11px] uppercase tracking-wider text-[#8A8F98]">Aspect / Fit</p>
                    <div className="flex gap-1.5">
                      {(
                        [
                          { id: 'contain', label: 'Fit' },
                          { id: 'cover', label: 'Zoom' },
                          { id: 'fill', label: 'Stretch' },
                        ] as const
                      ).map((m) => (
                        <button
                          key={m.id}
                          onClick={() => updateCustom({ aspectMode: m.id })}
                          className={`flex-1 py-1 rounded-full text-[11px] transition-colors ${
                            custom.aspectMode === m.id
                              ? 'bg-white text-[#08090A] font-medium'
                              : 'bg-white/[0.07] text-white hover:bg-white/[0.14]'
                          }`}
                        >
                          {m.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="space-y-1.5">
                    <div className="flex justify-between text-[11px] text-[#8A8F98]">
                      <span className="uppercase tracking-wider">Volume Boost</span>
                      <span className="text-white">{volumePct}%</span>
                    </div>
                    <input
                      type="range"
                      min={0}
                      max={200}
                      step={5}
                      value={volumePct}
                      onChange={(e) => setVolume(Number(e.target.value))}
                      className="w-full accent-white"
                    />
                    <p className="text-[10px] text-[#8A8F98] leading-snug">
                      Over 100% boosts quiet audio — same volume boost as the mobile player.
                    </p>
                  </div>
                </>
              )}

              {settingsTab === 'tracks' && (
                <>
                  <div className="space-y-1.5">
                    <p className="text-[11px] uppercase tracking-wider text-[#8A8F98]">Audio Track</p>
                    {audioChoices.length > 0 ? (
                      <div className="flex flex-wrap gap-1.5">
                        {audioChoices.map((a) => (
                          <button
                            key={a.id}
                            onClick={() => handleSelectAudio(a.id)}
                            className={`px-2.5 py-1 rounded-full text-[11px] transition-colors inline-flex items-center gap-1 ${
                              selectedAudioId === a.id
                                ? 'bg-white text-[#08090A] font-medium'
                                : 'bg-white/[0.07] text-white hover:bg-white/[0.14]'
                            }`}
                          >
                            {a.label}
                            {a.meta ? ` · ${a.meta}` : ''}
                            {a.isHindi && (
                              <span
                                className={`px-1.5 py-px rounded-full text-[9px] font-semibold ${
                                  selectedAudioId === a.id
                                    ? 'bg-[#FF3B30] text-white'
                                    : 'bg-[#FF3B30]/20 text-[#FF8A80]'
                                }`}
                              >
                                Hindi
                              </span>
                            )}
                          </button>
                        ))}
                      </div>
                    ) : (
                      <p className="text-[11px] text-[#8A8F98]">Default stream audio</p>
                    )}
                    {audioConvertNote && (
                      <p className="text-[10px] text-[#8A8F98] leading-snug">{audioConvertNote}</p>
                    )}
                  </div>

                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between">
                      <p className="text-[11px] uppercase tracking-wider text-[#8A8F98]">Subtitles</p>
                      <button
                        onClick={() => {
                          const next = !captionsEnabled
                          setCaptionsEnabled(next)
                          onUpdatePrefs?.({ captions_enabled: next })
                        }}
                        className={`px-2 py-0.5 rounded-full text-[10px] ${
                          captionsEnabled ? 'bg-white text-[#08090A] font-medium' : 'bg-white/8 text-zinc-300'
                        }`}
                      >
                        {captionsEnabled ? 'On' : 'Off'}
                      </button>
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      <button
                        onClick={() => setSelectedSubId('off')}
                        className={`px-2.5 py-1 rounded-full text-[11px] ${
                          selectedSubId === 'off'
                            ? 'bg-white text-[#08090A] font-medium'
                            : 'bg-white/[0.07] text-white hover:bg-white/[0.14]'
                        }`}
                      >
                        None
                      </button>
                      {subtitleChoices.map((s) => (
                        <button
                          key={s.id}
                          disabled={s.disabled}
                          title={s.note}
                          onClick={() => {
                            if (s.disabled || !s.url) return
                            setCaptionsEnabled(true)
                            setSelectedSubId(s.id)
                          }}
                          className={`px-2.5 py-1 rounded-full text-[11px] ${
                            s.disabled
                              ? 'bg-white/3 text-zinc-500 cursor-not-allowed'
                              : selectedSubId === s.id
                                ? 'bg-white text-[#08090A] font-medium'
                                : 'bg-white/[0.07] text-white hover:bg-white/[0.14]'
                          }`}
                        >
                          {s.label}
                          {s.note ? ` · ${s.note}` : ''}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="space-y-1.5">
                    <p className="text-[11px] uppercase tracking-wider text-[#8A8F98]">Caption Style</p>
                    <div className="grid grid-cols-2 gap-1.5">
                      {(
                        [
                          { id: 'default', label: 'Default' },
                          { id: 'yellow', label: 'Yellow' },
                          { id: 'boxed', label: 'Boxed' },
                          { id: 'cinema', label: 'Cinema' },
                        ] as const
                      ).map((st) => (
                        <button
                          key={st.id}
                          onClick={() => updateCustom({ subTheme: st.id })}
                          className={`py-1 rounded-full text-[11px] ${
                            custom.subTheme === st.id
                              ? 'bg-white text-[#08090A] font-medium'
                              : 'bg-white/[0.07] text-white hover:bg-white/[0.14]'
                          }`}
                        >
                          {st.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="space-y-1.5">
                    <div className="flex justify-between text-[11px] text-[#8A8F98]">
                      <span className="uppercase tracking-wider">Caption Size</span>
                      <span className="text-white">{custom.subScale}%</span>
                    </div>
                    <input
                      type="range"
                      min={75}
                      max={175}
                      step={5}
                      value={custom.subScale}
                      onChange={(e) => updateCustom({ subScale: Number(e.target.value) })}
                      className="w-full accent-white"
                    />
                  </div>
                </>
              )}

              {settingsTab === 'customize' && (
                <>
                  <div className="space-y-1.5">
                    <p className="text-[11px] uppercase tracking-wider text-[#8A8F98]">Accent Color</p>
                    <div className="flex items-center gap-2">
                      {(Object.keys(ACCENT_HEX) as Array<BuiltinPlayerCustomConfig['accent']>).map((key) => (
                        <button
                          key={key}
                          title={key}
                          onClick={() => updateCustom({ accent: key })}
                          className={`w-6 h-6 rounded-full border-2 transition-transform ${
                            custom.accent === key ? 'border-white scale-110' : 'border-transparent opacity-75 hover:opacity-100'
                          }`}
                          style={{ backgroundColor: ACCENT_HEX[key] }}
                        />
                      ))}
                    </div>
                  </div>

                  <div className="space-y-1.5">
                    <p className="text-[11px] uppercase tracking-wider text-[#8A8F98]">Control Bar Style</p>
                    <div className="flex gap-1.5">
                      {(
                        [
                          { id: 'glass', label: 'Liquid Glass' },
                          { id: 'minimal', label: 'Minimal' },
                          { id: 'solid', label: 'Solid' },
                        ] as const
                      ).map((s) => (
                        <button
                          key={s.id}
                          onClick={() => updateCustom({ surface: s.id })}
                          className={`flex-1 py-1 rounded-full text-[11px] ${
                            custom.surface === s.id
                              ? 'bg-white text-[#08090A] font-medium'
                              : 'bg-white/[0.07] text-white hover:bg-white/[0.14]'
                          }`}
                        >
                          {s.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="space-y-1.5">
                    <p className="text-[11px] uppercase tracking-wider text-[#8A8F98]">Seek Step</p>
                    <div className="flex gap-1.5">
                      {([5, 10, 15, 30] as const).map((step) => (
                        <button
                          key={step}
                          onClick={() => updateCustom({ seekStep: step })}
                          className={`flex-1 py-1 rounded-full text-[11px] ${
                            custom.seekStep === step
                              ? 'bg-white text-[#08090A] font-medium'
                              : 'bg-white/[0.07] text-white hover:bg-white/[0.14]'
                          }`}
                        >
                          {step}s
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="space-y-2">
                    <div className="flex items-center justify-between">
                      <span className="text-[11px] uppercase tracking-wider text-[#8A8F98] inline-flex items-center gap-1">
                        <Sliders className="w-3 h-3" /> Video Filters
                      </span>
                      <button
                        onClick={() => updateCustom({ brightness: 100, contrast: 100, saturation: 100 })}
                        className="text-[10px] text-zinc-300 hover:text-white underline"
                      >
                        Reset
                      </button>
                    </div>
                    <label className="block space-y-0.5">
                      <span className="flex justify-between text-[11px] text-zinc-300">
                        <span>Brightness</span>
                        <span>{custom.brightness}%</span>
                      </span>
                      <input
                        type="range"
                        min={60}
                        max={140}
                        value={custom.brightness}
                        onChange={(e) => updateCustom({ brightness: Number(e.target.value) })}
                        className="w-full accent-white"
                      />
                    </label>
                    <label className="block space-y-0.5">
                      <span className="flex justify-between text-[11px] text-zinc-300">
                        <span>Contrast</span>
                        <span>{custom.contrast}%</span>
                      </span>
                      <input
                        type="range"
                        min={70}
                        max={140}
                        value={custom.contrast}
                        onChange={(e) => updateCustom({ contrast: Number(e.target.value) })}
                        className="w-full accent-white"
                      />
                    </label>
                    <label className="block space-y-0.5">
                      <span className="flex justify-between text-[11px] text-zinc-300">
                        <span>Saturation</span>
                        <span>{custom.saturation}%</span>
                      </span>
                      <input
                        type="range"
                        min={50}
                        max={150}
                        value={custom.saturation}
                        onChange={(e) => updateCustom({ saturation: Number(e.target.value) })}
                        className="w-full accent-white"
                      />
                    </label>
                  </div>
                </>
              )}
            </div>
          </div>
        </PlayerBar>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Bottom Controls + Interactive Scrubber + Mobile-style Episode & Quick Bar */}
      <div
        className={`absolute inset-x-0 bottom-0 z-20 px-4 pb-4 pt-2 space-y-2.5 transition-opacity duration-200 ${
          controlsVisible ? 'opacity-100' : 'opacity-0 pointer-events-none'
        }`}
      >
        {/* Scrubber with left/right timestamps */}
        {!session.is_live && (
          <div className="flex items-center gap-3">
            <span className="text-xs font-mono text-white tabular-nums shrink-0">
              {formatTime(displayTime)}
            </span>
            <div
              className="relative flex-1 h-5 flex items-center cursor-pointer group touch-none"
              onPointerDown={(e) => {
                if (totalDuration <= 0) return
                e.currentTarget.setPointerCapture(e.pointerId)
                setScrubbing(true)
                const rect = e.currentTarget.getBoundingClientRect()
                const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width))
                setHoverTime({ x: e.clientX - rect.left, time: ratio * totalDuration })
                seekTo(ratio * totalDuration)
              }}
              onPointerMove={(e) => {
                if (totalDuration <= 0) return
                const rect = e.currentTarget.getBoundingClientRect()
                const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width))
                setHoverTime({ x: e.clientX - rect.left, time: ratio * totalDuration })
                if (scrubbing) {
                  seekTo(ratio * totalDuration)
                }
              }}
              onPointerUp={(e) => {
                if (scrubbing) {
                  setScrubbing(false)
                  if (e.currentTarget.hasPointerCapture(e.pointerId)) {
                    e.currentTarget.releasePointerCapture(e.pointerId)
                  }
                }
              }}
              onMouseLeave={() => {
                if (!scrubbing) setHoverTime(null)
              }}
            >
              {hoverTime && (
                <div
                  className="pointer-events-none absolute -top-7 -translate-x-1/2 px-2 py-0.5 rounded-sm bg-black/90 border border-white/15 text-[10px] font-mono text-white"
                  style={{ left: `${hoverTime.x}px` }}
                >
                  {formatTime(hoverTime.time)}
                </div>
              )}
              <div className="w-full h-1.5 group-hover:h-2 transition-all rounded-full bg-white/25 overflow-hidden relative">
                <div
                  className="absolute inset-y-0 left-0 bg-white/35"
                  style={{ width: `${bufferedPct}%` }}
                />
                <div
                  className="absolute inset-y-0 left-0 rounded-full"
                  style={{ width: `${progressPct}%`, backgroundColor: accentColor }}
                />
              </div>
              <div
                className="w-3.5 h-3.5 rounded-full shadow-sm -translate-x-1/2 transition-transform group-hover:scale-125 absolute pointer-events-none"
                style={{ left: `${progressPct}%`, backgroundColor: accentColor }}
              />
            </div>
            <span className="text-xs font-mono text-zinc-300 tabular-nums shrink-0">
              {totalDuration > 0 ? formatTime(totalDuration) : '--:--'}
            </span>
          </div>
        )}

        {/* Control & Episode Bar — plain, no glass (user
            2026-12-14: the bottom bar stays plain, like the
            previous player). The bottom scrim gradient behind it
            keeps everything readable. */}
        <div className="px-3 py-1.5 flex items-center gap-2 flex-wrap">
          <button
            title={playing ? 'Pause' : 'Play'}
            onClick={togglePlay}
            className="w-8 h-8 rounded-full text-[#08090A] flex items-center justify-center transition-transform active:scale-95"
            style={{ backgroundColor: accentColor }}
          >
            {playing ? <Pause className="w-4 h-4 fill-current" /> : <Play className="w-4 h-4 fill-current ml-0.5" />}
          </button>

          {session.prev_season && session.prev_episode && onPrevEpisode && (
            <button
              title="Previous episode"
              onClick={onPrevEpisode}
              className="h-8 px-2.5 rounded-full hover:bg-white/10 text-zinc-200 hover:text-white text-xs inline-flex items-center gap-1"
            >
              <SkipBack className="w-3.5 h-3.5" />
              <span className="hidden md:inline">Prev Ep</span>
            </button>
          )}
          {session.next_season && session.next_episode && onNextEpisode && (
            <button
              title="Next episode"
              onClick={onNextEpisode}
              className="h-8 px-2.5 rounded-full hover:bg-white/10 text-zinc-200 hover:text-white text-xs inline-flex items-center gap-1"
            >
              <span className="hidden md:inline">Next Ep</span>
              <SkipForward className="w-3.5 h-3.5" />
            </button>
          )}

          <div className="ml-auto flex items-center gap-1.5">
            {/* Volume control */}
            <div className="hidden sm:flex items-center gap-1.5 px-1.5">
              <button
                title={muted ? 'Unmute (M)' : 'Mute (M)'}
                onClick={() => setMuted((m) => !m)}
                className="w-7 h-7 rounded-full hover:bg-white/10 text-zinc-200 hover:text-white flex items-center justify-center"
              >
                {muted || volumePct === 0 ? <VolumeX className="w-3.5 h-3.5" /> : <Volume2 className="w-3.5 h-3.5" />}
              </button>
              <input
                type="range"
                min={0}
                max={200}
                step={5}
                value={muted ? 0 : volumePct}
                onChange={(e) => setVolume(Number(e.target.value))}
                className="w-20 accent-white cursor-pointer"
              />
              {volumePct > 100 && (
                <span className="text-[10px] font-mono text-amber-300">{volumePct}%</span>
              )}
            </div>

            {/* Aspect / Fit cycle */}
            <button
              title="Aspect ratio (Fit / Zoom / Fill)"
              onClick={cycleAspect}
              className="h-7 px-2.5 rounded-full text-[11px] text-zinc-200 hover:text-white hover:bg-white/10"
            >
              {aspectLabel}
            </button>

            {/* Quick Speed Cycle */}
            <button
              title="Cycle playback speed"
              onClick={() => {
                const speeds = [0.75, 1, 1.25, 1.5, 2]
                const idx = speeds.findIndex((s) => Math.abs(s - speed) < 0.05)
                const next = speeds[(idx + 1) % speeds.length]
                setSpeed(next)
                onUpdatePrefs?.({ speed: next })
              }}
              className="h-7 px-2.5 rounded-full text-[11px] font-mono text-zinc-200 hover:text-white hover:bg-white/10"
            >
              {speed}×
            </button>

            {/* Quick Captions Toggle */}
            <button
              title="Toggle captions (C)"
              onClick={() => {
                const next = !captionsEnabled
                setCaptionsEnabled(next)
                onUpdatePrefs?.({ captions_enabled: next })
              }}
              className={`h-7 px-2.5 rounded-full text-[11px] flex items-center gap-1 transition-colors ${
                captionsEnabled ? 'bg-white/20 text-white' : 'text-zinc-400 hover:text-white hover:bg-white/10'
              }`}
            >
              <Captions className="w-3.5 h-3.5" />
              <span className="hidden sm:inline">CC</span>
            </button>

            {/* Fullscreen */}
            <button
              title={isFullscreen ? 'Exit fullscreen (F)' : 'Fullscreen (F)'}
              onClick={() => void toggleFullscreen()}
              className="w-8 h-8 rounded-full hover:bg-white/10 text-zinc-200 hover:text-white flex items-center justify-center"
            >
              {isFullscreen ? <Minimize className="w-4 h-4" /> : <Maximize className="w-4 h-4" />}
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}
