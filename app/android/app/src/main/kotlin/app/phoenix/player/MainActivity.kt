package app.phoenix.player

import android.app.UiModeManager
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.content.Intent
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.view.WindowInsets
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    // Many Android Wi-Fi drivers drop multicast unless an app holds this lock.
    // The Rust cast code (SSDP for DLNA, mDNS for Chromecast) needs those replies.
    // Held only while the app is in the foreground, to spare the battery.
    private var multicastLock: WifiManager.MulticastLock? = null
    private var authChannel: MethodChannel? = null
    private var pendingAuthCallback: String? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        // Intercept a cold-start OAuth callback before FlutterActivity tries to push
        // phoenix://trakt/callback onto go_router.
        captureTraktCallback(intent)
        super.onCreate(savedInstanceState)
    }

    override fun onNewIntent(intent: Intent) {
        if (captureTraktCallback(intent)) {
            setIntent(intent)
            return
        }
        super.onNewIntent(intent)
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        // Device facts the Dart side can't read itself (lib/ui/mobile/mobile_platform.dart).
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, DEVICE_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "isEmulator" -> result.success(isEmulator())
                    "isTv" -> result.success(isTv())
                    "isKeyboardShown" -> result.success(isKeyboardShown())
                    else -> result.notImplemented()
                }
            }
        // Trakt OAuth PKCE custom-scheme callback bridge.
        authChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, AUTH_CHANNEL).also { ch ->
            ch.setMethodCallHandler { call, result ->
                when (call.method) {
                    "consumePendingAuthCallback" -> {
                        val url = pendingAuthCallback
                        pendingAuthCallback = null
                        result.success(url)
                    }
                    else -> result.notImplemented()
                }
            }
        }
    }

    /** Captures `phoenix://trakt/callback?...` and strips it from the intent so go_router ignores it. */
    private fun captureTraktCallback(intent: Intent?): Boolean {
        val data = intent?.data ?: return false
        if (data.scheme != "phoenix" || data.host != "trakt") return false
        val url = data.toString()
        intent.data = null
        val ch = authChannel
        if (ch != null) {
            runOnUiThread { ch.invokeMethod("onAuthCallback", url) }
        } else {
            pendingAuthCallback = url
        }
        return true
    }

    override fun onResume() {
        super.onResume()
        try {
            val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
            val lock = multicastLock ?: wifi?.createMulticastLock("phoenix-cast-discovery")?.also {
                it.setReferenceCounted(false)
                multicastLock = it
            }
            lock?.acquire()
        } catch (_: RuntimeException) {
            // No Wi-Fi service or permission: casting discovery just finds fewer devices.
        }
    }

    override fun onPause() {
        try {
            multicastLock?.takeIf { it.isHeld }?.release()
        } catch (_: RuntimeException) {
        }
        super.onPause()
    }

    /** Android TV / Google TV (leanback) box, stick or TV set: drives the remote-control UI. */
    private fun isTv(): Boolean {
        val uiMode = getSystemService(Context.UI_MODE_SERVICE) as? UiModeManager
        return uiMode?.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION ||
            packageManager.hasSystemFeature(PackageManager.FEATURE_LEANBACK)
    }

    /**
     * Whether the on-screen keyboard is up, or null when Android can't say (before 11).
     * TV keyboards float over the app and report no height, so Flutter's view insets
     * can't tell; the IME inset's visibility can.
     */
    private fun isKeyboardShown(): Boolean? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return null
        return window?.decorView?.rootWindowInsets?.isVisible(WindowInsets.Type.ime())
    }

    /** Android Studio emulator (goldfish / ranchu) or another SDK image. */
    private fun isEmulator(): Boolean =
        Build.HARDWARE == "ranchu" ||
            Build.HARDWARE == "goldfish" ||
            Build.FINGERPRINT.startsWith("generic") ||
            Build.FINGERPRINT.contains("emulator") ||
            Build.PRODUCT.startsWith("sdk") ||
            Build.MODEL.contains("Android SDK built for")

    private companion object {
        const val DEVICE_CHANNEL = "app.phoenix.player/device"
        const val AUTH_CHANNEL = "app.phoenix.player/auth"
    }
}
