package app.phoenix.player

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.util.Log
import java.io.File
import java.util.concurrent.atomic.AtomicInteger

/**
 * In-app updates (ADR 0032): hands an APK the Rust side downloaded and verified to
 * Android's package installer. Android shows its own Install prompt (and, the first
 * time, asks the user to allow installs from Phoenix), and only installs an APK signed
 * with the same key as the installed app.
 */
object AppUpdateInstaller {
    private const val TAG = "PhoenixUpdate"
    private const val IDLE = -1
    private const val PREPARING = -2
    private val active = AtomicInteger(IDLE)

    fun isCurrent(sessionId: Int): Boolean = sessionId >= 0 && active.get() == sessionId

    fun finish(sessionId: Int, status: Int, message: String?) {
        if (sessionId >= 0 && active.compareAndSet(sessionId, IDLE)) {
            onStatus?.invoke(status, message)
        }
    }

    /** Called with the installer's final status (`PackageInstaller.STATUS_*`) and message. */
    @Volatile
    var onStatus: ((Int, String?) -> Unit)? = null

    /**
     * Copies [path] into a new installer session and commits it. Runs the copy off the
     * UI thread; [done] gets null once the session is committed, or an error message.
     */
    fun install(context: Context, path: String, done: (String?) -> Unit) {
        if (!active.compareAndSet(IDLE, PREPARING)) {
            done("An installation is already pending")
            return
        }
        val app = context.applicationContext
        Thread {
            val error = try {
                commit(app, File(path))
                null
            } catch (e: Exception) {
                active.compareAndSet(PREPARING, IDLE)
                Log.w(TAG, "update install failed", e)
                e.message ?: e.javaClass.simpleName
            }
            done(error)
        }.start()
    }

    private fun commit(context: Context, apk: File) {
        require(apk.isFile) { "update file is missing" }
        val installer = context.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        params.setSize(apk.length())
        val sessionId = installer.createSession(params)
        active.set(sessionId)
        try {
            installer.openSession(sessionId).use { session ->
                apk.inputStream().use { input ->
                    session.openWrite("update.apk", 0, apk.length()).use { output ->
                        input.copyTo(output, 1 shl 16)
                        session.fsync(output)
                    }
                }
                // Mutable: the installer adds the status extras. Explicit: Android 14+
                // refuses mutable PendingIntents with implicit intents.
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                    (if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0)
                val status = PendingIntent.getBroadcast(
                    context,
                    sessionId,
                    Intent(context, UpdateInstallReceiver::class.java),
                    flags,
                )
                session.commit(status.intentSender)
            }
        } catch (e: Exception) {
            active.compareAndSet(sessionId, IDLE)
            runCatching { installer.abandonSession(sessionId) }
            throw e
        }
    }
}

/** Receives the installer session's status: shows Android's prompt, reports the result. */
class UpdateInstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val sessionId = intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1)
        if (!AppUpdateInstaller.isCurrent(sessionId)) return
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            @Suppress("DEPRECATION")
            val confirm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
            } else {
                intent.getParcelableExtra(Intent.EXTRA_INTENT)
            }
            try {
                requireNotNull(confirm)
                confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                context.startActivity(confirm)
            } catch (e: Exception) {
                runCatching { context.packageManager.packageInstaller.abandonSession(sessionId) }
                AppUpdateInstaller.finish(sessionId, PackageInstaller.STATUS_FAILURE, e.message)
            }
            return
        }
        val message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
        AppUpdateInstaller.finish(sessionId, status, message)
    }
}
