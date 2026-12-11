package com.agrkushal.againpage

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.PowerManager
import android.provider.Settings
import android.webkit.JavascriptInterface
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

/**
 * Exposed to the reader as `window.AgainpageAndroid` (see MainActivity).
 *
 * When the phone is the main device the engine reads the notes folder
 * directly, which on Android 11+ needs "All files access", and it only runs
 * while Android lets the app run, which "Unrestricted" battery use helps.
 * Each request opens the matching system screen; the user decides there.
 * Kept by proguard-rules.pro (release builds minify).
 */
class AgainpageBridge(private val activity: Activity) {
  private val pkg = activity.packageName

  @JavascriptInterface
  fun hasNotesAccess(): Boolean =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) Environment.isExternalStorageManager()
    else ContextCompat.checkSelfPermission(activity, Manifest.permission.READ_EXTERNAL_STORAGE) ==
      PackageManager.PERMISSION_GRANTED

  @JavascriptInterface
  fun requestNotesAccess() = activity.runOnUiThread {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      open(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$pkg")),
        Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
    } else {
      ActivityCompat.requestPermissions(activity, arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE), 4701)
    }
  }

  @JavascriptInterface
  fun isBatteryUnrestricted(): Boolean =
    (activity.getSystemService(Context.POWER_SERVICE) as PowerManager).isIgnoringBatteryOptimizations(pkg)

  @JavascriptInterface
  fun requestBatteryUnrestricted() = activity.runOnUiThread {
    open(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$pkg")),
      Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
  }

  /** Where shared storage starts, e.g. /storage/emulated/0. */
  @JavascriptInterface
  fun storageRoot(): String = Environment.getExternalStorageDirectory().absolutePath

  // Some vendors don't ship the app-specific screen; fall back to the general one.
  private fun open(first: Intent, fallback: Intent) {
    try {
      activity.startActivity(first)
    } catch (e: Exception) {
      try { activity.startActivity(fallback) } catch (ignored: Exception) { }
    }
  }
}
