package com.audionplayer.audion

import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import org.json.JSONObject

/**
 * Between Android and the player of Auralis's queue (src-tauri/src/auralis/android.rs), which needs no page: what is
 * pressed goes there, and what it says is shown.
 */
object AuralisPlayer {
    private const val TAG = "AuralisPlayer"

    /**
     * Whether Auralis's queue does what is named, as `Press::read` in remote.rs has it. If not, it is for the page and
     * Audion's own player, as ever. Answers at once.
     */
    external fun takes(name: String): Boolean

    /** Whether what is shown comes from Auralis's queue, and so from nowhere else. */
    external fun writes(): Boolean

    private external fun register()
    private external fun online()
    private external fun network(metered: Boolean)

    /** Has downloads go on, `opened` when the person opened the app. False when they can't. */
    external fun resume(opened: Boolean): Boolean

    /** Has the app look for new episodes, and say so to `AuralisNews` if it `tells` of them. False when it can't. */
    external fun news(tells: Boolean): Boolean

    /** What to show, which counts on from when it was said. */
    class Sign(json: JSONObject) {
        private val since = SystemClock.elapsedRealtime()
        private val from = json.optDouble("position", 0.0)
        val title: String = json.optString("title")
        val artist = json.textOf("artist") ?: "Unknown Artist"
        val album = json.textOf("album") ?: ""
        val art = json.textOf("art")
        val duration = json.optDouble("duration").takeIf { it > 0 }
        val isPlaying = json.optBoolean("playing")
        /** How fast the place moves on, which it does not while a song loads. */
        val speed = if (json.optBoolean("moves")) json.optDouble("speed", 1.0).toFloat() else 0f
        val isShuffled = json.optBoolean("shuffle")
        val repeatMode = when (json.optString("repeat")) {
            "one" -> "one"
            "queue" -> "all"
            else -> "none"
        }
        val skipsByTime = json.optBoolean("skipsByTime")

        fun position(): Double {
            val passed = if (isPlaying) (SystemClock.elapsedRealtime() - since) / 1000.0 * speed else 0.0
            return (from + passed).coerceAtMost(duration ?: Double.MAX_VALUE)
        }
    }

    private fun JSONObject.textOf(name: String): String? = if (isNull(name)) null else optString(name).ifEmpty { null }

    private val main = Handler(Looper.getMainLooper())
    private lateinit var app: Context

    /** The service once it was started, until it stops. */
    @Volatile var service: MediaNotificationService? = null

    /** The service while a car can ask it for its menu, started or not. */
    @Volatile var menu: MediaNotificationService? = null

    /** Null while there is nothing to show. */
    var sign: Sign? = null
        private set

    /** The track that Audion's queue was last asked to play in the place of Auralis's, until that plays again. */
    @Volatile var own: String? = null
        private set

    fun start(context: Context) {
        app = context
        register()
        val network = context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        network.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            private var works = false

            override fun onAvailable(network: Network) {
                works = false
                // until it is known to cost nothing
                network(true)
                online()
            }

            override fun onCapabilitiesChanged(network: Network, can: NetworkCapabilities) {
                network(!can.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED))
                val now = can.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                if (now && !works) online()
                works = now
            }
        })
    }

    /** Called from Rust. */
    @Suppress("unused")
    fun hear(json: String) {
        main.post {
            val said = JSONObject(json)
            when (said.getString("type")) {
                "downloads" -> AuralisDownloads.hear(app, said)
                "news" -> AuralisNews.hear(app, said.optJSONObject("found"))
                "show" -> show(Sign(said.getJSONObject("sign")))
                "children" -> menu?.notifyChildrenChanged(said.getString("id"))
                "hide" -> {
                    sign = null
                    service?.hide()
                }
                "playTrack" -> {
                    val id = said.getString("id")
                    own = id
                    MediaNotificationService.skipsByTime = false
                    MediaNotificationService.playbackSpeed = 1f
                    // a page that was asleep hears of it late
                    MediaNotificationService.playTrack(id, "window.AndroidMediaNotification?.isOwn('$id')")
                }
            }
        }
    }

    private fun show(what: Sign) {
        sign = what
        // Audion's queue may have come to play since.
        if (!writes()) return
        own = null
        val service = service
        if (service != null) return service.show(what)
        try {
            MediaNotificationService.start(app, Intent(app, MediaNotificationService::class.java))
        } catch (e: Exception) {
            // Android 12 lets no app start this from the background, unless a button was pressed
            Log.w(TAG, "nothing can be shown now", e)
        }
    }
}
