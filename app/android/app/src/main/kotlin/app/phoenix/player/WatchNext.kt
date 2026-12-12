package app.phoenix.player

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.util.Log
import androidx.tvprovider.media.tv.PreviewChannelHelper
import androidx.tvprovider.media.tv.TvContractCompat
import androidx.tvprovider.media.tv.WatchNextProgram
import java.util.concurrent.Executors

/**
 * The TV home screen's "Play next" / "Continue watching" row (Android's Watch Next
 * programs), kept equal to the app's own Continue Watching cards.
 *
 * Android TV shows every app's programs there; Google TV only shows those of
 * apps Google has certified, so on Google TV this may stay invisible.
 * Picking a program opens the app with `phoenix://resume?key=<card>`.
 */
object WatchNext {
    private const val TAG = "PhoenixWatchNext"

    /** One write at a time, off the UI thread (the TV provider is a database). */
    private val writer = Executors.newSingleThreadExecutor()

    /** The `phoenix://resume?key=...` link a program opens. */
    fun resumeUri(key: String): Uri = Uri.Builder()
        .scheme("phoenix")
        .authority(RESUME_HOST)
        .appendQueryParameter("key", key)
        .build()

    /** The card key in a resume link, or null for any other link. */
    fun resumeKey(data: Uri?): String? {
        if (data == null || data.scheme != "phoenix" || data.host != RESUME_HOST) return null
        return data.getQueryParameter("key")?.takeIf { it.isNotEmpty() }
    }

    /**
     * Makes the row show exactly [items] (newest first), each a map from the Dart
     * side: key, title, isMovie, season, episode, image, wide, positionMs,
     * durationMs, updatedAtMs. Programs of cards that are gone are removed;
     * ones the user removed from the row on the TV stay removed until watched again.
     */
    fun sync(context: Context, items: List<Map<String, Any?>>) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val app = context.applicationContext
        writer.execute {
            try {
                syncNow(app, items)
            } catch (e: RuntimeException) {
                // A TV without the TV provider (or a locked-down one): no home row.
                Log.w(TAG, "sync failed: $e")
            }
        }
    }

    private fun syncNow(context: Context, items: List<Map<String, Any?>>) {
        val resolver = context.contentResolver
        // Only this app's own programs come back.
        val existing = mutableMapOf<String, WatchNextProgram>()
        resolver.query(
            TvContractCompat.WatchNextPrograms.CONTENT_URI,
            WatchNextProgram.PROJECTION,
            null,
            null,
            null,
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                val program = WatchNextProgram.fromCursor(cursor)
                val key = program.internalProviderId
                if (key == null || existing.containsKey(key)) {
                    resolver.delete(TvContractCompat.buildWatchNextProgramUri(program.id), null, null)
                } else {
                    existing[key] = program
                }
            }
        }
        val helper = PreviewChannelHelper(context)
        val wanted = mutableSetOf<String>()
        for (item in items) {
            val key = item["key"] as? String ?: continue
            wanted += key
            val program = build(context, key, item)
            val old = existing[key]
            when {
                old == null -> helper.publishWatchNextProgram(program)
                // Removed from the row on the TV: leave it out until it is
                // watched again (then it goes back to the front of the row).
                !old.isBrowsable -> if (program.lastEngagementTimeUtcMillis > old.lastEngagementTimeUtcMillis) {
                    resolver.delete(TvContractCompat.buildWatchNextProgramUri(old.id), null, null)
                    helper.publishWatchNextProgram(program)
                }
                else -> helper.updateWatchNextProgram(program, old.id)
            }
        }
        for ((key, old) in existing) {
            if (key !in wanted) {
                resolver.delete(TvContractCompat.buildWatchNextProgramUri(old.id), null, null)
            }
        }
    }

    private fun build(context: Context, key: String, item: Map<String, Any?>): WatchNextProgram {
        val isMovie = item["isMovie"] as? Boolean ?: true
        val builder = WatchNextProgram.Builder()
        builder.setWatchNextType(TvContractCompat.WatchNextPrograms.WATCH_NEXT_TYPE_CONTINUE)
            .setLastEngagementTimeUtcMillis(number(item["updatedAtMs"]) ?: System.currentTimeMillis())
            .setType(
                if (isMovie) TvContractCompat.PreviewProgramColumns.TYPE_MOVIE
                else TvContractCompat.PreviewProgramColumns.TYPE_TV_EPISODE,
            )
            .setTitle(item["title"] as? String ?: "")
            .setInternalProviderId(key)
            .setIntentUri(
                Uri.parse(
                    Intent(context, MainActivity::class.java)
                        .setAction(Intent.ACTION_VIEW)
                        .setData(resumeUri(key))
                        .toUri(Intent.URI_INTENT_SCHEME),
                ),
            )
        if (!isMovie) {
            (item["season"] as? Int)?.let { builder.setSeasonNumber(it) }
            (item["episode"] as? Int)?.let { builder.setEpisodeNumber(it) }
        }
        (item["image"] as? String)?.takeIf { it.isNotEmpty() }?.let { image ->
            builder.setPosterArtUri(Uri.parse(image))
                .setPosterArtAspectRatio(
                    if (item["wide"] == true) TvContractCompat.PreviewProgramColumns.ASPECT_RATIO_16_9
                    else TvContractCompat.PreviewProgramColumns.ASPECT_RATIO_2_3,
                )
        }
        val duration = number(item["durationMs"])
        val position = number(item["positionMs"])
        if (duration != null && duration > 0 && position != null) {
            builder.setDurationMillis(duration.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
                .setLastPlaybackPositionMillis(position.coerceIn(0, duration).toInt())
        }
        return builder.build()
    }

    /** Dart ints arrive as Int or Long, depending on size. */
    private fun number(value: Any?): Long? = (value as? Number)?.toLong()

    private const val RESUME_HOST = "resume"
}
