package com.moviebox.gui

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat

/**
 * Foreground service that keeps the app process alive while a Rust
 * download runs, so downloads continue when the app is backgrounded or
 * swiped from Recents, with a visible progress notification.
 *
 * Honest limits: this does not survive force-stop (nothing can), and if
 * the OS still kills the process the in-memory download state is gone —
 * the partial file stays on disk and Retry resumes it. The service
 * itself downloads nothing; the Rust worker does, and drives this
 * notification through PlayerPlugin.setDownloadService.
 *
 * The notification carries exactly ONE action button at a time,
 * matching the download's state — Pause while downloading, Resume
 * while paused, Retry when failed (never all at once, never Cancel).
 * Tapping it calls Rust through the DownloadActionBridge JNI bridge,
 * so the download is controlled without opening the app; if that call
 * cannot run, the tap opens the app instead — never a dead button.
 */
class DownloadService : Service() {

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    // Notification action tap: control the download without opening
    // the app. Re-assert foreground with the same notification first
    // (no visual change), then hand the action to Rust.
    val action = intent?.getStringExtra(EXTRA_ACTION)
    if (action != null) {
      val downloadId = intent?.getStringExtra(EXTRA_DOWNLOAD_ID) ?: ""
      val state = intent?.getStringExtra(EXTRA_STATE) ?: ""
      val title = intent?.getStringExtra(EXTRA_TITLE) ?: "Downloading"
      val percent = intent?.getIntExtra(EXTRA_PERCENT, -1) ?: -1
      val notification = buildNotification(this, downloadId, state, title, percent)
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        startForeground(
          NOTIFICATION_ID,
          notification,
          ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
        )
      } else {
        startForeground(NOTIFICATION_ID, notification)
      }
      val ok = try {
        DownloadActionBridge.requestDownloadAction(action, downloadId)
      } catch (_: Throwable) {
        false
      }
      if (!ok) {
        // The bridge could not run (Rust not ready, JNI missing) —
        // fall back to opening the app, where the same Pause / Resume
        // / Retry lives on the Downloads page.
        try {
          openAppIntent(this).send()
        } catch (_: Exception) {
        }
      }
      // Not sticky: if the process dies, the Rust worker died with it —
      // restarting an empty service would only show a lying notification.
      return START_NOT_STICKY
    }
    val title = intent?.getStringExtra(EXTRA_TITLE) ?: "Downloading"
    val percent = intent?.getIntExtra(EXTRA_PERCENT, -1) ?: -1
    val downloadId = intent?.getStringExtra(EXTRA_DOWNLOAD_ID) ?: ""
    val state = intent?.getStringExtra(EXTRA_STATE) ?: ""
    val notification = buildNotification(this, downloadId, state, title, percent)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      startForeground(
        NOTIFICATION_ID,
        notification,
        ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
      )
    } else {
      startForeground(NOTIFICATION_ID, notification)
    }
    // Not sticky: if the process dies, the Rust worker died with it —
    // restarting an empty service would only show a lying notification.
    return START_NOT_STICKY
  }

  companion object {
    const val EXTRA_TITLE = "extra_title"
    const val EXTRA_PERCENT = "extra_percent"
    const val EXTRA_DOWNLOAD_ID = "extra_download_id"
    const val EXTRA_STATE = "extra_state"
    const val EXTRA_ACTION = "extra_action"
    // The one action the notification ever shows, matching the state.
    // (No Cancel: the user corrected that away — one button, the one
    // that makes sense right now.)
    const val ACTION_PAUSE = "pause"
    const val ACTION_RESUME = "resume"
    const val ACTION_RETRY = "retry"
    private const val REQUEST_PAUSE = 4301
    private const val REQUEST_RESUME = 4302
    private const val REQUEST_RETRY = 4303
    private const val CHANNEL_ID = "moviebox_downloads"
    private const val NOTIFICATION_ID = 4201
    private const val DONE_NOTIFICATION_ID = 4202

    fun ensureChannel(context: Context) {
      if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
      val manager =
        context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
      if (manager.getNotificationChannel(CHANNEL_ID) == null) {
        manager.createNotificationChannel(
          NotificationChannel(
            CHANNEL_ID,
            "Downloads",
            NotificationManager.IMPORTANCE_LOW,
          ).apply { description = "Playora download progress" },
        )
      }
    }

    private fun openAppIntent(context: Context): PendingIntent {
      val intent = Intent(context, MainActivity::class.java).apply {
        flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
      }
      return PendingIntent.getActivity(
        context,
        0,
        intent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
      )
    }

    private fun actionIntent(
      context: Context,
      action: String,
      downloadId: String,
      state: String,
      title: String,
      percent: Int,
    ): PendingIntent {
      val requestCode = when (action) {
        ACTION_PAUSE -> REQUEST_PAUSE
        ACTION_RESUME -> REQUEST_RESUME
        else -> REQUEST_RETRY
      }
      // getService, not getActivity: the tap controls the download
      // without opening the app. The title/percent/state ride along
      // so onStartCommand can re-assert foreground with the same
      // notification before handing the action to Rust.
      val intent = Intent(context, DownloadService::class.java).apply {
        putExtra(EXTRA_ACTION, action)
        putExtra(EXTRA_DOWNLOAD_ID, downloadId)
        putExtra(EXTRA_STATE, state)
        putExtra(EXTRA_TITLE, title)
        putExtra(EXTRA_PERCENT, percent)
      }
      return PendingIntent.getService(
        context,
        requestCode,
        intent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
      )
    }

    fun buildNotification(
      context: Context,
      downloadId: String,
      state: String,
      title: String,
      percent: Int,
    ): Notification {
      ensureChannel(context)
      val builder = NotificationCompat.Builder(context, CHANNEL_ID)
        .setSmallIcon(R.drawable.ic_download)
        .setContentTitle(title)
        .setContentText(
          when (state) {
            "paused" -> if (percent in 0..100) "Paused · $percent%" else "Paused"
            "failed" -> "Download failed — tap Retry"
            else -> if (percent in 0..100) "Downloading… $percent%" else "Downloading…",
          },
        )
        .setOngoing(true)
        .setOnlyAlertOnce(true)
        .setContentIntent(openAppIntent(context))
        .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
      // Exactly ONE action, matching the state — the button shown is
      // always the one that makes sense right now, and it flips when
      // Rust re-posts the notification after the state changes.
      when (state) {
        "downloading" -> builder.addAction(
          R.drawable.ic_download,
          "Pause",
          actionIntent(context, ACTION_PAUSE, downloadId, state, title, percent),
        )
        "paused" -> builder.addAction(
          R.drawable.ic_download,
          "Resume",
          actionIntent(context, ACTION_RESUME, downloadId, state, title, percent),
        )
        "failed" -> builder.addAction(
          R.drawable.ic_download,
          "Retry",
          actionIntent(context, ACTION_RETRY, downloadId, state, title, percent),
        )
        // Unknown state: no action at all — a button that does nothing
        // is worse than no button.
      }
      if (state == "downloading" && percent !in 0..100) {
        builder.setProgress(0, 0, true)
      } else if (percent in 0..100) {
        builder.setProgress(100, percent, false)
      } else {
        builder.setProgress(0, 0, false)
      }
      return builder.build()
    }

    fun start(context: Context, downloadId: String, state: String, title: String, percent: Int) {
      val intent = Intent(context, DownloadService::class.java).apply {
        putExtra(EXTRA_DOWNLOAD_ID, downloadId)
        putExtra(EXTRA_STATE, state)
        putExtra(EXTRA_TITLE, title)
        putExtra(EXTRA_PERCENT, percent)
      }
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        context.startForegroundService(intent)
      } else {
        context.startService(intent)
      }
    }

    fun update(context: Context, downloadId: String, state: String, title: String, percent: Int) {
      // Re-posting the same id updates the foreground notification in
      // place; cheaper than restarting the service for every percent.
      ensureChannel(context)
      val manager =
        context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
      manager.notify(NOTIFICATION_ID, buildNotification(context, downloadId, state, title, percent))
    }

    fun stop(context: Context) {
      context.stopService(Intent(context, DownloadService::class.java))
    }

    fun notifyDone(context: Context, title: String, success: Boolean) {
      ensureChannel(context)
      val manager =
        context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
      val notification = NotificationCompat.Builder(context, CHANNEL_ID)
        .setSmallIcon(R.drawable.ic_download)
        .setContentTitle(title)
        .setContentText(
          if (success) "Download complete — in Download/Playora"
          else "Download stopped — open Playora to retry",
        )
        .setAutoCancel(true)
        .setContentIntent(openAppIntent(context))
        .build()
      manager.notify(DONE_NOTIFICATION_ID, notification)
    }
  }
}
