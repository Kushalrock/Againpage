package com.agrkushal.againpage

import android.os.Bundle
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  // Lets the reader ask for what a phone needs to be the main device: access
  // to the notes folder and exemption from battery restrictions.
  override fun onWebViewCreate(webView: WebView) {
    webView.addJavascriptInterface(AgainpageBridge(this), "AgainpageAndroid")
  }
}
