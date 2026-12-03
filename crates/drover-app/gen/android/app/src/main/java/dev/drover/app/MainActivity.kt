package dev.drover.app

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    maybeAskForNotifications()
  }

  // NEEDS YOU must be heard (0.7 slice 3): Android 13 gates app
  // notifications behind POST_NOTIFICATIONS, and drover's loudest
  // signal — a workflow parked on a human — rides that channel. Ask
  // once at boot: the OS dialog does the talking, the user decides.
  // A refusal keeps drover honest (the toast fails with a warn in the
  // receipt) — never silent-by-default. Below API 33 the permission is
  // granted at install time and there is nothing to ask.
  private fun maybeAskForNotifications() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
    val perm = Manifest.permission.POST_NOTIFICATIONS
    if (ContextCompat.checkSelfPermission(this, perm) != PackageManager.PERMISSION_GRANTED) {
      ActivityCompat.requestPermissions(this, arrayOf(perm), 1001)
    }
  }
}
