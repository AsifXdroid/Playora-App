package com.moviebox.gui

/**
 * JNI bridge for the download notification's action button. The native
 * side lives in the app's Rust library (the
 * Java_com_moviebox_gui_DownloadActionBridge_requestDownloadAction
 * export in src-tauri/src/lib.rs) — the path Tauri's mobile-plugin
 * docs bless for Kotlin→Rust calls, usable even when the WebView is
 * suspended. The .so is already loaded by the Tauri runtime, so no
 * System.loadLibrary is needed here.
 *
 * ProGuard keeps the whole com.moviebox.gui package (see
 * proguard-rules.pro), so this class and method name survive release
 * builds — the JNI name must match exactly.
 */
object DownloadActionBridge {
  external fun requestDownloadAction(action: String, id: String): Boolean
}
