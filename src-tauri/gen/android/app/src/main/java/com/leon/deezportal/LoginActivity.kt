package com.leon.deezportal

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.webkit.CookieManager
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import java.io.ByteArrayInputStream

/**
 * Shows Deezer's own sign-in page and waits for the "arl" cookie of the session it opens.
 * The password is typed on Deezer's page and never read here. The advertising, analytics
 * and survey services that page loads are not needed to sign in and are not contacted.
 * Once the cookie is there it is handed back, and everything the page stored is erased.
 */
class LoginActivity : Activity() {
  private lateinit var web: WebView
  private val timer = Handler(Looper.getMainLooper())
  private var done = false

  // Single-page sign-in: the cookie can appear without any page load to hook into.
  private val watch = object : Runnable {
    override fun run() {
      check()
      if (!done) timer.postDelayed(this, 700)
    }
  }

  @SuppressLint("SetJavaScriptEnabled")
  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    val dark = Color.rgb(0x0e, 0x10, 0x14)
    val bar = LinearLayout(this).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      setBackgroundColor(dark)
      setPadding(dp(20), dp(8), dp(20), dp(8))
      addView(TextView(context).apply {
        text = "Sign in on Deezer's page. Its trackers are blocked."
        setTextColor(Color.rgb(0x94, 0x9b, 0xad))
        textSize = 16f
      }, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
      addView(Button(context).apply {
        text = "Cancel"
        setOnClickListener { finish() }
      })
    }
    web = WebView(this).apply { setBackgroundColor(dark) }
    setContentView(LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      setBackgroundColor(dark)
      fitsSystemWindows = true
      addView(bar, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
      addView(web, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
    })

    val cookies = CookieManager.getInstance()
    cookies.setAcceptCookie(true)
    // Only deezer.com's own cookie is needed.
    cookies.setAcceptThirdPartyCookies(web, false)
    web.settings.javaScriptEnabled = true
    web.settings.domStorageEnabled = true
    web.webViewClient = object : WebViewClient() {
      override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
        // Pages opened on purpose (a "Continue with …" button) are left alone; what is
        // refused is what the page loads on its own from these services.
        if (!request.isForMainFrame && Trackers.blocked(request.url.host)) {
          return WebResourceResponse("text/plain", "utf-8", 204, "No Content", emptyMap(), ByteArrayInputStream(ByteArray(0)))
        }
        return null
      }

      override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
        request.url.scheme != "https"

      override fun onPageFinished(view: WebView, url: String) = check()
    }
    // A cookie left by an earlier, signed-out session must not be taken for a new one.
    cookies.removeAllCookies {
      web.loadUrl("https://www.deezer.com/login")
      timer.postDelayed(watch, 700)
    }
  }

  private fun check() {
    if (done) return
    val all = CookieManager.getInstance().getCookie("https://www.deezer.com") ?: return
    val arl = all.split(';').map { it.trim() }.firstOrNull { it.startsWith("arl=") }?.substring(4) ?: return
    if (!MainActivity.ARL_SHAPE.matches(arl)) return
    done = true
    setResult(RESULT_OK, Intent().putExtra(ARL, arl))
    finish()
  }

  override fun onBackPressed() {
    if (web.canGoBack()) web.goBack() else super.onBackPressed()
  }

  override fun onDestroy() {
    done = true
    timer.removeCallbacks(watch)
    // The session now lives in the app's own storage; nothing stays in the browser part.
    CookieManager.getInstance().removeAllCookies(null)
    CookieManager.getInstance().flush()
    WebStorage.getInstance().deleteAllData()
    web.stopLoading()
    web.clearCache(true)
    web.destroy()
    super.onDestroy()
  }

  private fun dp(v: Int) = (v * resources.displayMetrics.density).toInt()

  companion object {
    const val ARL = "arl"
  }
}

/** Services Deezer's sign-in page calls that have nothing to do with signing in. */
object Trackers {
  private val hosts = listOf(
    // seen on the page: experiments, tag manager, ads, social pixels
    "kameleoon.io", "kameleoon.eu", "kameleoon.com",
    "googletagmanager.com", "googletagservices.com", "googlesyndication.com", "googleadservices.com",
    "google-analytics.com", "analytics.google.com", "doubleclick.net",
    "facebook.net", "facebook.com",
    // loaded once cookies are accepted: analytics pipelines, surveys, ad networks
    "segment.com", "segment.io", "segmentapis.com", "braze.com", "braze.eu",
    "survicate.com", "survicate-cdn.com", "hotjar.com", "hotjar.io",
    "criteo.com", "criteo.net", "adnxs.com", "amazon-adsystem.com", "scorecardresearch.com",
    "bat.bing.com", "clarity.ms", "analytics.tiktok.com", "ads-twitter.com", "snapchat.com", "sc-static.net",
  )

  fun blocked(host: String?): Boolean {
    val h = host?.lowercase()?.trimEnd('.') ?: return false
    return hosts.any { h == it || h.endsWith(".$it") }
  }
}
