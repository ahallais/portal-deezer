package com.leon.deezportal

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private var page: WebView? = null

  // Deezer's sign-in page runs in its own screen; all that comes back is the session key.
  private val login = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
    val arl = result.data?.getStringExtra(LoginActivity.ARL)
    if (result.resultCode == Activity.RESULT_OK && arl != null && ARL_SHAPE.matches(arl)) {
      // Letters and digits only (checked above), so it can be written into the call as is.
      page?.evaluateJavascript("window.onWebLogin && window.onWebLogin('$arl')", null)
    }
  }

  /** What the page may ask of the Android side: `window.DeezPortalNative`. */
  inner class Bridge {
    @JavascriptInterface
    fun login() = runOnUiThread { login.launch(Intent(this@MainActivity, LoginActivity::class.java)) }

    /** Asks for the right to read the Download folder, where an .arl file may wait. */
    @JavascriptInterface
    fun askStorage() = runOnUiThread {
      if (checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE) != PackageManager.PERMISSION_GRANTED) {
        requestPermissions(arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE), 1)
      }
    }

    /** The screen stays on while music plays: the Portal would otherwise go to sleep and stop it. */
    @JavascriptInterface
    fun playing(on: Boolean) = runOnUiThread {
      if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    page = webView
    // The next track of the queue starts without a tap.
    webView.settings.mediaPlaybackRequiresUserGesture = false
    webView.addJavascriptInterface(Bridge(), "DeezPortalNative")
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    // Dark app: light icons on transparent system bars.
    enableEdgeToEdge(
      SystemBarStyle.dark(Color.TRANSPARENT),
      SystemBarStyle.dark(Color.TRANSPARENT)
    )
    super.onCreate(savedInstanceState)

    // The window is drawn edge to edge; keep the page itself clear of the status bar,
    // the navigation bar, the camera cut-out and the keyboard.
    val content = findViewById<View>(android.R.id.content)
    content.setBackgroundColor(Color.rgb(0x0e, 0x10, 0x14))
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val i = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      view.setPadding(i.left, i.top, i.right, i.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }

  companion object {
    val ARL_SHAPE = Regex("[A-Za-z0-9]{100,400}")
  }
}
