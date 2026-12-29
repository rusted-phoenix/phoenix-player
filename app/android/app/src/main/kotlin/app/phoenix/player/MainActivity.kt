package app.phoenix.player

import android.app.UiModeManager
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.content.Intent
import android.media.AudioManager
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.net.wifi.WifiManager
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLExt
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.WindowInsets
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.embedding.engine.renderer.FlutterRenderer
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    // Many Android Wi-Fi drivers drop multicast unless an app holds this lock.
    // The Rust cast code (SSDP for DLNA, mDNS for Chromecast) needs those replies.
    // Held only while the app is in the foreground, to spare the battery.
    private var multicastLock: WifiManager.MulticastLock? = null
    private var authChannel: MethodChannel? = null
    private var pendingAuthCallback: String? = null
    private var watchNextChannel: MethodChannel? = null
    private var pendingResumeKey: String? = null

    // Volume boost (lib/features/player/application/volume_keys.dart): while a
    // player is open, volume keys the system can't use move the player past 100 %.
    private var volumeChannel: MethodChannel? = null
    private var volumeKeysActive = false
    private var playerBoosted = false

    // Volume keys whose press went to the player: their release goes there too.
    private val keptVolumeKeys = mutableSetOf<Int>()

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (handleVolumeBoostKey(event)) return true
        return super.dispatchKeyEvent(event)
    }

    /**
     * Keeps a volume key from the system when only the player can use it: volume up
     * with the media volume already at its maximum (boost), volume down while the
     * player is boosted (lower the boost first). Never on fixed-volume devices (TV
     * boxes whose remote sets the TV's volume over HDMI-CEC): there the system's
     * maximum says nothing.
     */
    private fun handleVolumeBoostKey(event: KeyEvent): Boolean {
        val code = event.keyCode
        if (code != KeyEvent.KEYCODE_VOLUME_UP && code != KeyEvent.KEYCODE_VOLUME_DOWN) return false
        if (event.action == KeyEvent.ACTION_UP) return keptVolumeKeys.remove(code)
        if (event.action != KeyEvent.ACTION_DOWN) return false
        val up = code == KeyEvent.KEYCODE_VOLUME_UP
        if (event.repeatCount == 0) {
            keptVolumeKeys.remove(code)
            if (!volumeKeysActive) return false
            val audio = getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return false
            if (audio.isVolumeFixed) return false
            val stream = AudioManager.STREAM_MUSIC
            val atMax = audio.getStreamVolume(stream) >= audio.getStreamMaxVolume(stream)
            if (if (up) !atMax else !playerBoosted) return false
            keptVolumeKeys.add(code)
        } else if (code !in keptVolumeKeys) {
            return false
        }
        // A held key: one step every few repeats, not one per repeat.
        if (event.repeatCount % 3 == 0) volumeChannel?.invokeMethod(if (up) "up" else "down", null)
        return true
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        // Intercept a cold-start OAuth callback before FlutterActivity tries to push
        // phoenix://trakt/callback onto go_router.
        // Recreated after Android closed the app in the background (or reopened
        // from Recents): the intent is the one it first started with, and its
        // Watch Next pick was handled then. Drop it, or that title opens again.
        val relaunched = savedInstanceState != null ||
            ((intent?.flags ?: 0) and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0
        captureTraktCallback(intent) || captureResume(intent, open = !relaunched)
        // Video on a TV goes through a SurfaceTexture, which applies the decoder's
        // crop. Flutter's default on Android 10+ (ImageReader) ignores it and
        // stretches the whole decoder buffer, so its padding rows showed as a green
        // line at the bottom or right of the picture (real TV, direct video output).
        // SurfaceTexture needs OpenGL, which TVs draw with (see getFlutterEngineFlags).
        if (drawsWithSkia()) FlutterRenderer.debugForceSurfaceProducerGlTextures = true
        super.onCreate(savedInstanceState)
    }

    override fun onNewIntent(intent: Intent) {
        if (captureTraktCallback(intent) || captureResume(intent)) {
            setIntent(intent)
            return
        }
        super.onNewIntent(intent)
    }

    /**
     * TVs draw with Skia (OpenGL ES), phones keep Impeller.
     *
     * Impeller picks Vulkan on most TV chips (Mali, PowerVR). Their Vulkan drivers
     * garbled every picture Impeller shrank on the GPU (poster and backdrop cards
     * turned into coloured blocks) and the app crashed after scrolling a few rows.
     * Impeller's own OpenGL ES backend can't be chosen in a release build
     * (`--impeller-backend` is debug/profile only), so TVs opt out of Impeller.
     */
    override fun getFlutterEngineFlags(): List<String> {
        val flags = super.getFlutterEngineFlags()
        if (!drawsWithSkia()) return flags
        return flags + "${ENABLE_IMPELLER_FLAG}false"
    }

    /** A TV, unless Impeller was asked for explicitly (a launch flag while testing). */
    private fun drawsWithSkia(): Boolean =
        isTv() && super.getFlutterEngineFlags().none { it.startsWith(ENABLE_IMPELLER_FLAG) }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        // Device facts the Dart side can't read itself (lib/ui/mobile/mobile_platform.dart).
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, DEVICE_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "isEmulator" -> result.success(isEmulator())
                    "isTv" -> result.success(isTv())
                    "smoothsScreen" -> result.success(smoothsScreen())
                    "isKeyboardShown" -> result.success(isKeyboardShown())
                    "videoDecoders" -> result.success(videoDecoders())
                    else -> result.notImplemented()
                }
            }
        volumeChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, VOLUME_CHANNEL).also { ch ->
            ch.setMethodCallHandler { call, result ->
                when (call.method) {
                    "set" -> {
                        volumeKeysActive = call.argument<Boolean>("active") ?: false
                        playerBoosted = call.argument<Boolean>("boosted") ?: false
                        // In the player the keys set the media volume, also while paused
                        // (Android would pick the ringer then), as in other video players.
                        volumeControlStream = if (volumeKeysActive) {
                            AudioManager.STREAM_MUSIC
                        } else {
                            AudioManager.USE_DEFAULT_STREAM_TYPE
                        }
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            }
        }
        // TV home screen Watch Next row (lib/features/browse/application/tv_watch_next.dart).
        watchNextChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, WATCH_NEXT_CHANNEL).also { ch ->
            ch.setMethodCallHandler { call, result ->
                when (call.method) {
                    "sync" -> {
                        @Suppress("UNCHECKED_CAST")
                        val items = call.arguments as? List<Map<String, Any?>> ?: emptyList()
                        if (isTv()) WatchNext.sync(this, items)
                        result.success(null)
                    }
                    "consumePendingOpen" -> {
                        val key = pendingResumeKey
                        pendingResumeKey = null
                        result.success(key)
                    }
                    else -> result.notImplemented()
                }
            }
        }
        // In-app updates (lib/features/update/application/update_installer.dart).
        val updateChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, UPDATE_CHANNEL)
        AppUpdateInstaller.onStatus = { status, message ->
            runOnUiThread {
                updateChannel.invokeMethod("installStatus", mapOf("status" to status, "message" to message))
            }
        }
        updateChannel.setMethodCallHandler { call, result ->
            when (call.method) {
                "install" -> {
                    val path = call.argument<String>("path")
                    if (path == null) {
                        result.error("bad_args", "path missing", null)
                    } else {
                        AppUpdateInstaller.install(this, path) { error ->
                            runOnUiThread {
                                if (error == null) result.success(null) else result.error("install", error, null)
                            }
                        }
                    }
                }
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

    /**
     * Captures `phoenix://resume?key=...` (a title picked in the TV home screen's
     * Watch Next row) and strips it from the intent so go_router ignores it.
     * With [open] false the link is only stripped.
     */
    private fun captureResume(intent: Intent?, open: Boolean = true): Boolean {
        val key = WatchNext.resumeKey(intent?.data) ?: return false
        intent?.data = null
        if (!open) return true
        val ch = watchNextChannel
        if (ch != null) {
            runOnUiThread { ch.invokeMethod("open", key) }
        } else {
            pendingResumeKey = key
        }
        return true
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

    /**
     * Whether OpenGL can draw straight onto the screen with smooth edges (four samples a
     * pixel), asked for the way Impeller asks. Where it can't, as in the emulator, Impeller
     * takes a screen without. True when the device gives no answer.
     */
    private fun smoothsScreen(): Boolean {
        val display = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
        val version = IntArray(2)
        // Impeller (and Android itself) has this display open already: opening it again
        // changes nothing, and closing it would take it from them.
        if (!EGL14.eglInitialize(display, version, 0, version, 1)) return true
        return intArrayOf(EGLExt.EGL_OPENGL_ES3_BIT_KHR, EGL14.EGL_OPENGL_ES2_BIT).any { api ->
            val wanted = intArrayOf(
                EGL14.EGL_RENDERABLE_TYPE, api,
                EGL14.EGL_SURFACE_TYPE, EGL14.EGL_WINDOW_BIT,
                EGL14.EGL_RED_SIZE, 8,
                EGL14.EGL_GREEN_SIZE, 8,
                EGL14.EGL_BLUE_SIZE, 8,
                EGL14.EGL_ALPHA_SIZE, 8,
                EGL14.EGL_DEPTH_SIZE, 24,
                EGL14.EGL_STENCIL_SIZE, 8,
                EGL14.EGL_SAMPLE_BUFFERS, 1,
                EGL14.EGL_SAMPLES, 4,
                EGL14.EGL_NONE,
            )
            val found = IntArray(1)
            EGL14.eglChooseConfig(display, wanted, 0, arrayOfNulls<EGLConfig>(1), 0, 1, found, 0) && found[0] > 0
        }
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

    /**
     * Hardware video decoders by format ("h264", "hevc", "vp9", "av1", "dolbyvision"):
     * whether one decodes 10-bit, and the largest frame. A TV greys out sources it can't
     * decode in hardware: TV boxes are far too slow to decode HEVC or AV1 in software.
     */
    private fun videoDecoders(): Map<String, Map<String, Any>> {
        val mimes = mapOf(
            "video/avc" to "h264",
            "video/hevc" to "hevc",
            "video/x-vnd.on2.vp9" to "vp9",
            "video/av01" to "av1",
            "video/dolby-vision" to "dolbyvision",
        )
        // MediaCodecInfo.CodecProfileLevel values (literals: some are newer than minSdk).
        val tenBit = mapOf(
            "h264" to setOf(0x10), // AVCProfileHigh10
            "hevc" to setOf(0x2, 0x1000, 0x2000), // Main10, Main10HDR10, Main10HDR10Plus
            "vp9" to setOf(0x4, 0x8, 0x1000, 0x2000, 0x4000, 0x8000), // Profile 2/3 (+HDR)
            "av1" to setOf(0x2, 0x1000, 0x2000), // Main10, Main10HDR10, Main10HDR10Plus
        )
        val out = mutableMapOf<String, MutableMap<String, Any>>()
        val infos = try {
            MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
        } catch (_: RuntimeException) {
            return out
        }
        for (info in infos) {
            if (info.isEncoder || !isHardware(info)) continue
            for (type in info.supportedTypes) {
                val key = mimes[type.lowercase()] ?: continue
                val caps = try {
                    info.getCapabilitiesForType(type)
                } catch (_: RuntimeException) {
                    continue
                }
                val video = caps.videoCapabilities
                val entry = out.getOrPut(key) {
                    mutableMapOf("tenBit" to false, "maxWidth" to 0, "maxHeight" to 0, "uhd" to false)
                }
                val wanted = tenBit[key]
                if (key == "dolbyvision" || (wanted != null && caps.profileLevels.any { it.profile in wanted })) {
                    entry["tenBit"] = true
                }
                if (video != null) {
                    entry["maxWidth"] = maxOf(entry["maxWidth"] as Int, video.supportedWidths.upper)
                    entry["maxHeight"] = maxOf(entry["maxHeight"] as Int, video.supportedHeights.upper)
                    if (video.isSizeSupported(3840, 2160)) entry["uhd"] = true
                }
            }
        }
        return out
    }

    /** Whether a decoder is hardware (Android 10+ says so; before, go by Google's naming). */
    private fun isHardware(info: MediaCodecInfo): Boolean {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            return info.isHardwareAccelerated && !info.isAlias
        }
        val name = info.name.lowercase()
        return !name.startsWith("omx.google.") && !name.startsWith("c2.android.") &&
            !name.contains(".sw.") && !name.contains("ffmpeg")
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
        const val WATCH_NEXT_CHANNEL = "app.phoenix.player/watchnext"
        const val UPDATE_CHANNEL = "app.phoenix.player/update"
        const val VOLUME_CHANNEL = "app.phoenix.player/volume"
        const val ENABLE_IMPELLER_FLAG = "--enable-impeller="
    }
}
