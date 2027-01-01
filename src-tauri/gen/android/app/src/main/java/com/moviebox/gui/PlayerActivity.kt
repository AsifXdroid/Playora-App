package com.moviebox.gui

import android.animation.ValueAnimator
import android.app.PendingIntent
import android.app.PictureInPictureParams
import android.app.RemoteAction
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.Icon
import android.graphics.drawable.LayerDrawable
import android.media.AudioManager
import android.media.audiofx.LoudnessEnhancer
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.util.Rational
import android.util.TypedValue
import android.view.GestureDetector
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import android.view.animation.DecelerateInterpolator
import android.view.animation.OvershootInterpolator
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.annotation.OptIn
import androidx.annotation.RequiresApi
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.analytics.AnalyticsListener
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.trackselection.DefaultTrackSelector
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.CaptionStyleCompat
import androidx.media3.ui.DefaultTimeBar
import androidx.media3.ui.PlayerView
import java.io.File
import java.util.Locale
import kotlin.math.abs
import kotlin.math.log10
import kotlin.math.roundToInt

@OptIn(UnstableApi::class)
class PlayerActivity : AppCompatActivity() {

  companion object {
    const val EXTRA_URL = "extra_url"
    const val EXTRA_PROXY_URL = "extra_proxy_url"
    const val EXTRA_TITLE = "extra_title"
    const val EXTRA_SUBTITLE_URL = "extra_subtitle_url"
    const val EXTRA_HEADERS = "extra_headers"
    const val EXTRA_IS_LOCAL = "extra_is_local"
    const val EXTRA_RESUME_SECONDS = "extra_resume_seconds"
    const val EXTRA_NEXT_SEASON = "extra_next_season"
    const val EXTRA_NEXT_EPISODE = "extra_next_episode"
    const val EXTRA_PREV_SEASON = "extra_prev_season"
    const val EXTRA_PREV_EPISODE = "extra_prev_episode"
    const val EXTRA_AUTO_NEXT = "extra_auto_next"
    const val EXTRA_CAPTION_THEME = "extra_caption_theme"
    const val EXTRA_CAPTIONS_ENABLED = "extra_captions_enabled"
    const val EXTRA_CAPTION_SIZE = "extra_caption_size"
    const val EXTRA_SPEED = "extra_speed"
    const val EXTRA_ASPECT = "extra_aspect"
    const val EXTRA_BRIGHTNESS = "extra_brightness"
    const val EXTRA_VOLUME = "extra_volume"
    const val EXTRA_QUALITY = "extra_quality"
    const val EXTRA_QUALITY_OPTIONS = "extra_quality_options"
    const val EXTRA_NOTICE = "extra_notice"

    // Shared state polled by the frontend via PlayerPlugin.getPlayerState.
    @Volatile var lastPositionSeconds: Long = 0
    // Real media length from ExoPlayer (0 = unknown yet). The frontend
    // saves this with progress; without it Continue Watching can never
    // fill, because the shelf needs a known duration.
    @Volatile var lastDurationSeconds: Long = 0
    @Volatile var nextRequested: Boolean = false
    @Volatile var prevRequested: Boolean = false
    // Set by PlayerPlugin.episodeLoadFailed when the frontend could
    // not resolve the requested next/prev episode. The player stays
    // open on the current video and shows an in-player error with
    // Retry instead of closing. The seq is monotonic (never reset)
    // so a stale error from a previous episode can never look new
    // again after resetState; the activity syncs its seen-seq on
    // create / new intent.
    @Volatile var episodeLoadError: String? = null
    @Volatile var episodeLoadErrorSeq: Long = 0
    // Set when ExoPlayer fails on the current source (HTTP 403/404/
    // 410/5xx, network, decoder, ...). The player stays open in
    // landscape showing "Trying another source…" — never a raw
    // ERROR_CODE card — and the frontend session poll auto-falls
    // back (fresh re-resolve, next mirror, next-best source) and
    // swaps via onNewIntent, or reports all-fail through
    // episodeLoadFailed. playbackFailed stays true until that swap
    // / all-fail / reset, so the frontend must dedupe by
    // playbackErrorSeq (monotonic, never reset) and act once per seq.
    @Volatile var playbackFailed: Boolean = false
    @Volatile var playbackErrorCode: String? = null
    @Volatile var playbackErrorSeq: Long = 0
    @Volatile var ended: Boolean = false
    // True once the player activity is destroyed (user closed it;
    // next/prev no longer destroys it — the episode swaps in place
    // via onNewIntent). Without this the frontend could not tell
    // "player closed" from "still playing" — a torrent kept downloading
    // after backing out, and polling ran forever.
    @Volatile var closed: Boolean = false
    // True while the "Up next in 10s" countdown is running. The frontend
    // must keep polling through it: treating `ended` as terminal stopped
    // polling before the countdown fired nextRequested, so auto-next
    // never started the next episode.
    @Volatile var autoNextPending: Boolean = false
    // In-player prefs, reported to the frontend via getPlayerState so
    // a change he makes inside the player carries forward to the next
    // video (the frontend saves them into the shared prefs). Volume
    // is the Android system volume — nothing app-side to report.
    // Audio language already persists in SharedPreferences.
    @Volatile var currentSpeed: Float = 1f
    @Volatile var currentAspect: String = "fit"
    @Volatile var currentCaptionsEnabled: Boolean = true
    @Volatile var currentCaptionTheme: String = "default"
    @Volatile var currentQuality: String = "auto"
    @Volatile var currentBrightness: Float = -1f

    fun resetState() {
      lastPositionSeconds = 0
      lastDurationSeconds = 0
      nextRequested = false
      prevRequested = false
      // Clear the message but keep episodeLoadErrorSeq monotonic
      // (see its declaration): resetting it could make the next
      // failure reuse a seq the activity already saw.
      episodeLoadError = null
      playbackFailed = false
      playbackErrorCode = null
      ended = false
      closed = false
      autoNextPending = false
      currentSpeed = 1f
      currentCaptionsEnabled = true
      currentCaptionTheme = "default"
      currentQuality = "auto"
      currentBrightness = -1f
    }

    // Normal controls auto-hide delay. While the settings sheet is
    // open the timeout is set to 0 (Media3: zero = controls never
    // auto-hide) so the panel cannot vanish mid-choice.
    private const val CONTROLS_TIMEOUT_MS = 3500
    private const val STATE_POSITION = "state_position"
    private const val STATE_PLAY_WHEN_READY = "state_play_when_ready"

    // Picture-in-picture RemoteActions come back through this broadcast.
    private const val ACTION_PIP_CONTROL = "com.moviebox.gui.PIP_CONTROL"
    private const val EXTRA_PIP_ACTION = "extra_pip_action"
    private const val PIP_ACTION_PLAY_PAUSE = 1
    private const val PIP_ACTION_NEXT = 2
    private const val PIP_ACTION_CLOSE = 3
  }

  private var exoPlayer: ExoPlayer? = null
  private lateinit var playerView: PlayerView
  private lateinit var topBar: LinearLayout
  private lateinit var titleView: TextView
  private lateinit var episodeBar: LinearLayout
  private lateinit var prevEpBtn: TextView
  private lateinit var nextEpBtn: TextView
  private lateinit var pipBtn: ImageView
  private lateinit var settingsBtn: TextView
  private lateinit var settingsSheet: ScrollView
  // Generation counter for the settings sheet's open/close animation:
  // a close that was cancelled by a reopen must never hide the sheet,
  // and a stale posted open must never start an animation after a
  // close. (ViewPropertyAnimator.withEndAction does not run when its
  // animation is cancelled, but the posted pivot runnable below needs
  // the same guard, so both check the token.)
  private var settingsSheetAnimToken: Int = 0
  // Buffering indicator, owned by us: the Media3 built-in one was
  // never set explicitly, so whether it showed depended on a library
  // default — and users saw nothing at all while the player buffered.
  // This draws the user's own pill loader natively (Canvas only, no
  // WebView): the same animation as the `.loader` CSS in
  // src/index.css — a 65x30 pill with a 3px white inset ring whose
  // ring slides left pill -> full width -> right pill -> back
  // (`l3`, 0.75s per direction, infinite alternate). It is driven
  // directly from onPlaybackStateChanged, so it always shows on start
  // / rebuffer stalls / quality switches and hides on first frame.
  private lateinit var bufferingIndicator: PillLoaderView

  // The pill loader, drawn with Canvas: a white rounded-rect ring
  // (3dp stroke, inset so it sits inside the ring rect exactly like
  // the CSS `box-shadow: 0 0 0 3px inset #fff`) on a 65x30dp canvas.
  // The animator reproduces the CSS keyframes with the same math:
  // phase 0 = 30dp ring at the left, 0.5 = full 65dp width,
  // 1 = 30dp ring at the right, then it reverses (ping-pong).
  // The animator runs only while the view is VISIBLE — it starts in
  // setVisibility and stops on hide / detach / activity destroy, so
  // nothing animates (or leaks) while hidden.
  private inner class PillLoaderView(context: Context) : View(context) {
    private val ringPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
      color = Color.WHITE
      style = Paint.Style.STROKE
      strokeWidth = 3f * resources.displayMetrics.density
    }
    private val ringRect = RectF()
    private var phase = 0f
    private val animator = ValueAnimator.ofFloat(0f, 1f).apply {
      duration = 750
      repeatCount = ValueAnimator.INFINITE
      repeatMode = ValueAnimator.REVERSE
      addUpdateListener {
        phase = it.animatedValue as Float
        invalidate()
      }
    }

    fun startAnimation() {
      if (!animator.isStarted) animator.start()
    }

    fun stopAnimation() {
      if (animator.isStarted) animator.cancel()
    }

    override fun setVisibility(visibility: Int) {
      super.setVisibility(visibility)
      if (visibility == View.VISIBLE) startAnimation() else stopAnimation()
    }

    override fun onDetachedFromWindow() {
      stopAnimation()
      super.onDetachedFromWindow()
    }

    override fun onDraw(canvas: Canvas) {
      super.onDraw(canvas)
      val density = resources.displayMetrics.density
      val halfStroke = ringPaint.strokeWidth / 2f
      // Same math as the CSS insets (in dp): left edge
      // 35 * max(0, 2p-1), right edge 65 - 35 * max(0, 1-2p).
      val left = 35f * maxOf(0f, 2f * phase - 1f) * density + halfStroke
      val right = (65f - 35f * maxOf(0f, 1f - 2f * phase)) * density - halfStroke
      val top = halfStroke
      val bottom = height.toFloat() - halfStroke
      ringRect.set(left, top, right, bottom)
      val radius = (bottom - top) / 2f
      canvas.drawRoundRect(ringRect, radius, radius, ringPaint)
    }
  }

  // MX Player-style vertical gesture HUD + double-tap seek HUD
  private lateinit var gestureHud: LinearLayout
  private lateinit var gestureIcon: ImageView
  private lateinit var gestureFillView: View
  // Boost segment stacked above the white base fill (100..200% zone)
  // plus a tick marking the 100% midpoint of the 200% volume track.
  private lateinit var gestureBoostFillView: View
  private lateinit var gestureHundredTick: View
  private lateinit var gestureTrackLayout: FrameLayout
  private lateinit var gesturePctText: TextView
  private lateinit var seekHud: TextView
  // Persistent "2x" pill while press-and-hold speed is active (seekHud
  // auto-hides, so it cannot carry this).
  private lateinit var speedHud: TextView
  private var noticeChip: TextView? = null
  private var noticeText: String? = null

  private lateinit var audioManager: AudioManager

  private var streamUrl: String = ""
  private var proxyUrl: String = ""
  private var videoTitle: String = "Playora"
  private var subtitleUrl: String? = null
  private var headerPairs: ArrayList<String> = arrayListOf()
  private var isLocal: Boolean = false

  private var savedPosition: Long = 0L
  private var savedPlayWhenReady: Boolean = true
  private var retriedWithProxy: Boolean = false
  // One plain-words notice per playback when the file HAS audio but no
  // decoder can play it (silent video otherwise looks like a bug).
  private var audioNoticeShown: Boolean = false
  private var trackSelector: DefaultTrackSelector? = null

  private val speeds = floatArrayOf(0.75f, 1.0f, 1.25f, 1.5f, 2.0f)
  private var speedIndex = 1

  private val aspectModes = intArrayOf(
    AspectRatioFrameLayout.RESIZE_MODE_FIT,
    AspectRatioFrameLayout.RESIZE_MODE_ZOOM,
    AspectRatioFrameLayout.RESIZE_MODE_FILL,
  )
  private val aspectLabels = arrayOf("Fit", "Zoom", "Fill")
  private var aspectIndex = 0

  private var captionsEnabled = true
  private var captionSizePct = 100
  private var captionTheme = "default"
  private var qualityPref = "auto"
  private val qualities = arrayOf("auto", "1080p", "720p", "480p", "360p")
  private val qualityLabels = arrayOf("Auto", "1080p", "720p", "480p", "360p")

  private var brightnessPref: Float = -1f // -1 = system default
  private var volumePref: Float = 1.0f

  // Volume boost beyond system max: 100 = off, up to 200. Persisted in
  // the same SharedPreferences as the preferred audio language.
  private var volumeBoostPct: Int = 100
  private var loudnessEnhancer: LoudnessEnhancer? = null
  private var enhancerSessionId: Int = 0 // C.AUDIO_SESSION_ID_UNSET
  private var boostUnavailableShown: Boolean = false

  // Press-and-hold 2x state (fields so releasePlayer can always undo it).
  private var holdSpeedActive: Boolean = false
  private var speedBeforeHold: Float = 1f

  // Picture-in-picture state. Video size feeds the PiP aspect ratio.
  private var inPipMode: Boolean = false
  // Set on PiP entry, cleared on a fullscreen onResume. If onStop
  // arrives while this is still set and PiP is gone, the user
  // drag-dismissed the PiP window (the system only stops the
  // activity then; without this the frontend would poll forever
  // and a torrent stream feeding the player would stay alive).
  private var wasInPipMode: Boolean = false
  private var activityStopped: Boolean = false
  // Back minimizes, never closes (user, 2026-12-28). On devices
  // without PiP we move the task back and keep playing in background.
  private var minimizedWithoutPip: Boolean = false
  private var pipReceiverRegistered: Boolean = false
  private var videoWidthPx: Int = 0
  private var videoHeightPx: Int = 0

  private data class QualityOption(
    val label: String,
    val url: String,
    val proxyUrl: String,
    val headers: ArrayList<String>,
    val isLocal: Boolean,
    val isPreview: Boolean = false,
  )
  private val releaseQualities = mutableListOf<QualityOption>()
  private var qualityRow: LinearLayout? = null
  private var audioRow: LinearLayout? = null
  private var lastTracks: Tracks? = null
  private var detectedTrackHeights: List<Int> = emptyList()

  private var nextSeason: Int = -1
  private var nextEpisode: Int = -1
  private var prevSeason: Int = -1
  private var prevEpisode: Int = -1
  private var autoNext: Boolean = true
  private var nextOverlay: LinearLayout? = null
  private var nextOverlayTitle: TextView? = null
  // In-player next/prev swap state: while episodeLoading is true the
  // current video keeps playing behind the loading overlay, the
  // episode buttons are disabled, and duplicate requests are
  // ignored. The pending target is kept so Retry after a failure
  // re-requests exactly the same episode.
  private var episodeLoading: Boolean = false
  // Current source failed; frontend is auto-falling back to another
  // source. Reuses the episode loading overlay ("Trying another
  // source…") and disables the episode buttons the same way.
  private var sourceFallbackLoading: Boolean = false
  private var episodeErrorShowing: Boolean = false
  // True when the error card's Retry should re-signal a source
  // fallback for the current episode instead of re-requesting a
  // next/prev episode.
  private var episodeErrorIsPlayback: Boolean = false
  private var lastPlaybackPlainMessage: String = ""
  private var lastPlaybackErrorCode: String = "playback_error"
  private var pendingEpisodeIsNext: Boolean = true
  private var pendingSeason: Int = -1
  private var pendingEpisode: Int = -1
  private var seenEpisodeLoadErrorSeq: Long = 0
  private var episodeLoadingOverlay: LinearLayout? = null
  private var episodeLoadingTitle: TextView? = null
  private var episodeLoadingPill: PillLoaderView? = null
  private var episodeErrorOverlay: LinearLayout? = null
  private var episodeErrorText: TextView? = null
  private var nextCountdown = 10
  private val uiHandler = Handler(Looper.getMainLooper())
  private var nextTimerRunnable: Runnable? = null
  private var positionPollRunnable: Runnable? = null
  private val hideGestureHudRunnable = Runnable { gestureHud.visibility = View.GONE }
  private val hideSeekHudRunnable = Runnable { seekHud.visibility = View.GONE }

  // Pill groups inside Settings so active selections update cleanly
  private val qualityPills = mutableListOf<Pair<String, TextView>>()
  private val speedPills = mutableListOf<Pair<Int, TextView>>()
  private val aspectPills = mutableListOf<Pair<Int, TextView>>()
  private val captionTogglePills = mutableListOf<Pair<Boolean, TextView>>()
  private val captionThemePills = mutableListOf<Pair<String, TextView>>()

  private fun dp(v: Int): Int =
    TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()

  /**
   * True transparent Liquid Glass surface inspired by liquidglassdesign.com:
   * diagonal specular highlight + translucent dark body + 1dp luminous rim.
   */
  private fun glassSurfaceDrawable(
    radiusDp: Int,
    active: Boolean = false,
    elevated: Boolean = false,
  ): LayerDrawable {
    val radius = dp(radiusDp).toFloat()
    val baseFill = GradientDrawable(
      GradientDrawable.Orientation.TL_BR,
      when {
        active -> intArrayOf(0xD8FFFFFF.toInt(), 0xB8DDE8FF.toInt())
        elevated -> intArrayOf(0xB8182030.toInt(), 0xA60B0F18.toInt())
        else -> intArrayOf(0x661C2434.toInt(), 0x4D0A0E16.toInt())
      }
    ).apply {
      cornerRadius = radius
      setStroke(
        dp(1),
        when {
          active -> 0xEEFFFFFF.toInt()
          elevated -> 0x52FFFFFF
          else -> 0x46FFFFFF
        }
      )
    }

    val specularSheen = GradientDrawable(
      GradientDrawable.Orientation.TOP_BOTTOM,
      if (active) {
        intArrayOf(0x44FFFFFF, 0x00FFFFFF)
      } else {
        intArrayOf(0x28FFFFFF, 0x04FFFFFF, 0x00000000)
      }
    ).apply {
      cornerRadius = radius
    }

    return LayerDrawable(arrayOf(baseFill, specularSheen))
  }

  /**
   * The settings sheet's NEW liquid-glass surface (item 5, post-1.1.0
   * fixes): the same dark glass the web kit's popups wear — a flat
   * translucent dark body ≈ rgba(22,22,24,0.78), a thin bright rim,
   * and a soft top sheen. It deliberately does NOT reuse
   * glassSurfaceDrawable: that gradient is the older hand-rolled
   * glass the pills and HUDs still use; only this sheet changes.
   *
   * No live backdrop blur here, on purpose: on this project
   * (minSdk 24, compileSdk 36) there is no API that blurs what lies
   * *behind* a view inside the same window. RenderEffect blurs the
   * contents of the RenderNode it is installed on — put on the sheet
   * it would blur the sheet's own rows and text — and
   * Window.setBackgroundBlurRadius only blurs the screen behind the
   * window (and needs a translucent floating window; this activity
   * is opaque fullscreen, and the video is inside it). A true
   * backdrop effect (RenderNode.setBackdropRenderEffect) needs SDK
   * 37.2. The translucent fill + bright rim + sheen is the glass;
   * the video stays sharp behind it, so quality / aspect changes
   * stay visible while the sheet is open.
   */
  private fun liquidGlassSettingsDrawable(): LayerDrawable {
    val radius = dp(18).toFloat()
    val borderPx = (dp(1) / 2).coerceAtLeast(1)
    val baseFill = GradientDrawable().apply {
      cornerRadius = radius
      setColor(0xB80B0D12.toInt())
      setStroke(borderPx, 0x2EFFFFFF)
    }

    val specularSheen = GradientDrawable(
      GradientDrawable.Orientation.TOP_BOTTOM,
      intArrayOf(0x18FFFFFF, 0x05FFFFFF, 0x00000000)
    ).apply {
      cornerRadius = radius
    }

    return LayerDrawable(arrayOf(baseFill, specularSheen))
  }

  private fun styleGlassPill(tv: TextView, active: Boolean) {
    tv.background = glassSurfaceDrawable(999, active = active)
    tv.setTextColor(if (active) Color.parseColor("#0B1018") else Color.parseColor("#F3F6FC"))
    tv.setTypeface(null, if (active) Typeface.BOLD else Typeface.NORMAL)
  }

  private fun makeGlassButton(label: String, onClick: () -> Unit): TextView {
    return TextView(this).apply {
      text = label
      textSize = 12.5f
      setTextColor(Color.parseColor("#F5F8FF"))
      setTypeface(null, Typeface.BOLD)
      gravity = Gravity.CENTER
      setPadding(dp(13), dp(7), dp(13), dp(7))
      background = glassSurfaceDrawable(999)
      setShadowLayer(4f, 0f, 1f, 0x66000000)
      setOnClickListener { onClick() }
    }
  }

  // Back button: a BARE icon, no plate behind it (user 2026-12-14:
  // the icon is already big enough — the circle plate under it was
  // the problem). 48dp touch target, glyph size unchanged (16sp),
  // white with a soft shadow so it stays readable over bright
  // video. The top-bar buttons are all bare now — back, PiP and
  // settings are raw icons; the glass only appears when the
  // settings panel itself opens (user 2026-12-14).
  private fun makeBareBackButton(onClick: () -> Unit): TextView {
    return TextView(this).apply {
      text = "←"
      textSize = 16f
      setTextColor(Color.WHITE)
      setTypeface(null, Typeface.BOLD)
      gravity = Gravity.CENTER
      setShadowLayer(6f, 0f, 1f, 0x88000000.toInt())
      layoutParams = LinearLayout.LayoutParams(dp(48), dp(48))
      setOnClickListener { onClick() }
    }
  }

  // Bare icon button — no glass plate behind it (user 2026-12-14:
  // the settings gear is a raw icon like the back icon; the glass
  // only appears when the settings panel itself opens). White with
  // a soft shadow so it stays readable over bright video; the top
  // bar's dark gradient scrim does the rest.
  private fun makeBareIconButton(label: String, sizeDp: Int = 40, onClick: () -> Unit): TextView {
    return TextView(this).apply {
      text = label
      textSize = 16f
      setTextColor(Color.WHITE)
      setTypeface(null, Typeface.BOLD)
      gravity = Gravity.CENTER
      setShadowLayer(6f, 0f, 1f, 0x88000000.toInt())
      layoutParams = LinearLayout.LayoutParams(dp(sizeDp), dp(sizeDp))
      setOnClickListener { onClick() }
    }
  }

  // The bare settings gear shows its active state by brightness
  // only — full white while its panel is open, slightly dimmed
  // otherwise. Never a background: the gear stays a raw icon.
  private fun styleBareGear(active: Boolean) {
    settingsBtn.setTextColor(if (active) Color.WHITE else 0xB3FFFFFF.toInt())
  }

  // Standard picture-in-picture glyph (big screen outline + small
  // filled screen bottom-right, like MX Player / YouTube) drawn in
  // code in the same premium white line style as ic_brightness /
  // ic_volume — users did not understand a "PiP" text label.
  // LayerDrawable.setLayerInset exists since API 23 (minSdk 24).
  // Bare icon — no glass plate behind it (user 2026-12-14); the
  // top bar's dark gradient scrim keeps it readable.
  private fun makePipButton(onClick: () -> Unit): ImageView {
    val outer = GradientDrawable().apply {
      shape = GradientDrawable.RECTANGLE
      cornerRadius = dp(3).toFloat()
      setColor(Color.TRANSPARENT)
      setStroke(dp(2), Color.WHITE)
      // Explicit intrinsic size so ImageView FIT_CENTER scales the
      // glyph to the padded content area instead of collapsing it.
      setSize(dp(22), dp(16))
    }
    val inner = GradientDrawable().apply {
      shape = GradientDrawable.RECTANGLE
      cornerRadius = dp(2).toFloat()
      setColor(Color.WHITE)
      setSize(dp(8), dp(6))
    }
    val glyph = LayerDrawable(arrayOf(outer, inner)).apply {
      // Drawable area is 22dp (40dp button - 9dp padding each side):
      // outer screen 22x16, inner screen 8x6 tucked bottom-right.
      setLayerInset(0, 0, dp(3), 0, dp(3))
      setLayerInset(1, dp(12), dp(12), dp(2), dp(4))
    }
    return ImageView(this).apply {
      setImageDrawable(glyph)
      scaleType = ImageView.ScaleType.FIT_CENTER
      setPadding(dp(9), dp(9), dp(9), dp(9))
      contentDescription = "Picture-in-picture"
      layoutParams = LinearLayout.LayoutParams(dp(40), dp(40))
      setOnClickListener { onClick() }
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    // System back (button AND gesture — gesture back bypasses
    // onKeyDown on newer Android) minimizes to PiP, never closes.
    onBackPressedDispatcher.addCallback(
      this,
      object : androidx.activity.OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
          if (::settingsSheet.isInitialized &&
            settingsSheet.visibility == View.VISIBLE
          ) {
            toggleSettingsSheet(forceClose = true)
          } else {
            minimizePlayer()
          }
        }
      },
    )

    // Always start and stay locked to landscape for built-in video playback.
    requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    WindowCompat.setDecorFitsSystemWindows(window, false)
    hideSystemBars()

    audioManager = getSystemService(Context.AUDIO_SERVICE) as AudioManager
    volumeBoostPct = audioPrefs().getInt("volume_boost_pct", 100).coerceIn(100, 200)

    resetState()
    // Any error seq from a previous player instance is stale now.
    seenEpisodeLoadErrorSeq = episodeLoadErrorSeq
    readIntent(intent)
    if (savedInstanceState != null) {
      savedPosition = savedInstanceState.getLong(STATE_POSITION, savedPosition)
      savedPlayWhenReady = savedInstanceState.getBoolean(STATE_PLAY_WHEN_READY, true)
    }

    val root = FrameLayout(this).apply {
      setBackgroundColor(Color.BLACK)
    }

    playerView = PlayerView(this).apply {
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.MATCH_PARENT,
        FrameLayout.LayoutParams.MATCH_PARENT,
      )
      useController = true
      controllerAutoShow = true
      controllerShowTimeoutMs = CONTROLS_TIMEOUT_MS
      setShowNextButton(false)
      setShowPreviousButton(false)
      setShowFastForwardButton(true)
      setShowRewindButton(true)
      setShowSubtitleButton(false)
      resizeMode = aspectModes[aspectIndex]
    }
    root.addView(playerView)

    // Own the buffering indicator: never rely on Media3's built-in
    // one (its default was never set, so it silently never showed).
    // SHOW_BUFFERING_NEVER avoids two indicators stacked in the centre.
    playerView.setShowBuffering(PlayerView.SHOW_BUFFERING_NEVER)
    bufferingIndicator = PillLoaderView(this).apply {
      visibility = View.VISIBLE // player prepares right after onCreate
      layoutParams = FrameLayout.LayoutParams(dp(65), dp(30), Gravity.CENTER)
    }
    root.addView(bufferingIndicator)

    playerView.findViewById<View>(androidx.media3.ui.R.id.exo_settings)?.visibility = View.GONE
    playerView.findViewById<View>(androidx.media3.ui.R.id.exo_fullscreen)?.visibility = View.GONE

    // Controller surfaces are plain — no glass on the centre
    // controls or the bottom bar (user 2026-12-14: keep the
    // previous player). White icons/text only. The progress bar
    // (exo_progress) AND bottom bar (exo_bottom_bar) are shifted up
    // so there is zero overlap between the scrubber, timestamps, and episodeBar.
    playerView.findViewById<View>(androidx.media3.ui.R.id.exo_progress)?.let { progress ->
      (progress.layoutParams as? FrameLayout.LayoutParams)?.let { lp ->
        lp.bottomMargin = dp(112)
        lp.leftMargin = dp(20)
        lp.rightMargin = dp(20)
        progress.layoutParams = lp
      }
      // DefaultTimeBar is already white by default (played /
      // scrubber 0xFFFFFFFF in Media3 1.5.1); set it explicitly so
      // a library default change can never bring a tint back, and
      // keep the ad markers white too.
      (progress as? DefaultTimeBar)?.let { bar ->
        bar.setPlayedColor(Color.WHITE)
        bar.setBufferedColor(0xCCFFFFFF.toInt())
        bar.setUnplayedColor(0x33FFFFFF)
        bar.setScrubberColor(Color.WHITE)
        bar.setAdMarkerColor(Color.WHITE)
        bar.setPlayedAdMarkerColor(0xB3FFFFFF.toInt())
      }
    }
    playerView.findViewById<View>(androidx.media3.ui.R.id.exo_bottom_bar)?.let { bar ->
      (bar.layoutParams as? FrameLayout.LayoutParams)?.let { lp ->
        lp.bottomMargin = dp(64)
        lp.leftMargin = dp(18)
        lp.rightMargin = dp(18)
        bar.layoutParams = lp
      }
      // Plain — no glass strip behind the timestamps (user
      // 2026-12-14: the bottom bar stays plain, like the
      // previous player; a glass strip was added in #107).
      bar.background = null
      bar.setPadding(dp(4), 0, dp(4), 0)
    }
    // Timestamps in white with a soft shadow — the glass strip
    // behind them is gone, so the shadow keeps them readable
    // over bright video.
    playerView.findViewById<TextView>(androidx.media3.ui.R.id.exo_position)?.apply {
      setTextColor(Color.WHITE)
      setShadowLayer(6f, 0f, 1f, 0x88000000.toInt())
    }
    playerView.findViewById<TextView>(androidx.media3.ui.R.id.exo_duration)?.apply {
      setTextColor(Color.WHITE)
      setShadowLayer(6f, 0f, 1f, 0x88000000.toInt())
    }
    // Centre controls (play/pause, ±10s) are plain — no glass
    // pill behind them (user 2026-12-14: keep the previous
    // player; the pill was added in #107). White icons only.
    playerView.findViewById<View>(androidx.media3.ui.R.id.exo_center_controls)?.let { center ->
      center.background = null
      listOf(
        androidx.media3.ui.R.id.exo_play_pause,
        androidx.media3.ui.R.id.exo_rew,
        androidx.media3.ui.R.id.exo_ffwd,
      ).forEach { id ->
        center.findViewById<ImageView>(id)?.setColorFilter(Color.WHITE)
      }
    }

    // --- Top Bar (Back + Title + Settings ⚙) ---
    topBar = LinearLayout(this).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      setPadding(dp(16), dp(14), dp(16), dp(10))
      background = GradientDrawable(
        GradientDrawable.Orientation.TOP_BOTTOM,
        intArrayOf(0xAA000000.toInt(), 0x33000000, 0x00000000)
      )
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.MATCH_PARENT,
        FrameLayout.LayoutParams.WRAP_CONTENT,
        Gravity.TOP,
      )
    }

    val backBtn = makeBareBackButton { minimizePlayer() }

    titleView = TextView(this).apply {
      text = videoTitle
      textSize = 15f
      setTypeface(null, Typeface.BOLD)
      setTextColor(Color.WHITE)
      setShadowLayer(6f, 0f, 1f, 0x88000000.toInt())
      maxLines = 1
      ellipsize = TextUtils.TruncateAt.END
      setPadding(dp(12), 0, dp(12), 0)
      layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
    }

    // PiP icon button (standard glyph, no text); hidden entirely
    // where PiP is unavailable (pre-Android 8 or no
    // FEATURE_PICTURE_IN_PICTURE).
    pipBtn = makePipButton { enterPip() }.apply {
      (layoutParams as LinearLayout.LayoutParams).rightMargin = dp(8)
      visibility = if (pipSupported()) View.VISIBLE else View.GONE
    }

    settingsBtn = makeBareIconButton("⚙") {
      toggleSettingsSheet()
    }
    styleBareGear(active = false)

    topBar.addView(backBtn)
    topBar.addView(titleView)
    topBar.addView(pipBtn)
    topBar.addView(settingsBtn)
    root.addView(topBar)

    // --- Episode Bar BELOW ExoPlayer's progress bar ---
    episodeBar = LinearLayout(this).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      setPadding(dp(18), dp(6), dp(18), dp(12))
      background = GradientDrawable(
        GradientDrawable.Orientation.BOTTOM_TOP,
        intArrayOf(0xB0000000.toInt(), 0x44000000, 0x00000000)
      )
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.MATCH_PARENT,
        FrameLayout.LayoutParams.WRAP_CONTENT,
        Gravity.BOTTOM,
      )
    }

    prevEpBtn = makeGlassButton("⏮  Prev Ep") { requestPrevEpisode() }

    val episodeSpacer = View(this).apply {
      layoutParams = LinearLayout.LayoutParams(0, 1, 1f)
    }

    nextEpBtn = makeGlassButton("Next Ep  ⏭") { requestNextEpisode() }

    episodeBar.addView(prevEpBtn)
    episodeBar.addView(episodeSpacer)
    episodeBar.addView(nextEpBtn)
    root.addView(episodeBar)
    refreshEpisodeUi()

    // --- Floating Liquid Glass Settings Panel (Quality, Captions, Speed, Aspect) ---
    settingsSheet = buildSettingsSheet()
    root.addView(settingsSheet)

    // --- MX Player-style Vertical Brightness / Volume Swipe HUD ---
    gestureHud = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      gravity = Gravity.CENTER_HORIZONTAL
      setPadding(dp(14), dp(14), dp(14), dp(14))
      background = glassSurfaceDrawable(22, elevated = true)
      visibility = View.GONE
      // WRAP_CONTENT: the old fixed 186dp was shorter than icon +
      // track + margins + percentage, clipping the % text at the
      // bottom of both the volume and brightness pills.
      layoutParams = FrameLayout.LayoutParams(
        dp(58),
        FrameLayout.LayoutParams.WRAP_CONTENT,
        Gravity.CENTER,
      )
    }

    gestureIcon = ImageView(this).apply {
      setImageResource(R.drawable.ic_brightness)
      layoutParams = LinearLayout.LayoutParams(dp(26), dp(26))
    }

    gestureTrackLayout = FrameLayout(this).apply {
      layoutParams = LinearLayout.LayoutParams(dp(8), dp(104)).apply {
        topMargin = dp(10)
        bottomMargin = dp(10)
      }
      background = GradientDrawable().apply {
        cornerRadius = dp(999).toFloat()
        setColor(0x36FFFFFF)
      }
    }

    gestureFillView = View(this).apply {
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.MATCH_PARENT,
        dp(52),
        Gravity.BOTTOM,
      )
      background = GradientDrawable().apply {
        cornerRadius = dp(999).toFloat()
        setColor(0xF0FFFFFF.toInt())
      }
    }
    gestureTrackLayout.addView(gestureFillView)

    gestureBoostFillView = View(this).apply {
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.MATCH_PARENT,
        0,
        Gravity.BOTTOM,
      )
      background = GradientDrawable().apply {
        // Rounded top only; the bottom meets the white base fill.
        cornerRadii = floatArrayOf(
          dp(999).toFloat(), dp(999).toFloat(),
          dp(999).toFloat(), dp(999).toFloat(),
          0f, 0f, 0f, 0f,
        )
        setColor(0xFFFFD60A.toInt())
      }
      visibility = View.GONE
    }
    gestureTrackLayout.addView(gestureBoostFillView)

    // 100% mark at the track midpoint: normal volume ends here,
    // everything above it is boost.
    gestureHundredTick = View(this).apply {
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.MATCH_PARENT,
        dp(2),
        Gravity.CENTER_VERTICAL,
      )
      setBackgroundColor(0xB3FFFFFF.toInt())
      visibility = View.GONE
    }
    gestureTrackLayout.addView(gestureHundredTick)

    gesturePctText = TextView(this).apply {
      text = "50%"
      textSize = 11f
      setTypeface(null, Typeface.BOLD)
      setTextColor(Color.parseColor("#E6ECF8"))
      gravity = Gravity.CENTER
      includeFontPadding = false
      setPadding(0, dp(2), 0, dp(2))
    }

    gestureHud.addView(gestureIcon)
    gestureHud.addView(gestureTrackLayout)
    gestureHud.addView(gesturePctText)
    root.addView(gestureHud)

    // --- Double-Tap Seek Pill HUD ---
    seekHud = TextView(this).apply {
      text = "+10s ↻"
      textSize = 14f
      setTypeface(null, Typeface.BOLD)
      setTextColor(Color.WHITE)
      gravity = Gravity.CENTER
      setPadding(dp(18), dp(10), dp(18), dp(10))
      background = glassSurfaceDrawable(999, elevated = true)
      visibility = View.GONE
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.WRAP_CONTENT,
        FrameLayout.LayoutParams.WRAP_CONTENT,
        Gravity.CENTER,
      )
    }
    root.addView(seekHud)

    // --- Press-and-hold 2x Pill (stays up while the finger is down) ---
    speedHud = TextView(this).apply {
      text = "2x"
      textSize = 14f
      setTypeface(null, Typeface.BOLD)
      setTextColor(Color.WHITE)
      gravity = Gravity.CENTER
      setPadding(dp(18), dp(10), dp(18), dp(10))
      background = glassSurfaceDrawable(999, elevated = true)
      visibility = View.GONE
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.WRAP_CONTENT,
        FrameLayout.LayoutParams.WRAP_CONTENT,
        Gravity.TOP or Gravity.CENTER_HORIZONTAL,
      ).apply { topMargin = dp(64) }
    }
    root.addView(speedHud)

    // --- Transient notice chip (e.g. "Upgraded · 1080p") ---
    noticeChip = TextView(this).apply {
      textSize = 13f
      setTypeface(null, Typeface.BOLD)
      setTextColor(Color.WHITE)
      gravity = Gravity.CENTER
      setPadding(dp(16), dp(8), dp(16), dp(8))
      background = glassSurfaceDrawable(999, elevated = true)
      visibility = View.GONE
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.WRAP_CONTENT,
        FrameLayout.LayoutParams.WRAP_CONTENT,
        Gravity.TOP or Gravity.CENTER_HORIZONTAL,
      ).apply { topMargin = dp(64) }
    }
    root.addView(noticeChip)
    showNoticeChip()

    // --- Next Episode Countdown Overlay (auto-next at video end) ---
    nextOverlay = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      gravity = Gravity.CENTER_HORIZONTAL
      setPadding(dp(22), dp(18), dp(22), dp(18))
      background = glassSurfaceDrawable(22, elevated = true)
      visibility = View.GONE
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.WRAP_CONTENT,
        FrameLayout.LayoutParams.WRAP_CONTENT,
        Gravity.BOTTOM or Gravity.END,
      ).apply {
        setMargins(0, 0, dp(24), dp(72))
      }
    }
    nextOverlayTitle = TextView(this).apply {
      setTextColor(Color.WHITE)
      textSize = 14f
      setTypeface(null, Typeface.BOLD)
      setPadding(0, 0, 0, dp(10))
    }
    val overlayBtns = LinearLayout(this).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER
    }
    val cancelNextBtn = makeGlassButton("Cancel") { cancelNextCountdown() }.apply {
      (layoutParams as? LinearLayout.LayoutParams)?.rightMargin = dp(8)
    }
    val playNowBtn = makeGlassButton("Play Next Now") { requestNextEpisode() }.apply {
      styleGlassPill(this, active = true)
      setPadding(dp(14), dp(8), dp(14), dp(8))
      layoutParams = LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.WRAP_CONTENT,
        LinearLayout.LayoutParams.WRAP_CONTENT,
      ).apply { leftMargin = dp(8) }
    }
    overlayBtns.addView(cancelNextBtn)
    overlayBtns.addView(playNowBtn)
    nextOverlay?.addView(nextOverlayTitle)
    nextOverlay?.addView(overlayBtns)
    root.addView(nextOverlay)

    // --- In-player episode loading overlay (next/prev swap) ---
    // Shown the instant Next/Prev is tapped; the current video
    // keeps playing behind it until the frontend swaps the stream
    // via onNewIntent. Not clickable, so gestures/controls still
    // work around it. Same pill loader as buffering.
    episodeLoadingOverlay = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      gravity = Gravity.CENTER_HORIZONTAL
      setPadding(dp(22), dp(18), dp(22), dp(18))
      background = glassSurfaceDrawable(22, elevated = true)
      visibility = View.GONE
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.WRAP_CONTENT,
        FrameLayout.LayoutParams.WRAP_CONTENT,
        Gravity.CENTER,
      )
    }
    episodeLoadingTitle = TextView(this).apply {
      setTextColor(Color.WHITE)
      textSize = 14f
      setTypeface(null, Typeface.BOLD)
      gravity = Gravity.CENTER
      setPadding(0, 0, 0, dp(12))
    }
    episodeLoadingPill = PillLoaderView(this).apply {
      layoutParams = LinearLayout.LayoutParams(dp(65), dp(30))
    }
    episodeLoadingOverlay?.addView(episodeLoadingTitle)
    episodeLoadingOverlay?.addView(episodeLoadingPill)
    root.addView(episodeLoadingOverlay)

    // --- In-player error card (user 2026-12-28: clean, easy CTA) ---
    // Full-screen clean dim, one minimal fake-glass card centred:
    // plain title, one short reason, ONE large white primary button
    // ("Try another source" = fresh re-resolve/fallback), quiet
    // "Back" under it. No raw codes, no controls through/overlap.
    episodeErrorOverlay = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      gravity = Gravity.CENTER
      setPadding(dp(24), dp(24), dp(24), dp(24))
      setBackgroundColor(0xB8000000.toInt())
      visibility = View.GONE
      isClickable = true
      layoutParams = FrameLayout.LayoutParams(
        FrameLayout.LayoutParams.MATCH_PARENT,
        FrameLayout.LayoutParams.MATCH_PARENT,
      )
    }
    val episodeErrorCard = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      gravity = Gravity.CENTER_HORIZONTAL
      setPadding(dp(24), dp(24), dp(24), dp(20))
      background = glassSurfaceDrawable(24, elevated = true)
      layoutParams = LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.MATCH_PARENT,
        LinearLayout.LayoutParams.WRAP_CONTENT,
      ).apply { width = minOf(dp(420), resources.displayMetrics.widthPixels - dp(48)) }
    }
    val episodeErrorTitle = TextView(this).apply {
      text = "Couldn't play this source"
      setTextColor(Color.WHITE)
      textSize = 19f
      setTypeface(null, Typeface.BOLD)
      gravity = Gravity.CENTER
      setPadding(0, 0, 0, dp(8))
    }
    episodeErrorText = TextView(this).apply {
      setTextColor(0xFFB8BEC9.toInt())
      textSize = 14f
      gravity = Gravity.CENTER
      setPadding(0, 0, 0, dp(20))
    }
    val tryAnotherBtn = TextView(this).apply {
      text = "Try another source"
      textSize = 16f
      setTextColor(Color.parseColor("#07080B"))
      setTypeface(null, Typeface.BOLD)
      gravity = Gravity.CENTER
      setPadding(dp(20), dp(15), dp(20), dp(15))
      background = GradientDrawable().apply {
        cornerRadius = dp(999).toFloat()
        setColor(Color.WHITE)
      }
      isClickable = true
      setOnClickListener { retryPendingEpisode() }
      layoutParams = LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.MATCH_PARENT,
        LinearLayout.LayoutParams.WRAP_CONTENT,
      )
    }
    val errorBackBtn = TextView(this).apply {
      text = "Back"
      textSize = 14f
      setTextColor(0xFFB8BEC9.toInt())
      gravity = Gravity.CENTER
      setPadding(dp(20), dp(14), dp(20), dp(4))
      isClickable = true
      setOnClickListener { dismissEpisodeLoadError() }
      layoutParams = LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.WRAP_CONTENT,
        LinearLayout.LayoutParams.WRAP_CONTENT,
      )
    }
    episodeErrorCard.addView(episodeErrorTitle)
    episodeErrorCard.addView(episodeErrorText)
    episodeErrorCard.addView(tryAnotherBtn)
    episodeErrorCard.addView(errorBackBtn)
    episodeErrorOverlay?.addView(episodeErrorCard)
    root.addView(episodeErrorOverlay)

    // Sync topBar + episodeBar with ExoPlayer controller visibility.
    playerView.setControllerVisibilityListener(PlayerView.ControllerVisibilityListener { visibility ->
      // PiP window shows video only; never resurrect the bars there.
      // Same while the plain-words error card is up: no controls
      // sitting dimmed behind it (Retry / Stay here are the only
      // actions; dismissing restores the bars via showController).
      val barsVisibility = if (inPipMode || episodeErrorShowing) View.GONE else visibility
      topBar.visibility = barsVisibility
      episodeBar.visibility = barsVisibility
      // Deliberately do NOT close the settings sheet when the
      // controller hides: the sheet stays until the user closes it
      // (✕ / Back / tap outside). While it is open the auto-hide
      // timeout is disabled anyway (see toggleSettingsSheet).
    })

    // Attach MX Player-style gesture handler to playerView.
    attachGestureControls()

    setContentView(root)
    applyBrightness()
    registerPipReceiver()
    initializePlayer()
    updatePipParams()
  }

  private fun buildSettingsSheet(): ScrollView {
    val scroll = object : ScrollView(this) {
      override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val maxH = (resources.displayMetrics.heightPixels - dp(184)).coerceAtLeast(dp(180))
        val clampedH = MeasureSpec.makeMeasureSpec(maxH, MeasureSpec.AT_MOST)
        super.onMeasure(widthMeasureSpec, clampedH)
      }
    }.apply {
      visibility = View.GONE
      isVerticalScrollBarEnabled = false
      background = liquidGlassSettingsDrawable()
      elevation = dp(12).toFloat()
      layoutParams = FrameLayout.LayoutParams(
        dp(320),
        FrameLayout.LayoutParams.WRAP_CONTENT,
        Gravity.TOP or Gravity.END,
      ).apply {
        setMargins(dp(16), dp(60), dp(16), dp(124))
      }
    }

    val col = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      setPadding(dp(14), dp(10), dp(14), dp(12))
    }

    // Header row
    val header = LinearLayout(this).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      setPadding(0, 0, 0, dp(4))
    }
    val headerTitle = TextView(this).apply {
      text = "Player Settings"
      textSize = 13.5f
      setTypeface(null, Typeface.BOLD)
      setTextColor(Color.WHITE)
      layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
    }
    val closeBtn = TextView(this).apply {
      text = "✕"
      textSize = 13f
      setTextColor(Color.WHITE)
      setPadding(dp(8), dp(2), dp(4), dp(2))
      setOnClickListener { toggleSettingsSheet(forceClose = true) }
    }
    header.addView(headerTitle)
    header.addView(closeBtn)
    col.addView(header)

    fun addSectionLabel(title: String) {
      col.addView(TextView(this).apply {
        text = title.uppercase()
        textSize = 10f
        letterSpacing = 0.08f
        setTypeface(null, Typeface.BOLD)
        setTextColor(Color.parseColor("#E6ECF8"))
        setPadding(0, dp(6), 0, dp(4))
      })
    }

    fun addPillRow(buildPills: (LinearLayout) -> Unit) {
      val hScroll = HorizontalScrollView(this).apply {
        isHorizontalScrollBarEnabled = false
      }
      val row = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
      }
      buildPills(row)
      hScroll.addView(row)
      col.addView(hScroll)
    }

    // 1. Video Quality
    addSectionLabel("Video Quality")
    addPillRow { row ->
      qualityRow = row
      rebuildQualityPills()
    }

    // 2. Audio — the file's actual tracks (Hindi/English/...), rebuilt
    // from Media3 track info; never invented languages.
    addSectionLabel("Audio")
    addPillRow { row ->
      audioRow = row
      rebuildAudioPills()
    }

    // 3. Captions (Off | Default | Yellow | Large — fits on one row so Aspect Ratio never clips)
    addSectionLabel("Captions")
    captionTogglePills.clear()
    captionThemePills.clear()
    addPillRow { row ->
      val offPill = makeSettingsPill("Off", !captionsEnabled) {
        if (captionsEnabled) {
          toggleCaptions()
        }
        refreshSettingsSelections()
      }
      captionTogglePills.add(false to offPill)
      row.addView(offPill)

      val themes = listOf("default" to "Default", "yellow" to "Yellow", "large" to "Large")
      themes.forEach { (key, label) ->
        val pill = makeSettingsPill(label, captionsEnabled && captionTheme == key) {
          if (!captionsEnabled) {
            toggleCaptions()
          }
          captionTheme = key
          // Report it so the next video opens with this caption style.
          currentCaptionTheme = key
          applyCaptionStyle()
          refreshSettingsSelections()
        }
        captionThemePills.add(key to pill)
        row.addView(pill)
      }
    }

    // 4. Playback Speed
    addSectionLabel("Playback Speed")
    speedPills.clear()
    addPillRow { row ->
      speeds.forEachIndexed { idx, s ->
        val label = if (s == 1.0f) "1x" else "${s}x"
        val pill = makeSettingsPill(label, idx == speedIndex) {
          speedIndex = idx
          exoPlayer?.setPlaybackSpeed(speeds[speedIndex])
          // Report it so the next video opens at this speed.
          currentSpeed = speeds[speedIndex]
          audioPrefs().edit().putFloat("pref_speed", currentSpeed).apply()
          refreshSettingsSelections()
        }
        speedPills.add(idx to pill)
        row.addView(pill)
      }
    }

    // 5. Aspect Ratio
    addSectionLabel("Aspect Ratio")
    aspectPills.clear()
    addPillRow { row ->
      aspectLabels.forEachIndexed { idx, label ->
        val pill = makeSettingsPill(label, idx == aspectIndex) {
          aspectIndex = idx
          playerView.resizeMode = aspectModes[aspectIndex]
          // Fit preference persists for every other video + restart.
          currentAspect = aspectLabels[aspectIndex].lowercase()
          audioPrefs().edit().putString("pref_aspect", currentAspect).apply()
          refreshSettingsSelections()
        }
        aspectPills.add(idx to pill)
        row.addView(pill)
      }
    }

    scroll.addView(col)
    return scroll
  }

  private fun makeSettingsPill(label: String, active: Boolean, onClick: () -> Unit): TextView {
    return TextView(this).apply {
      text = label
      textSize = 11.5f
      gravity = Gravity.CENTER
      setPadding(dp(11), dp(4), dp(11), dp(4))
      styleGlassPill(this, active)
      layoutParams = LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.WRAP_CONTENT,
        LinearLayout.LayoutParams.WRAP_CONTENT,
      ).apply { rightMargin = dp(6) }
      setOnClickListener { onClick() }
    }
  }


  private fun audioPrefs() =
    getSharedPreferences("moviebox_player", Context.MODE_PRIVATE)

  // Preferred audio language, persisted across files. Hindi by
  // default (user's preference); picking a track updates it.
  private fun preferredAudioLanguage(): String =
    audioPrefs().getString("pref_audio_language", "hi") ?: "hi"

  private fun audioTrackLabel(
    language: String?,
    label: String?,
    channelCount: Int,
    index: Int,
  ): String {
    val lang = language?.trim()?.lowercase()
    val base = when {
      !lang.isNullOrEmpty() && lang != "und" -> {
        val name = Locale(lang).getDisplayLanguage(Locale.ENGLISH)
        if (name.isNotBlank() && !name.equals(lang, ignoreCase = true)) {
          name.replaceFirstChar { it.uppercase() }
        } else {
          lang.uppercase()
        }
      }
      !label.isNullOrBlank() -> label.trim()
      else -> "Audio ${index + 1}"
    }
    val channels = when (channelCount) {
      1 -> "Mono"
      2 -> "Stereo"
      6 -> "5.1"
      8 -> "7.1"
      else -> if (channelCount > 0) "${channelCount}ch" else ""
    }
    return if (channels.isEmpty()) base else "$base · $channels"
  }

  private fun rebuildAudioPills() {
    val row = audioRow ?: return
    row.removeAllViews()
    val tracks = lastTracks
    data class Opt(
      val group: Tracks.Group,
      val index: Int,
      val label: String,
      val language: String?,
      val rawLabel: String?,
      val supported: Boolean,
      val selected: Boolean,
    )
    val options = mutableListOf<Opt>()
    if (tracks != null) {
      var n = 0
      for (group in tracks.groups) {
        if (group.type != C.TRACK_TYPE_AUDIO) continue
        for (i in 0 until group.length) {
          val format = group.getTrackFormat(i)
          options.add(
            Opt(
              group = group,
              index = i,
              label = audioTrackLabel(format.language, format.label, format.channelCount, n),
              language = format.language?.trim()?.lowercase(),
              rawLabel = format.label,
              supported = group.isTrackSupported(i),
              selected = group.isTrackSelected(i),
            ),
          )
          n += 1
        }
      }
    }
    if (options.isEmpty()) {
      val pill = makeSettingsPill(if (tracks == null) "Loading…" else "No audio tracks", false) {}
      pill.alpha = 0.55f
      row.addView(pill)
      return
    }
    // Disambiguate identical labels (e.g. two Hindi Stereo tracks).
    val counts = options.groupingBy { it.label }.eachCount()
    val seen = mutableMapOf<String, Int>()
    options.forEach { opt ->
      var label = opt.label
      if ((counts[label] ?: 0) > 1) {
        val k = (seen[label] ?: 0) + 1
        seen[label] = k
        label = "$label $k"
      }
      val pill = makeSettingsPill(label, opt.selected) {
        if (!opt.supported) {
          Toast.makeText(
            this,
            "This audio track isn't supported on this device",
            Toast.LENGTH_SHORT,
          ).show()
        } else if (!opt.selected) {
          selectAudioTrack(opt.group, opt.index, opt.language, opt.rawLabel, opt.label)
        }
      }
      if (!opt.supported) pill.alpha = 0.45f
      row.addView(pill)
    }
  }

  // Switch audio live (no restart) and remember the language so the
  // next file with that track auto-selects it.
  private fun selectAudioTrack(
    group: Tracks.Group,
    index: Int,
    language: String?,
    rawLabel: String?,
    displayLabel: String,
  ) {
    val selector = trackSelector ?: return
    val builder = selector.buildUponParameters()
      .setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, index))
    val lang = language?.takeIf { it.isNotEmpty() && it != "und" }
    if (lang != null) builder.setPreferredAudioLanguage(lang)
    // Media3 1.5.1 has no setPreferredAudioLabels on the parameters
    // builder (preview #42 failed on it) — language preference only.
    selector.parameters = builder.build()
    audioPrefs().edit().apply {
      if (lang != null) putString("pref_audio_language", lang)
      if (!rawLabel.isNullOrBlank()) putString("pref_audio_label", rawLabel)
      apply()
    }
    showSeekFeedback("Audio: ${displayLabel.substringBefore(" ·")}")
  }

  private fun rebuildQualityPills() {
    val row = qualityRow ?: return
    row.removeAllViews()
    qualityPills.clear()

    if (releaseQualities.size > 1) {
      releaseQualities.forEach { opt ->
        // Full and preview streams share the same base quality ("1080p"),
        // so the active pill must match on URL, not label.
        val isActive = isPlayingOption(opt)
        val pill = makeSettingsPill(opt.label, isActive) {
          if (!isPlayingOption(opt)) {
            switchReleaseQuality(opt)
          }
        }
        // Key the pill by URL so refreshSettingsSelections can highlight
        // the playing option (label alone can't tell full vs preview apart).
        qualityPills.add(opt.url to pill)
        row.addView(pill)
      }
    } else if (detectedTrackHeights.size > 1) {
      val autoPill = makeSettingsPill("Auto", qualityPref == "auto") {
        qualityPref = "auto"
        currentQuality = qualityPref
        applyQuality()
        refreshSettingsSelections()
      }
      qualityPills.add("auto" to autoPill)
      row.addView(autoPill)
      detectedTrackHeights.sortedDescending().forEach { h ->
        val key = "${h}p"
        val pill = makeSettingsPill(key, qualityPref.equals(key, ignoreCase = true)) {
          qualityPref = key
          currentQuality = qualityPref
          applyQuality()
          refreshSettingsSelections()
        }
        qualityPills.add(key to pill)
        row.addView(pill)
      }
    } else if (detectedTrackHeights.size == 1) {
      val label = "${detectedTrackHeights[0]}p · Single Source"
      val pill = makeSettingsPill(label, true) {}
      qualityPills.add(label to pill)
      row.addView(pill)
    } else {
      qualities.forEachIndexed { idx, q ->
        val pill = makeSettingsPill(qualityLabels[idx], q.equals(qualityPref, ignoreCase = true)) {
          qualityPref = q
          currentQuality = qualityPref
          applyQuality()
          refreshSettingsSelections()
        }
        qualityPills.add(q to pill)
        row.addView(pill)
      }
    }
  }

  // True when `opt` is the stream currently playing. Full and preview
  // streams share a base quality, so this matches on URL, not label.
  private fun isPlayingOption(opt: QualityOption): Boolean =
    (opt.url.isNotEmpty() && (opt.url == streamUrl || opt.url == proxyUrl)) ||
      (opt.proxyUrl.isNotEmpty() && (opt.proxyUrl == streamUrl || opt.proxyUrl == proxyUrl))

  private fun switchReleaseQuality(opt: QualityOption) {
    // Keep the bare quality ("1080p") so maxHeight parsing and saved prefs
    // keep working; the "(Preview)" tag lives on the pill label only.
    qualityPref = opt.label.removeSuffix(" (Preview)")
    // Report it so the next video opens at this quality cap.
    currentQuality = qualityPref
    savedPosition = exoPlayer?.currentPosition?.coerceAtLeast(0L) ?: savedPosition
    savedPlayWhenReady = exoPlayer?.playWhenReady ?: true
    streamUrl = opt.url
    proxyUrl = opt.proxyUrl
    headerPairs = ArrayList(opt.headers)
    isLocal = opt.isLocal
    retriedWithProxy = false
    refreshSettingsSelections()
    showSeekFeedback("Quality: ${opt.label}")
    initializePlayer()
  }

  private fun refreshSettingsSelections() {
    qualityPills.forEach { (q, tv) ->
      // Release-quality pills are keyed by URL (see rebuildQualityPills);
      // the other branches key by quality string ("auto", "720p", ...).
      val isSelected = q.equals(qualityPref, ignoreCase = true) ||
        q == streamUrl || q == proxyUrl ||
        (qualityPills.size == 1 && q.contains("Single Source"))
      styleGlassPill(tv, isSelected)
    }
    captionTogglePills.forEach { (en, tv) -> styleGlassPill(tv, en == captionsEnabled) }
    captionThemePills.forEach { (th, tv) -> styleGlassPill(tv, captionsEnabled && th == captionTheme) }
    speedPills.forEach { (idx, tv) -> styleGlassPill(tv, idx == speedIndex) }
    aspectPills.forEach { (idx, tv) -> styleGlassPill(tv, idx == aspectIndex) }
  }

  private fun setVolumeBoost(pct: Int, persist: Boolean) {
    volumeBoostPct = pct.coerceIn(100, 200)
    applyVolumeBoost()
    if (persist) persistVolumeBoost()
  }

  private fun persistVolumeBoost() {
    audioPrefs().edit().putInt("volume_boost_pct", volumeBoostPct).apply()
  }

  /**
   * Applies the boost through a LoudnessEnhancer on ExoPlayer's audio
   * session. LoudnessEnhancer is a plain Android API (since API 19;
   * minSdk here is 24) — Media3 1.5.1 has no built-in gain audio
   * processor, so this avoids a custom AudioProcessor. Gain is capped
   * at +6dB (200%): 20*log10(2) = 6.02dB, expressed in millibels.
   * Signals past the sample range are compressed by the effect rather
   * than hard-clipped. Some devices refuse the effect; that failure is
   * caught and reported once in plain words, playback continues.
   *
   * The session id can be unset right after player creation; the
   * AnalyticsListener in initializePlayer re-calls this when the real
   * session arrives or changes (new media, quality switch, retry).
   * NOTE: Player.Listener.onAudioSessionIdChanged does NOT exist in
   * Media3 1.5.1 (it arrived in 1.8) — AnalyticsListener is the
   * 1.5.1 route, same class of trap as setPreferredAudioLabels (#42).
   */
  private fun applyVolumeBoost() {
    val sessionId = exoPlayer?.audioSessionId ?: 0
    if (sessionId == 0) return // C.AUDIO_SESSION_ID_UNSET; listener retries
    try {
      if (volumeBoostPct <= 100) {
        loudnessEnhancer?.enabled = false
        return
      }
      var enhancer = loudnessEnhancer
      if (enhancer == null || enhancerSessionId != sessionId) {
        releaseLoudnessEnhancer()
        enhancer = LoudnessEnhancer(sessionId)
        loudnessEnhancer = enhancer
        enhancerSessionId = sessionId
      }
      val gainMb = (2000.0 * log10(volumeBoostPct / 100.0)).roundToInt().coerceIn(0, 600)
      enhancer.setTargetGain(gainMb)
      enhancer.enabled = true
    } catch (_: Exception) {
      releaseLoudnessEnhancer()
      if (!boostUnavailableShown) {
        boostUnavailableShown = true
        Toast.makeText(
          this,
          "Volume boost isn't supported on this device",
          Toast.LENGTH_SHORT,
        ).show()
      }
    }
  }

  private fun releaseLoudnessEnhancer() {
    try {
      loudnessEnhancer?.release()
    } catch (_: Exception) {
    }
    loudnessEnhancer = null
    enhancerSessionId = 0
  }

  // --- Picture-in-picture ---

  private fun pipSupported(): Boolean =
    Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
      packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)

  private val pipReceiver = object : BroadcastReceiver() {
    override fun onReceive(context: Context?, intent: Intent?) {
      if (intent?.action != ACTION_PIP_CONTROL) return
      when (intent.getIntExtra(EXTRA_PIP_ACTION, 0)) {
        PIP_ACTION_PLAY_PAUSE -> {
          val player = exoPlayer ?: return
          if (player.isPlaying) player.pause() else player.play()
          updatePipParams()
        }
        PIP_ACTION_NEXT -> {
          if (nextSeason > 0 && nextEpisode > 0) requestNextEpisode()
        }
        PIP_ACTION_CLOSE -> closeFromPip()
      }
    }
  }

  private fun registerPipReceiver() {
    if (!pipSupported() || pipReceiverRegistered) return
    val filter = IntentFilter(ACTION_PIP_CONTROL)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      // API 33+ requires an export flag for non-system broadcasts.
      // The PiP PendingIntent is created by this app, so SystemUI
      // sending it still counts as this app and NOT_EXPORTED is right.
      registerReceiver(pipReceiver, filter, Context.RECEIVER_NOT_EXPORTED)
    } else {
      registerReceiver(pipReceiver, filter)
    }
    pipReceiverRegistered = true
  }

  @RequiresApi(Build.VERSION_CODES.O)
  private fun pipRemoteAction(action: Int, iconRes: Int, title: String): RemoteAction {
    val intent = Intent(ACTION_PIP_CONTROL)
      .setPackage(packageName)
      .putExtra(EXTRA_PIP_ACTION, action)
    val pending = PendingIntent.getBroadcast(
      this,
      action,
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
    return RemoteAction(Icon.createWithResource(this, iconRes), title, title, pending)
  }

  @RequiresApi(Build.VERSION_CODES.O)
  private fun buildPipParams(): PictureInPictureParams {
    val builder = PictureInPictureParams.Builder()
    // Android throws IllegalArgumentException outside 0.418410..2.39.
    val ratio = if (videoWidthPx > 0 && videoHeightPx > 0) {
      (videoWidthPx.toFloat() / videoHeightPx.toFloat()).coerceIn(0.41841f, 2.39f)
    } else {
      16f / 9f
    }
    builder.setAspectRatio(Rational((ratio * 1000f).roundToInt(), 1000))
    val playing = exoPlayer?.isPlaying == true
    val actions = mutableListOf(
      pipRemoteAction(
        PIP_ACTION_PLAY_PAUSE,
        if (playing) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play,
        if (playing) "Pause" else "Play",
      ),
    )
    if (nextSeason > 0 && nextEpisode > 0) {
      actions.add(
        pipRemoteAction(PIP_ACTION_NEXT, android.R.drawable.ic_media_next, "Next episode"),
      )
    }
    // Explicit ✕ next to play/pause (and next): drag-to-dismiss is
    // system-provided but not discoverable for everyone.
    // ic_menu_close_clear_cancel is a stock android.R drawable
    // (API 1+), same family as the ic_media_* icons above.
    actions.add(
      pipRemoteAction(
        PIP_ACTION_CLOSE,
        android.R.drawable.ic_menu_close_clear_cancel,
        "Close",
      ),
    )
    builder.setActions(actions)
    val rect = Rect()
    if (playerView.getGlobalVisibleRect(rect) && !rect.isEmpty) {
      builder.setSourceRectHint(rect)
    }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
      // Android 12+: system auto-enters PiP on leave, but only while
      // actually playing — a paused video stays a paused activity.
      builder.setAutoEnterEnabled(playing)
    }
    return builder.build()
  }

  private fun updatePipParams() {
    if (!pipSupported() || isFinishing) return
    try {
      setPictureInPictureParams(buildPipParams())
    } catch (_: Exception) {
      // PiP params are best-effort (e.g. activity already going away).
    }
  }

  /** Any back = minimize (PiP), playback continues. Explicit ✕ on
   *  the mini player still closes (closeFromPip). */
  private fun minimizePlayer() {
    if (inPipMode || isInPictureInPictureMode) return
    if (pipSupported()) {
      enterPip()
    } else {
      minimizedWithoutPip = true
      moveTaskToBack(true)
    }
  }

  private fun enterPip() {
    if (!pipSupported()) {
      Toast.makeText(this, "Picture-in-picture isn't available on this device", Toast.LENGTH_SHORT)
        .show()
      return
    }
    if (settingsSheet.visibility == View.VISIBLE) {
      toggleSettingsSheet(forceClose = true)
    }
    val entered = try {
      enterPictureInPictureMode(buildPipParams())
    } catch (_: Exception) {
      false
    }
    if (!entered) {
      Toast.makeText(this, "Couldn't start picture-in-picture", Toast.LENGTH_SHORT).show()
    }
  }

  // PiP ✕ (and drag-dismiss below): same exit as the top-left
  // arrow. finish() runs onDestroy, which flips `closed` so the
  // frontend stops polling and stops any torrent stream feeding
  // this player, and releasePlayer saves the resume position.
  private fun closeFromPip() {
    wasInPipMode = false
    exoPlayer?.pause()
    finish()
  }

  // True only for a drag-dismissed PiP window: we were in PiP, PiP
  // is now gone, and the activity reached onStop without a
  // fullscreen onResume in between (expanding PiP resumes instead,
  // and plain backgrounding from fullscreen never sets wasInPipMode
  // without an intervening resume clearing it).
  private fun pipDismissed(): Boolean =
    wasInPipMode && !inPipMode && !isInPictureInPictureMode && !isFinishing

  private fun toggleSettingsSheet(forceClose: Boolean = false) {
    val show = !forceClose && settingsSheet.visibility != View.VISIBLE
    if (show) {
      refreshSettingsSelections()
      // Grow-out from the settings gear, like the liquid-glass
      // popups elsewhere in the app: the sheet swells out of the
      // gear (scale + fade, slight overshoot, then settles). The
      // pivot is the gear's centre in the sheet's own coordinates —
      // measured after layout, since the sheet was GONE until now.
      // No auto-dismiss is added anywhere: the sheet stays open
      // while the user tweaks settings (keepControlsAwakeForSettings
      // already holds the controls awake for it).
      val token = ++settingsSheetAnimToken
      settingsSheet.animate().cancel()
      settingsSheet.visibility = View.VISIBLE
      settingsSheet.alpha = 0f
      settingsSheet.scaleX = 0.92f
      settingsSheet.scaleY = 0.92f
      styleBareGear(active = true)
      keepControlsAwakeForSettings()
      settingsSheet.post {
        if (token == settingsSheetAnimToken) {
          val gearLoc = IntArray(2)
          settingsBtn.getLocationOnScreen(gearLoc)
          val sheetLoc = IntArray(2)
          settingsSheet.getLocationOnScreen(sheetLoc)
          settingsSheet.pivotX = (gearLoc[0] + settingsBtn.width / 2f) - sheetLoc[0]
          settingsSheet.pivotY = (gearLoc[1] + settingsBtn.height / 2f) - sheetLoc[1]
          settingsSheet.animate()
            .scaleX(1f)
            .scaleY(1f)
            .alpha(1f)
            .setDuration(280L)
            .setInterpolator(OvershootInterpolator(1.5f))
            .withLayer()
            .start()
        }
      }
    } else {
      if (settingsSheet.visibility != View.VISIBLE) {
        // Already hidden: nothing to animate. Just make sure the
        // gear and the controls timeout are in their resting state.
        styleBareGear(active = false)
        playerView.controllerShowTimeoutMs = CONTROLS_TIMEOUT_MS
        if (!inPipMode) playerView.showController()
        return
      }
      // Shrink + fade back towards the gear; only hide at the end,
      // and only if nothing reopened the sheet meanwhile (the token
      // also guards the posted open runnable above).
      val token = ++settingsSheetAnimToken
      settingsSheet.animate().cancel()
      settingsSheet.animate()
        .scaleX(0.94f)
        .scaleY(0.94f)
        .alpha(0f)
        .setDuration(180L)
        .setInterpolator(DecelerateInterpolator())
        .withLayer()
        .withEndAction {
          if (token == settingsSheetAnimToken) {
            settingsSheet.visibility = View.GONE
            settingsSheet.scaleX = 1f
            settingsSheet.scaleY = 1f
            settingsSheet.alpha = 1f
          }
        }
        .start()
      styleBareGear(active = false)
      // Restore the normal auto-hide countdown (restarted from now)
      // so controls don't stay on screen forever after closing.
      playerView.controllerShowTimeoutMs = CONTROLS_TIMEOUT_MS
      if (!inPipMode) playerView.showController()
    }
  }

  // While the settings sheet (quality / audio / captions / speed /
  // aspect — all sections of this one panel) is open,
  // the controls auto-hide timer must not run: a timeout of 0 means
  // "never auto-hide" in Media3, so nothing closes under the user's
  // finger while they are choosing. Called again on every touch
  // inside the sheet (dispatchTouchEvent) as a belt-and-braces reset.
  private fun keepControlsAwakeForSettings() {
    playerView.controllerShowTimeoutMs = 0
    playerView.showController()
  }

  override fun dispatchTouchEvent(event: MotionEvent): Boolean {
    if (event.actionMasked == MotionEvent.ACTION_DOWN &&
      ::settingsSheet.isInitialized &&
      settingsSheet.visibility == View.VISIBLE
    ) {
      val loc = IntArray(2)
      settingsSheet.getLocationOnScreen(loc)
      val x = event.rawX
      val y = event.rawY
      if (x >= loc[0] && x < loc[0] + settingsSheet.width &&
        y >= loc[1] && y < loc[1] + settingsSheet.height
      ) {
        keepControlsAwakeForSettings()
      }
    }
    return super.dispatchTouchEvent(event)
  }

  // Back, in order: (1) settings sheet open -> close the sheet;
  // (2) video playing (or buffering with play intent) and PiP
  // supported -> shrink into the corner PiP window and keep
  // playing, like MX Player; (3) paused / ended / no PiP -> leave
  // the player as before. The top-left arrow always exits fully.
  // playWhenReady (not isPlaying) is the test so a momentary
  // buffering stall still goes to PiP instead of exiting, while a
  // user-paused video (playWhenReady=false) exits.
  override fun onKeyDown(keyCode: Int, event: android.view.KeyEvent?): Boolean {
    if (keyCode != android.view.KeyEvent.KEYCODE_BACK ||
      (event?.repeatCount ?: 0) > 0
    ) {
      return super.onKeyDown(keyCode, event)
    }
    if (::settingsSheet.isInitialized &&
      settingsSheet.visibility == View.VISIBLE
    ) {
      toggleSettingsSheet(forceClose = true)
      return true
    }
    val player = exoPlayer
    if (!inPipMode && pipSupported() && player != null &&
      player.playWhenReady &&
      player.playbackState != Player.STATE_IDLE &&
      player.playbackState != Player.STATE_ENDED
    ) {
      enterPip()
      return true
    }
    return super.onKeyDown(keyCode, event)
  }

  private fun startHoldSpeed() {
    val player = exoPlayer ?: return
    if (holdSpeedActive || !player.isPlaying) return
    if (settingsSheet.visibility == View.VISIBLE) {
      toggleSettingsSheet(forceClose = true)
    }
    // Remember the real current speed (settings pill or anything else)
    // so release returns to exactly that, not a hardcoded 1x.
    speedBeforeHold = player.playbackParameters.speed
    holdSpeedActive = true
    player.setPlaybackSpeed(2f)
    speedHud.text = "2x"
    speedHud.visibility = View.VISIBLE
  }

  private fun endHoldSpeed(restore: Boolean = true) {
    if (!holdSpeedActive) return
    holdSpeedActive = false
    speedHud.visibility = View.GONE
    if (restore) {
      exoPlayer?.setPlaybackSpeed(speedBeforeHold)
    }
  }

  private fun formatTimeMs(ms: Long): String {
    val totalSec = (ms / 1000L).coerceAtLeast(0L)
    val h = totalSec / 3600L
    val m = (totalSec % 3600L) / 60L
    val sec = totalSec % 60L
    return if (h > 0) {
      String.format(Locale.US, "%d:%02d:%02d", h, m, sec)
    } else {
      String.format(Locale.US, "%d:%02d", m, sec)
    }
  }

  /**
   * All touch gestures on the video surface. One touch, one winner:
   * a direction locks only past twice the touch slop with 1.5x
   * dominance over the other axis, so horizontal slide-seek never
   * fights vertical brightness/volume, and a still finger past the
   * long-press timeout becomes hold-for-2x instead. Touches
   * starting in the side/top system edge zones are passed through
   * untouched (back gesture / notification shade). Double-tap
   * +-10s stays on the GestureDetector. Everything here works with
   * the controller hidden because the listener sits on playerView
   * itself, under the controller overlay.
   * Modes: 0=undecided, 1=brightness, 2=volume, 3=slide-seek,
   * 4=ignore until finger lifts (second finger / edge / cancelled).
   */
  private fun attachGestureControls() {
    val touchSlop = ViewConfiguration.get(this).scaledTouchSlop
    var downX = 0f
    var downY = 0f
    var gestureMode = 0
    var startBrightness = 0.5f
    var startVolumeRatio = 0.5f
    var startBoostPct = 100
    var slideStartMs = 0L
    var slideTargetMs = 0L
    var slideDurationMs = 0L
    // Travel already spent reaching the direction lock; subtracted
    // from later movement so values start from the lock point with
    // no jump.
    var lockDx = 0f
    var lockDy = 0f
    // Touch began in a system edge zone (see listener): the whole
    // touch is passed through untouched until the finger lifts.
    var edgeTouchIgnored = false

    val holdRunnable = Runnable {
      if (gestureMode == 0) startHoldSpeed()
    }

    val detector = GestureDetector(this, object : GestureDetector.SimpleOnGestureListener() {
      override fun onSingleTapConfirmed(e: MotionEvent): Boolean {
        if (settingsSheet.visibility == View.VISIBLE) {
          toggleSettingsSheet(forceClose = true)
          return true
        }
        if (playerView.isControllerFullyVisible) {
          playerView.hideController()
        } else {
          playerView.showController()
        }
        return true
      }

      override fun onDoubleTap(e: MotionEvent): Boolean {
        val player = exoPlayer ?: return false
        val isRight = e.x >= (playerView.width / 2f)
        val deltaMs = if (isRight) 10_000L else -10_000L
        val dur = if (player.duration != C.TIME_UNSET) player.duration else Long.MAX_VALUE
        val target = (player.currentPosition + deltaMs).coerceIn(0L, dur)
        player.seekTo(target)
        showSeekFeedback(if (isRight) "+10s ↻" else "↺ -10s")
        return true
      }
    })

    playerView.setOnTouchListener { v, event ->
      // Landscape edge exclusion: a touch starting within 28dp of
      // either side edge (system back gesture) or 44dp of the top
      // (notification shade) must never start brightness/volume,
      // slide-seek, hold-2x or double-tap. Return false and do not
      // feed the GestureDetector, so the system gesture owns it.
      // The whole touch stays ignored until it lifts, in case move
      // events still reach this listener after a refused down.
      if (edgeTouchIgnored) {
        if (event.actionMasked == MotionEvent.ACTION_UP ||
          event.actionMasked == MotionEvent.ACTION_CANCEL
        ) {
          edgeTouchIgnored = false
        }
        return@setOnTouchListener false
      }
      if (event.actionMasked == MotionEvent.ACTION_DOWN && v.width > 0 &&
        (event.x < dp(28) || event.x > v.width - dp(28) || event.y < dp(44))
      ) {
        edgeTouchIgnored = true
        gestureMode = 4
        uiHandler.removeCallbacks(holdRunnable)
        return@setOnTouchListener false
      }
      // Error card up: Retry / Stay here are the only actions.
      // Consume video-surface touches so a tap cannot toggle the
      // controller back on behind the card (edge system gestures
      // above still pass through).
      if (episodeErrorShowing) {
        return@setOnTouchListener true
      }
      detector.onTouchEvent(event)
      when (event.actionMasked) {
        MotionEvent.ACTION_DOWN -> {
          downX = event.x
          downY = event.y
          gestureMode = 0
          lockDx = 0f
          lockDy = 0f
          startBrightness = if (brightnessPref in 0.02f..1f) brightnessPref else 0.5f
          val maxVol = audioManager.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
          val curVol = audioManager.getStreamVolume(AudioManager.STREAM_MUSIC)
          startVolumeRatio = curVol.toFloat() / maxVol.toFloat()
          startBoostPct = volumeBoostPct
          uiHandler.removeCallbacks(holdRunnable)
          uiHandler.postDelayed(holdRunnable, ViewConfiguration.getLongPressTimeout().toLong())
          true
        }
        MotionEvent.ACTION_POINTER_DOWN -> {
          // Second finger: abandon whatever this touch was doing.
          uiHandler.removeCallbacks(holdRunnable)
          endHoldSpeed()
          if (gestureMode == 3) seekHud.visibility = View.GONE
          gestureMode = 4
          true
        }
        MotionEvent.ACTION_MOVE -> {
          val dx = event.x - downX
          val dy = downY - event.y // upward swipe => positive
          if (holdSpeedActive) {
            // Holding for 2x: movement does not turn into a seek or a
            // volume swipe; releasing the finger ends it.
            return@setOnTouchListener true
          }
          if (gestureMode == 0) {
            // Strong direction lock: twice the touch slop AND a
            // clear 1.5x dominance over the other axis, so a mostly
            // vertical swipe with sideways drift (or the reverse)
            // cannot lock the wrong mode early. Values only change
            // after the lock, measured from the lock point.
            when {
              abs(dx) > touchSlop * 2 && abs(dx) > abs(dy) * 1.5f -> {
                lockDx = dx
                lockDy = dy
                val player = exoPlayer
                val dur = player?.duration ?: C.TIME_UNSET
                if (player != null && dur != C.TIME_UNSET && dur > 0L) {
                  gestureMode = 3
                  slideStartMs = player.currentPosition.coerceIn(0L, dur)
                  slideTargetMs = slideStartMs
                  slideDurationMs = dur
                  if (settingsSheet.visibility == View.VISIBLE) {
                    toggleSettingsSheet(forceClose = true)
                  }
                } else {
                  // Live/unknown length: nothing meaningful to preview.
                  gestureMode = 4
                }
                uiHandler.removeCallbacks(holdRunnable)
              }
              abs(dy) > touchSlop * 2 && abs(dy) > abs(dx) * 1.5f -> {
                lockDx = dx
                lockDy = dy
                gestureMode = if (downX < (v.width / 2f)) 1 else 2
                uiHandler.removeCallbacks(holdRunnable)
                if (settingsSheet.visibility == View.VISIBLE) {
                  toggleSettingsSheet(forceClose = true)
                }
              }
            }
          }
          when (gestureMode) {
            1, 2 -> {
              val span = (v.height * 0.6f).coerceAtLeast(dp(180).toFloat())
              val deltaRatio = (dy - lockDy) / span
              if (gestureMode == 1) {
                val nextB = (startBrightness + deltaRatio).coerceIn(0.02f, 1f)
                brightnessPref = nextB
                // Report it so the next video opens at this brightness.
                currentBrightness = nextB
                applyBrightness()
                showGestureHud(isBrightness = true, nextB, isLeft = true)
              } else {
                // One continuous scale: swipe up fills system volume
                // first, then continues into boost up to 200%; swipe
                // down drains boost back to 100% before lowering
                // system volume. HUD shows the boost % past max.
                val streamRatio: Float
                val boostPct: Int
                if (deltaRatio >= 0f) {
                  val toStream = minOf(deltaRatio, 1f - startVolumeRatio)
                  streamRatio = startVolumeRatio + toStream
                  boostPct = (startBoostPct + (deltaRatio - toStream) * 100f)
                    .roundToInt().coerceIn(100, 200)
                } else {
                  val down = -deltaRatio
                  val toBoost = minOf(down, (startBoostPct - 100) / 100f)
                  boostPct = (startBoostPct - toBoost * 100f)
                    .roundToInt().coerceIn(100, 200)
                  streamRatio = (startVolumeRatio - (down - toBoost)).coerceIn(0f, 1f)
                }
                val maxVol = audioManager.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
                  .coerceAtLeast(1)
                val targetStreamVol = (streamRatio * maxVol).roundToInt().coerceIn(0, maxVol)
                audioManager.setStreamVolume(AudioManager.STREAM_MUSIC, targetStreamVol, 0)
                if (boostPct != volumeBoostPct) {
                  setVolumeBoost(boostPct, persist = false)
                }
                val displayPct = if (boostPct > 100) {
                  boostPct
                } else {
                  (streamRatio * 100f).roundToInt()
                }
                // Track represents 0..200 so max system volume fills
                // half and the boost range has visible headroom.
                showGestureHud(
                  isBrightness = false,
                  ratio = displayPct / 200f,
                  isLeft = false,
                  displayPct = displayPct,
                )
              }
            }
            3 -> {
              // Full-width slide = a tenth of the video, clamped to
              // 1..10 minutes so short clips stay precise and long
              // movies still move. Preview only; seek lands on release.
              val fullWidthMs = (slideDurationMs / 10L).coerceIn(60_000L, 600_000L)
              val deltaMs = ((dx - lockDx) / v.width.coerceAtLeast(1).toFloat() * fullWidthMs).toLong()
              slideTargetMs = (slideStartMs + deltaMs).coerceIn(0L, slideDurationMs)
              val shownDeltaSec = (slideTargetMs - slideStartMs) / 1000L
              val sign = if (shownDeltaSec >= 0) "+" else "-"
              uiHandler.removeCallbacks(hideSeekHudRunnable)
              seekHud.text = "${formatTimeMs(slideTargetMs)} / ${formatTimeMs(slideDurationMs)}" +
                "  ($sign${abs(shownDeltaSec)}s)"
              seekHud.visibility = View.VISIBLE
            }
          }
          true
        }
        MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
          uiHandler.removeCallbacks(holdRunnable)
          endHoldSpeed()
          when (gestureMode) {
            1, 2 -> {
              if (gestureMode == 2) persistVolumeBoost()
              uiHandler.removeCallbacks(hideGestureHudRunnable)
              uiHandler.postDelayed(hideGestureHudRunnable, 600)
            }
            3 -> {
              if (event.actionMasked == MotionEvent.ACTION_UP) {
                exoPlayer?.seekTo(slideTargetMs)
                showSeekFeedback(
                  "${formatTimeMs(slideTargetMs)} / ${formatTimeMs(slideDurationMs)}",
                )
              } else {
                seekHud.visibility = View.GONE
              }
            }
          }
          gestureMode = 0
          true
        }
        else -> false
      }
    }
  }

  private fun showGestureHud(
    isBrightness: Boolean,
    ratio: Float,
    isLeft: Boolean,
    displayPct: Int? = null,
  ) {
    uiHandler.removeCallbacks(hideGestureHudRunnable)
    val clamped = ratio.coerceIn(0f, 1f)
    val pct = displayPct ?: (clamped * 100f).roundToInt()
    gestureIcon.setImageResource(
      when {
        isBrightness -> R.drawable.ic_brightness
        pct <= 0 -> R.drawable.ic_volume_off
        else -> R.drawable.ic_volume
      },
    )
    gesturePctText.text = "$pct%"
    gesturePctText.setTextColor(
      if (!isBrightness && pct > 100) boostHudColor(pct)
      else Color.parseColor("#E6ECF8"),
    )
    val hudLp = gestureHud.layoutParams as FrameLayout.LayoutParams
    hudLp.gravity = Gravity.CENTER_VERTICAL or (if (isLeft) Gravity.START else Gravity.END)
    hudLp.leftMargin = if (isLeft) dp(48) else 0
    hudLp.rightMargin = if (isLeft) 0 else dp(48)
    gestureHud.layoutParams = hudLp
    val trackHeight = dp(104)
    val fillLp = gestureFillView.layoutParams as FrameLayout.LayoutParams
    if (!isBrightness && displayPct != null) {
      // Volume track is a 200% scale: white base fills the lower
      // half up to 100%, the boost segment grows above it toward
      // 200%, yellow just past 100% warming to orange/red.
      gestureHundredTick.visibility = View.VISIBLE
      val basePct = pct.coerceIn(0, 100)
      fillLp.height = (trackHeight * basePct / 200f).roundToInt()
        .coerceAtLeast(if (basePct > 0) dp(4) else 0)
      gestureFillView.layoutParams = fillLp
      val boostLp = gestureBoostFillView.layoutParams as FrameLayout.LayoutParams
      if (pct > 100) {
        boostLp.height = (trackHeight * (pct - 100) / 200f).roundToInt()
          .coerceAtLeast(dp(4))
        boostLp.bottomMargin = trackHeight / 2
        (gestureBoostFillView.background as GradientDrawable)
          .setColor(boostHudColor(pct))
        gestureBoostFillView.visibility = View.VISIBLE
      } else {
        boostLp.height = 0
        gestureBoostFillView.visibility = View.GONE
      }
      gestureBoostFillView.layoutParams = boostLp
    } else {
      gestureHundredTick.visibility = View.GONE
      gestureBoostFillView.visibility = View.GONE
      fillLp.height = (trackHeight * clamped).roundToInt().coerceAtLeast(dp(4))
      gestureFillView.layoutParams = fillLp
    }
    gestureHud.visibility = View.VISIBLE
  }

  /** Boost-zone color: yellow just past 100%, orange near 150%, red at 200%. */
  private fun boostHudColor(pct: Int): Int {
    val yellow = intArrayOf(0xFF, 0xD6, 0x0A)
    val orange = intArrayOf(0xFF, 0x95, 0x00)
    val red = intArrayOf(0xFF, 0x3B, 0x30)
    val (from, to, t) = when {
      pct <= 150 -> Triple(yellow, orange, (pct - 100) / 50f)
      else -> Triple(orange, red, (pct - 150) / 50f)
    }
    val f = t.coerceIn(0f, 1f)
    fun mix(a: Int, b: Int) = (a + (b - a) * f).roundToInt()
    return Color.rgb(mix(from[0], to[0]), mix(from[1], to[1]), mix(from[2], to[2]))
  }

  private fun showSeekFeedback(label: String) {
    uiHandler.removeCallbacks(hideSeekHudRunnable)
    seekHud.text = label
    seekHud.visibility = View.VISIBLE
    uiHandler.postDelayed(hideSeekHudRunnable, 750)
  }

  private fun refreshEpisodeUi() {
    titleView.text = videoTitle
    val hasPrev = prevSeason > 0 && prevEpisode > 0
    prevEpBtn.text = if (hasPrev) {
      "⏮  Prev · S${prevSeason}E${prevEpisode}"
    } else {
      "⏮  Prev Ep"
    }
    // Disabled while an episode swap / source fallback is loading
    // or the error card is up; otherwise enabled exactly when the
    // episode exists (S01E01: Prev disabled, Next enabled). Every
    // state change calls back here, so buttons never stay dimmed
    // from a finished loading state.
    val episodeButtonsBlocked = episodeLoading || sourceFallbackLoading || episodeErrorShowing
    prevEpBtn.isEnabled = hasPrev && !episodeButtonsBlocked
    prevEpBtn.alpha = if (hasPrev && !episodeButtonsBlocked) 1f else 0.35f

    val hasNext = nextSeason > 0 && nextEpisode > 0
    nextEpBtn.text = if (hasNext) {
      "Next · S${nextSeason}E${nextEpisode}  ⏭"
    } else {
      "Next Ep  ⏭"
    }
    nextEpBtn.isEnabled = hasNext && !episodeButtonsBlocked
    nextEpBtn.alpha = if (hasNext && !episodeButtonsBlocked) 1f else 0.35f
    // Next-episode PiP action appears/disappears with availability.
    updatePipParams()
  }

  private fun readIntent(intent: Intent) {
    streamUrl = intent.getStringExtra(EXTRA_URL) ?: ""
    proxyUrl = intent.getStringExtra(EXTRA_PROXY_URL) ?: ""
    videoTitle = intent.getStringExtra(EXTRA_TITLE) ?: "Playora"
    subtitleUrl = intent.getStringExtra(EXTRA_SUBTITLE_URL)
    noticeText = intent.getStringExtra(EXTRA_NOTICE)
    headerPairs = intent.getStringArrayListExtra(EXTRA_HEADERS) ?: arrayListOf()
    isLocal = intent.getBooleanExtra(EXTRA_IS_LOCAL, false)
    val resumeSec = intent.getLongExtra(EXTRA_RESUME_SECONDS, 0L)
    if (resumeSec > 0 && savedPosition == 0L) {
      savedPosition = resumeSec * 1000L
    }
    nextSeason = intent.getIntExtra(EXTRA_NEXT_SEASON, -1)
    nextEpisode = intent.getIntExtra(EXTRA_NEXT_EPISODE, -1)
    prevSeason = intent.getIntExtra(EXTRA_PREV_SEASON, -1)
    prevEpisode = intent.getIntExtra(EXTRA_PREV_EPISODE, -1)
    autoNext = intent.getBooleanExtra(EXTRA_AUTO_NEXT, true)
    captionTheme = intent.getStringExtra(EXTRA_CAPTION_THEME) ?: "default"
    captionsEnabled = intent.getBooleanExtra(EXTRA_CAPTIONS_ENABLED, true)
    captionSizePct = intent.getIntExtra(EXTRA_CAPTION_SIZE, 100).coerceIn(50, 200)
    // Aspect/fit: intent pref wins, else last in-player choice.
    val aspectPref = intent.getStringExtra(EXTRA_ASPECT)
      ?: audioPrefs().getString("pref_aspect", "fit")
    aspectIndex = aspectLabels.indexOfFirst { it.equals(aspectPref, ignoreCase = true) }
      .coerceAtLeast(0)
    currentAspect = aspectLabels[aspectIndex].lowercase()
    val speedPref = intent.getFloatExtra(EXTRA_SPEED, 1f)
    speedIndex = speeds.indices.minByOrNull { kotlin.math.abs(speeds[it] - speedPref) } ?: 1
    brightnessPref = intent.getFloatExtra(EXTRA_BRIGHTNESS, -1f)
    val v = intent.getFloatExtra(EXTRA_VOLUME, -1f)
    if (v in 0f..1f) volumePref = v
    val q = intent.getStringExtra(EXTRA_QUALITY) ?: "auto"
    qualityPref = q
    // Report the launch values until he changes something in-player,
    // so the frontend can tell a real change apart from these.
    currentSpeed = speeds[speedIndex]
    currentCaptionsEnabled = captionsEnabled
    currentCaptionTheme = captionTheme
    currentQuality = qualityPref
    currentBrightness = brightnessPref

    releaseQualities.clear()
    detectedTrackHeights = emptyList()
    val qJson = intent.getStringExtra(EXTRA_QUALITY_OPTIONS)
    if (!qJson.isNullOrBlank()) {
      try {
        val arr = org.json.JSONArray(qJson)
        for (i in 0 until arr.length()) {
          val obj = arr.optJSONObject(i) ?: continue
          val label = obj.optString("label", "").trim()
          val rUrl = obj.optString("url", "")
          val rProxy = obj.optString("proxyUrl", rUrl)
          val rLocal = obj.optBoolean("isLocal", false)
          // Fall back to deriving from the URL so old payloads without the
          // flag still work.
          val isPrev = obj.optBoolean(
            "isPreview",
            rUrl.lowercase().contains("/preview/") || rProxy.lowercase().contains("/preview/"),
          )
          val hArr = obj.optJSONArray("headers")
          val hList = arrayListOf<String>()
          if (hArr != null) {
            for (j in 0 until hArr.length()) {
              hList.add(hArr.optString(j, ""))
            }
          }
          if (label.isNotEmpty() && (rUrl.isNotBlank() || rProxy.isNotBlank())) {
            releaseQualities.add(QualityOption(label, rUrl, rProxy, hList, rLocal, isPrev))
          }
        }
      } catch (_: Exception) {
      }
    }
  }

  private fun applyBrightness(overrideOff: Boolean = false) {
    val lp = window.attributes
    lp.screenBrightness = if (!overrideOff && brightnessPref in 0.02f..1f) {
      brightnessPref
    } else {
      WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
    }
    window.attributes = lp
  }

  private fun applyCaptionStyle() {
    val sv = playerView.subtitleView ?: return
    val style = when (captionTheme) {
      "yellow" -> CaptionStyleCompat(
        Color.parseColor("#FDE047"),
        Color.parseColor("#88000000"),
        Color.TRANSPARENT,
        CaptionStyleCompat.EDGE_TYPE_OUTLINE,
        Color.BLACK,
        Typeface.DEFAULT_BOLD,
      )
      "large" -> CaptionStyleCompat(
        Color.WHITE,
        Color.parseColor("#AA000000"),
        Color.TRANSPARENT,
        CaptionStyleCompat.EDGE_TYPE_DROP_SHADOW,
        Color.BLACK,
        Typeface.DEFAULT_BOLD,
      )
      else -> CaptionStyleCompat(
        Color.WHITE,
        Color.parseColor("#77000000"),
        Color.TRANSPARENT,
        CaptionStyleCompat.EDGE_TYPE_DROP_SHADOW,
        Color.BLACK,
        Typeface.DEFAULT,
      )
    }
    sv.setStyle(style)
    val baseSize = if (captionTheme == "large") 0.068f else 0.0533f
    sv.setFractionalTextSize(baseSize * captionSizePct / 100f)
  }

  private fun toggleCaptions() {
    val selector = trackSelector ?: return
    captionsEnabled = !captionsEnabled
    // Report it so the next video opens with captions the same way.
    currentCaptionsEnabled = captionsEnabled
    selector.parameters = selector.buildUponParameters()
      .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, !captionsEnabled)
      .build()
  }

  private fun applyQuality() {
    if (releaseQualities.size > 1) return
    val selector = trackSelector ?: return
    val maxHeight = qualityPref.trim().lowercase().removeSuffix("p").toIntOrNull() ?: Int.MAX_VALUE
    val b = selector.buildUponParameters()
    if (maxHeight == Int.MAX_VALUE) {
      b.clearVideoSizeConstraints()
        .setExceedVideoConstraintsIfNecessary(true)
    } else {
      b.setMaxVideoSize(Int.MAX_VALUE, maxHeight)
        .setExceedVideoConstraintsIfNecessary(false)
    }
    selector.parameters = b.build()
  }

  private fun startPositionPolling() {
    stopPositionPolling()
    val r = object : Runnable {
      override fun run() {
        val p = exoPlayer
        if (p != null && p.playbackState != Player.STATE_IDLE) {
          lastPositionSeconds = (p.currentPosition / 1000L).coerceAtLeast(0L)
          val durMs = p.duration
          if (durMs != C.TIME_UNSET && durMs > 0L) {
            lastDurationSeconds = durMs / 1000L
          }
        }
        // Frontend all-fail reports land here within a second.
        checkEpisodeLoadError()
        uiHandler.postDelayed(this, 1000L)
      }
    }
    positionPollRunnable = r
    uiHandler.postDelayed(r, 1000L)
  }

  private fun stopPositionPolling() {
    positionPollRunnable?.let { uiHandler.removeCallbacks(it) }
    positionPollRunnable = null
  }

  private fun startNextCountdown() {
    if (nextSeason <= 0 || nextEpisode <= 0) return
    // Already swapping episode / falling back to another source:
    // the countdown overlay must not fight the loading overlay.
    if (episodeLoading || sourceFallbackLoading || episodeErrorShowing) return
    cancelNextCountdown()
    autoNextPending = true
    nextCountdown = 10
    nextOverlay?.visibility = View.VISIBLE
    val tick = object : Runnable {
      override fun run() {
        if (nextCountdown <= 0) {
          requestNextEpisode()
          return
        }
        nextOverlayTitle?.text = "Up next: S${nextSeason}E${nextEpisode} in ${nextCountdown}s"
        nextCountdown -= 1
        uiHandler.postDelayed(this, 1000L)
      }
    }
    nextTimerRunnable = tick
    uiHandler.post(tick)
  }

  private fun cancelNextCountdown() {
    autoNextPending = false
    nextTimerRunnable?.let { uiHandler.removeCallbacks(it) }
    nextTimerRunnable = null
    nextOverlay?.visibility = View.GONE
  }

  // Loading overlay shows for an episode swap or a source
  // fallback; error card shows after an all-fail report. Both hide
  // in PiP (video only there) and restore on expand. The pill
  // loader's own visibility is toggled with its parent so its
  // animator never runs while hidden.
  private fun syncEpisodeOverlays() {
    val loadingVisible = (episodeLoading || sourceFallbackLoading) && !inPipMode
    episodeLoadingOverlay?.visibility = if (loadingVisible) View.VISIBLE else View.GONE
    episodeLoadingPill?.visibility = if (loadingVisible) View.VISIBLE else View.GONE
    episodeErrorOverlay?.visibility =
      if (episodeErrorShowing && !inPipMode) View.VISIBLE else View.GONE
  }

  private fun clearEpisodeLoadState() {
    episodeLoading = false
    sourceFallbackLoading = false
    episodeErrorShowing = false
    episodeErrorIsPlayback = false
    pendingSeason = -1
    pendingEpisode = -1
    syncEpisodeOverlays()
  }

  // Next/prev swap INSIDE the player: never finish(). The current
  // video keeps playing behind the loading overlay until the
  // frontend resolves the target and swaps the stream through
  // onNewIntent (singleTop), or reports all-fail through
  // episodeLoadFailed. Duplicate taps while loading are ignored.
  private fun requestEpisode(isNext: Boolean, season: Int, episode: Int) {
    if (episodeLoading || sourceFallbackLoading) return
    if (season <= 0 || episode <= 0) return
    cancelNextCountdown()
    episodeLoading = true
    episodeErrorShowing = false
    episodeErrorIsPlayback = false
    pendingEpisodeIsNext = isNext
    pendingSeason = season
    pendingEpisode = episode
    episodeLoadingTitle?.text =
      "Loading ${if (isNext) "next" else "previous"} episode · S${season}E${episode}…"
    syncEpisodeOverlays()
    refreshEpisodeUi()
    synchronized(PlayerActivity) {
      nextRequested = isNext
      prevRequested = !isNext
    }
  }

  private fun requestNextEpisode() {
    requestEpisode(isNext = true, season = nextSeason, episode = nextEpisode)
  }

  private fun requestPrevEpisode() {
    requestEpisode(isNext = false, season = prevSeason, episode = prevEpisode)
  }

  // Current source failed: signal the frontend session poll to
  // auto-fallback (fresh re-resolve, next mirror, next-best) while
  // this player stays open in landscape on "Trying another
  // source…". No dead error card and no raw error code, ever.
  // Duplicate errors while a fallback is already running (or an
  // episode swap owns the overlay) do not re-signal.
  private fun signalSourceFallback(code: String, plainMessage: String) {
    if (episodeLoading || sourceFallbackLoading || episodeErrorShowing) return
    cancelNextCountdown()
    sourceFallbackLoading = true
    lastPlaybackErrorCode = code
    lastPlaybackPlainMessage = plainMessage
    bufferingIndicator.visibility = View.GONE
    episodeLoadingTitle?.text = "Trying another source…"
    syncEpisodeOverlays()
    refreshEpisodeUi()
    synchronized(PlayerActivity) {
      playbackFailed = true
      playbackErrorCode = code
      playbackErrorSeq += 1
    }
  }

  // Plain-words classification from the error name already used in
  // this file; the raw name/code itself is never shown in the UI.
  // Returns (stable code for the frontend, plain message).
  private fun classifyPlaybackError(error: PlaybackException): Pair<String, String> {
    val name = error.errorCodeName
    val causeMessage = error.cause?.localizedMessage ?: error.localizedMessage ?: ""
    return when {
      name.contains("BAD_HTTP_STATUS") -> {
        val status = Regex("Response code:\\s*(\\d{3})").find(causeMessage)
          ?.groupValues?.getOrNull(1)
        val code = if (status != null) "http_$status" else "http_error"
        code to "This source isn't available anymore."
      }
      name.contains("NETWORK") || name.contains("TIMEOUT") ||
        name.contains("CONNECTION") || name.startsWith("ERROR_CODE_IO") ->
        "network" to "Couldn't reach this source. Check your connection."
      name.contains("DECODER") || name.contains("FORMAT") ||
        name.contains("PARSING") || name.contains("DRM") ->
        "unsupported" to "This source can't play on this phone."
      else -> "playback_error" to "This source stopped playing."
    }
  }

  // Frontend messages are shown only if they are plain words; a raw
  // code or HTTP status line from anywhere is dropped, never shown.
  private fun plainFrontendMessage(message: String?): String {
    val text = message?.trim().orEmpty()
    if (text.isEmpty() || text.contains("ERROR_CODE") ||
      text.contains("Response code:") || text.contains("Playback failed:")
    ) {
      return ""
    }
    return text
  }

  // All-fail report from the frontend (episodeLoadFailed): hide
  // the loading overlay, show the plain-words card with Retry +
  // Stay here, controls hidden behind it. Buttons re-enable to
  // their real Prev/Next state on dismiss (refreshEpisodeUi).
  private fun checkEpisodeLoadError() {
    val seq = episodeLoadErrorSeq
    if (seq == seenEpisodeLoadErrorSeq) return
    seenEpisodeLoadErrorSeq = seq
    if (!episodeLoading && !sourceFallbackLoading) return
    val wasPlayback = sourceFallbackLoading && !episodeLoading
    val frontendMessage = plainFrontendMessage(episodeLoadError)
    episodeLoading = false
    sourceFallbackLoading = false
    episodeErrorIsPlayback = wasPlayback
    episodeErrorShowing = true
    synchronized(PlayerActivity) {
      // Frontend exhausted its fallbacks; stop signalling the
      // failure so its poll cannot loop back into fallback.
      playbackFailed = false
      playbackErrorCode = null
    }
    episodeErrorText?.text = if (wasPlayback) {
      frontendMessage.ifBlank {
        lastPlaybackPlainMessage.ifBlank { "This source isn't available anymore." }
      }
    } else {
      frontendMessage.ifBlank { "Check your connection and try again." }
    }
    syncEpisodeOverlays()
    refreshEpisodeUi()
    if (::settingsSheet.isInitialized && settingsSheet.visibility == View.VISIBLE) {
      toggleSettingsSheet(forceClose = true)
    }
    // After closing settings (which re-shows the controller):
    // no controls dimmed behind the card.
    playerView.hideController()
    topBar.visibility = View.GONE
    episodeBar.visibility = View.GONE
  }

  private fun retryPendingEpisode() {
    if (!episodeErrorShowing) return
    val wasPlayback = episodeErrorIsPlayback
    episodeErrorShowing = false
    episodeErrorIsPlayback = false
    syncEpisodeOverlays()
    if (wasPlayback) {
      // Re-signal a fresh source fallback for the same episode.
      signalSourceFallback(lastPlaybackErrorCode, lastPlaybackPlainMessage)
    } else if (pendingSeason > 0 && pendingEpisode > 0) {
      requestEpisode(pendingEpisodeIsNext, pendingSeason, pendingEpisode)
    } else {
      refreshEpisodeUi()
      if (!inPipMode) playerView.showController()
    }
  }

  private fun dismissEpisodeLoadError() {
    if (!episodeErrorShowing) return
    episodeErrorShowing = false
    episodeErrorIsPlayback = false
    pendingSeason = -1
    pendingEpisode = -1
    syncEpisodeOverlays()
    // Real Prev/Next state again (not stuck dimmed by loading),
    // then normal controls back.
    refreshEpisodeUi()
    if (!inPipMode) playerView.showController()
  }

  private fun buildHeadersMap(): Map<String, String> {
    val map = LinkedHashMap<String, String>()
    var i = 0
    while (i + 1 < headerPairs.size) {
      map[headerPairs[i]] = headerPairs[i + 1]
      i += 2
    }
    return map
  }

  private fun initializePlayer(useProxyFallback: Boolean = false) {
    releasePlayer()
    // New media / quality switch / proxy retry: show the pill loader
    // until the first frame lands (STATE_READY hides it).
    bufferingIndicator.visibility = View.VISIBLE

    val activeUrl = if (useProxyFallback && proxyUrl.isNotBlank()) proxyUrl else streamUrl
    if (activeUrl.isBlank()) {
      // No source at all is a source failure like any other: ask
      // the frontend to fall back instead of showing a dead card.
      // Polling must run so its all-fail report can land.
      startPositionPolling()
      signalSourceFallback("no_source", "This source isn't available anymore.")
      return
    }

    val mediaUri = if (isLocal) {
      val f = File(activeUrl)
      if (f.exists()) {
        FileProvider.getUriForFile(this, "${packageName}.fileprovider", f)
      } else {
        Uri.parse(activeUrl)
      }
    } else {
      Uri.parse(activeUrl)
    }

    val headersMap = if (useProxyFallback) emptyMap() else buildHeadersMap()
    val userAgent = headersMap.entries.firstOrNull { it.key.equals("user-agent", true) }?.value
      ?: "Mozilla/5.0 (Linux; Android 13) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36"

    val httpFactory = DefaultHttpDataSource.Factory()
      .setUserAgent(userAgent)
      .setAllowCrossProtocolRedirects(true)
      .setConnectTimeoutMs(15_000)
      .setReadTimeoutMs(25_000)
    if (headersMap.isNotEmpty()) {
      httpFactory.setDefaultRequestProperties(headersMap)
    }

    val dataSourceFactory = DefaultDataSource.Factory(this, httpFactory)

    // Buffer: keep more video downloaded ahead so a slow source doesn't
    // stall playback. min 30s / max 3 min (was 15s / 50s — too little
    // cushion on slow direct sources, e.g. Pokemon buffering every minute).
    // Same player serves torrents and direct streams, so this covers both.
    // Start delay unchanged (2s); resume after a stall waits for 5s.
    val loadControl = DefaultLoadControl.Builder()
      .setBufferDurationsMs(30_000, 180_000, 2_000, 5_000)
      .setPrioritizeTimeOverSizeThresholds(true)
      .build()

    val renderersFactory = DefaultRenderersFactory(this)
      .setExtensionRendererMode(DefaultRenderersFactory.EXTENSION_RENDERER_MODE_PREFER)

    val selector = DefaultTrackSelector(this).apply {
      parameters = buildUponParameters()
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, !captionsEnabled)
        // Auto-select the remembered language (Hindi by default)
        // whenever the file has that track. Language only: Media3
        // 1.5.1's builder has no preferred-labels method (#42).
        .setPreferredAudioLanguage(preferredAudioLanguage())
        .build()
    }
    trackSelector = selector

    val player = ExoPlayer.Builder(this, renderersFactory)
      .setTrackSelector(selector)
      .setMediaSourceFactory(DefaultMediaSourceFactory(dataSourceFactory))
      .setLoadControl(loadControl)
      .build()

    val audioAttrs = AudioAttributes.Builder()
      .setUsage(C.USAGE_MEDIA)
      .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
      .build()
    player.setAudioAttributes(audioAttrs, true)
    player.setHandleAudioBecomingNoisy(true)
    player.volume = volumePref

    val itemBuilder = MediaItem.Builder().setUri(mediaUri)
    val sub = subtitleUrl
    if (!sub.isNullOrBlank()) {
      val subUri = if (sub.startsWith("/")) {
        val subFile = File(sub)
        if (subFile.exists()) {
          try {
            FileProvider.getUriForFile(this, "${packageName}.fileprovider", subFile)
          } catch (_: Exception) {
            null
          }
        } else {
          null
        }
      } else {
        Uri.parse(sub)
      }
      if (subUri != null) {
        val mime = when {
          sub.contains(".srt", ignoreCase = true) -> MimeTypes.APPLICATION_SUBRIP
          sub.contains(".ass", ignoreCase = true) || sub.contains(".ssa", ignoreCase = true) -> MimeTypes.TEXT_SSA
          else -> MimeTypes.TEXT_VTT
        }
        val subCfg = MediaItem.SubtitleConfiguration.Builder(subUri)
          .setMimeType(mime)
          .setLanguage("en")
          .setSelectionFlags(C.SELECTION_FLAG_DEFAULT)
          .build()
        itemBuilder.setSubtitleConfigurations(listOf(subCfg))
      }
    }

    player.setMediaItem(itemBuilder.build())
    player.playWhenReady = savedPlayWhenReady
    if (savedPosition > 0) {
      player.seekTo(savedPosition)
    }
    player.setPlaybackSpeed(speeds[speedIndex])
    applyQuality()
    applyCaptionStyle()

    player.addListener(object : Player.Listener {
      override fun onTracksChanged(tracks: Tracks) {
        lastTracks = tracks
        rebuildAudioPills()
        // Unsupported-audio notice: the file has audio tracks but none
        // of them can be decoded (e.g. DTS/TrueHD with no decoder), so
        // ExoPlayer would play silent video with no explanation. Say so
        // in plain words, once. With the bundled FFmpeg decoder this
        // should rarely fire.
        if (!audioNoticeShown) {
          var hasAudio = false
          var audioPlayable = false
          for (group in tracks.groups) {
            if (group.type == C.TRACK_TYPE_AUDIO) {
              hasAudio = true
              if (group.isSupported || group.isSelected) audioPlayable = true
            }
          }
          if (hasAudio && !audioPlayable) {
            audioNoticeShown = true
            Toast.makeText(
              this@PlayerActivity,
              "This video's sound format isn't supported — try another quality",
              Toast.LENGTH_LONG,
            ).show()
          }
        }
        if (releaseQualities.size <= 1) {
          val heights = linkedSetOf<Int>()
          for (group in tracks.groups) {
            if (group.type == C.TRACK_TYPE_VIDEO) {
              for (i in 0 until group.length) {
                val h = group.getTrackFormat(i).height
                if (h > 0) heights.add(h)
              }
            }
          }
          val list = heights.toList()
          if (list != detectedTrackHeights) {
            detectedTrackHeights = list
            rebuildQualityPills()
          }
        }
      }

      override fun onVideoSizeChanged(videoSize: VideoSize) {
        // Effective display size for the PiP aspect ratio: apply the
        // pixel aspect ratio and any unapplied rotation.
        var w = (videoSize.width * videoSize.pixelWidthHeightRatio).roundToInt()
        var h = videoSize.height
        if (videoSize.unappliedRotationDegrees == 90 ||
          videoSize.unappliedRotationDegrees == 270
        ) {
          val tmp = w
          w = h
          h = tmp
        }
        if (w > 0 && h > 0 && (w != videoWidthPx || h != videoHeightPx)) {
          videoWidthPx = w
          videoHeightPx = h
          updatePipParams()
        }
      }

      override fun onIsPlayingChanged(isPlaying: Boolean) {
        // Keeps PiP auto-enter (Android 12+) and the play/pause
        // RemoteAction icon in step with real playback.
        updatePipParams()
      }

      override fun onPlaybackStateChanged(playbackState: Int) {
        if (playbackState == Player.STATE_ENDED) {
          ended = true
          bufferingIndicator.visibility = View.GONE
          if (autoNext && nextSeason > 0 && nextEpisode > 0) {
            startNextCountdown()
          }
        } else if (playbackState == Player.STATE_BUFFERING) {
          // Start, rebuffer stall, or quality/source switch: the
          // pill loader is the only thing on screen until frames flow.
          bufferingIndicator.visibility = View.VISIBLE
          ended = false
          cancelNextCountdown()
        } else if (playbackState == Player.STATE_READY) {
          bufferingIndicator.visibility = View.GONE
          ended = false
          cancelNextCountdown()
          if (sourceFallbackLoading) {
            // A working source landed without a frontend swap
            // (manual quality switch): the fallback is over, do
            // not leave the overlay or the failure signal stuck.
            sourceFallbackLoading = false
            synchronized(PlayerActivity) {
              playbackFailed = false
              playbackErrorCode = null
            }
            syncEpisodeOverlays()
            refreshEpisodeUi()
          }
        }
      }

      override fun onPlayerError(error: PlaybackException) {
        if (!useProxyFallback && !retriedWithProxy && proxyUrl.isNotBlank() && proxyUrl != streamUrl) {
          retriedWithProxy = true
          savedPosition = player.currentPosition.coerceAtLeast(0L)
          uiHandler.post { initializePlayer(useProxyFallback = true) }
          return
        }
        // Never a raw ERROR_CODE card: stay open in landscape on
        // "Trying another source…" and let the frontend auto-fall
        // back. Only its all-fail report shows a plain-words card.
        val (code, plainMessage) = classifyPlaybackError(error)
        signalSourceFallback(code, plainMessage)
      }
    })

    // Re-apply volume boost whenever the audio session arrives or
    // changes (new media, quality switch, proxy retry). This must be
    // AnalyticsListener: Player.Listener.onAudioSessionIdChanged does
    // not exist in Media3 1.5.1 (added in 1.8).
    player.addAnalyticsListener(object : AnalyticsListener {
      override fun onAudioSessionIdChanged(
        eventTime: AnalyticsListener.EventTime,
        audioSessionId: Int,
      ) {
        applyVolumeBoost()
      }
    })

    exoPlayer = player
    playerView.player = player
    player.prepare()
    applyVolumeBoost()
    updatePipParams()
    startPositionPolling()
  }

  private fun releasePlayer(savePosition: Boolean = true) {
    stopPositionPolling()
    cancelNextCountdown()
    endHoldSpeed(restore = false)
    releaseLoudnessEnhancer()
    exoPlayer?.let {
      if (savePosition) {
        savedPosition = it.currentPosition.coerceAtLeast(0L)
        lastPositionSeconds = savedPosition / 1000L
        if (it.duration != C.TIME_UNSET && it.duration > 0L) {
          lastDurationSeconds = it.duration / 1000L
        }
        savedPlayWhenReady = it.playWhenReady
      }
      it.release()
    }
    exoPlayer = null
    trackSelector = null
    playerView.player = null
  }

  private fun hideSystemBars() {
    val controller = WindowInsetsControllerCompat(window, window.decorView)
    controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
    controller.hide(WindowInsetsCompat.Type.systemBars())
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) hideSystemBars()
  }

  private fun showNoticeChip() {
    val chip = noticeChip ?: return
    val text = noticeText?.takeIf { it.isNotBlank() }
    if (text == null) {
      chip.visibility = View.GONE
      return
    }
    chip.text = text
    chip.visibility = View.VISIBLE
    chip.removeCallbacks(null)
    chip.postDelayed({ chip.visibility = View.GONE }, 3500)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    // Release the old episode's player before resetting/reading the new intent
    // so releasePlayer doesn't overwrite savedPosition with the old timestamp.
    releasePlayer(savePosition = false)
    savedPosition = 0L
    savedPlayWhenReady = true
    retriedWithProxy = false
    // Swap landed (next/prev episode or fallback source): clear
    // loading/error state and every companion flag, and mark any
    // earlier all-fail report as seen so it cannot resurface.
    clearEpisodeLoadState()
    resetState()
    seenEpisodeLoadErrorSeq = episodeLoadErrorSeq
    readIntent(intent)
    showNoticeChip()
    refreshEpisodeUi()
    applyBrightness()
    rebuildQualityPills()
    initializePlayer()
  }

  override fun onSaveInstanceState(outState: Bundle) {
    super.onSaveInstanceState(outState)
    exoPlayer?.let {
      savedPosition = it.currentPosition.coerceAtLeast(0L)
      savedPlayWhenReady = it.playWhenReady
    }
    outState.putLong(STATE_POSITION, savedPosition)
    outState.putBoolean(STATE_PLAY_WHEN_READY, savedPlayWhenReady)
  }

  override fun onUserLeaveHint() {
    super.onUserLeaveHint()
    // Android 8-11 have no setAutoEnterEnabled (that is Android 12+,
    // set in buildPipParams); enter PiP manually when leaving while
    // playing. On 12+ the system does it and calling here too would
    // fight the auto-enter transition.
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S &&
      pipSupported() &&
      exoPlayer?.isPlaying == true
    ) {
      enterPip()
    }
  }

  override fun onPictureInPictureModeChanged(
    isInPictureInPictureMode: Boolean,
    newConfig: Configuration,
  ) {
    super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
    inPipMode = isInPictureInPictureMode
    if (isInPictureInPictureMode) {
      wasInPipMode = true
      // Video only in the PiP window: no controller, bars, sheets,
      // HUDs or countdown overlay. Playback itself keeps running;
      // the frontend keeps polling (closed stays false), so a
      // torrent stream feeding this player stays alive too.
      endHoldSpeed()
      playerView.hideController()
      playerView.useController = false
      topBar.visibility = View.GONE
      episodeBar.visibility = View.GONE
      settingsSheet.visibility = View.GONE
      styleBareGear(active = false)
      playerView.controllerShowTimeoutMs = CONTROLS_TIMEOUT_MS
      gestureHud.visibility = View.GONE
      seekHud.visibility = View.GONE
      speedHud.visibility = View.GONE
      nextOverlay?.visibility = View.GONE
      syncEpisodeOverlays()
    } else if (activityStopped && pipDismissed()) {
      // Drag-dismissed: onStop arrived before this callback, so
      // the dismissal check in onStop could not see PiP gone yet.
      closeFromPip()
    } else {
      // Tapping the PiP window restores the full player (system
      // default); bring the controls back with it.
      playerView.useController = true
      // Error card still up: controls stay hidden behind it.
      if (!episodeErrorShowing) playerView.showController()
      if (autoNextPending) nextOverlay?.visibility = View.VISIBLE
      syncEpisodeOverlays()
      hideSystemBars()
      updatePipParams()
    }
  }

  override fun onStart() {
    super.onStart()
    activityStopped = false
  }

  override fun onResume() {
    super.onResume()
    // Back in fullscreen (PiP expanded or plain return): a later
    // onStop is ordinary backgrounding, not a PiP dismissal.
    if (!isInPictureInPictureMode) wasInPipMode = false
    minimizedWithoutPip = false
  }

  override fun onPause() {
    super.onPause()
    // Entering PiP pauses the activity but must not pause the video.
    // isInPictureInPictureMode exists since API 24 (= minSdk).
    if (!inPipMode && !isInPictureInPictureMode && !minimizedWithoutPip) {
      exoPlayer?.pause()
    }
  }

  override fun onStop() {
    super.onStop()
    activityStopped = true
    if (pipDismissed()) {
      // User dragged the PiP window to the dismiss target. The
      // system only stops the activity; finish it so cleanup is
      // identical to the ✕ / exit path (closed=true, torrent stop,
      // resume position saved). Still-in-PiP backgrounding never
      // reaches here: inPipMode/isInPictureInPictureMode stay true
      // and playback keeps running.
      closeFromPip()
      return
    }
    if (!inPipMode && !isInPictureInPictureMode) {
      exoPlayer?.pause()
    }
  }

  override fun onDestroy() {
    // Tell the frontend the player is gone (closed it) so it stops
    // polling and stops any torrent stream feeding this player.
    closed = true
    autoNextPending = false
    uiHandler.removeCallbacksAndMessages(null)
    if (::bufferingIndicator.isInitialized) bufferingIndicator.stopAnimation()
    episodeLoadingPill?.stopAnimation()
    if (pipReceiverRegistered) {
      try {
        unregisterReceiver(pipReceiver)
      } catch (_: Exception) {
      }
      pipReceiverRegistered = false
    }
    applyBrightness(overrideOff = true)
    releasePlayer()
    super.onDestroy()
  }
}
