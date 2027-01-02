package com.audionplayer.audion

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.support.v4.media.MediaBrowserCompat.MediaItem
import android.support.v4.media.MediaMetadataCompat
import android.support.v4.media.session.MediaSessionCompat
import android.support.v4.media.session.PlaybackStateCompat
import android.util.Log
import android.view.KeyEvent
import android.webkit.WebView
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.media.MediaBrowserServiceCompat
import androidx.media.MediaBrowserServiceCompat.BrowserRoot
import androidx.media.MediaBrowserServiceCompat.Result
import androidx.media.app.NotificationCompat.MediaStyle
import androidx.media.utils.MediaConstants
import java.net.URL
import org.json.JSONObject
import kotlinx.coroutines.*

/**
 * foreground service for persistent media notification with playback controls
 * shows track title, artist, album art, and play/pause/next/prev buttons,
 * similar to spotify's media notification
 *
 * also acts as the media browser service for android auto / aaos / bluetooth
 * avrcp browsing => this is the same service google's own samples use for
 * both roles, since auto needs the session token this service already owns
 */
class MediaNotificationService : MediaBrowserServiceCompat(), AudionLibraryBridge.NativeNotificationCallback {

    companion object {
        const val CHANNEL_ID = "audion_media_channel"
        const val NOTIFICATION_ID = 1001
        private const val TAG = "AudionNotif"

        const val ACTION_PLAY_PAUSE = "com.audionplayer.audion.PLAY_PAUSE"
        const val ACTION_PREVIOUS = "com.audionplayer.audion.PREVIOUS"
        const val ACTION_NEXT = "com.audionplayer.audion.NEXT"
        const val ACTION_BACK = "com.audionplayer.audion.TIME_BACK"
        const val ACTION_FORWARD = "com.audionplayer.audion.TIME_FORWARD"

        /** A book or an episode plays: every way to go back or on skips 30 s back or 15 s forward. */
        @Volatile var skipsByTime = false
        @Volatile var playbackSpeed = 1f
        const val ACTION_LOVE = "com.audionplayer.audion.LOVE"
        const val ACTION_STOP = "com.audionplayer.audion.STOP"

        const val EXTRA_TITLE = "title"
        const val EXTRA_ARTIST = "artist"
        const val EXTRA_ALBUM = "album"
        const val EXTRA_IS_PLAYING = "is_playing"
        const val EXTRA_IS_LOVED = "is_loved"
        const val EXTRA_ART_URL = "art_url"
        const val EXTRA_CURRENT_TIME = "current_time"
        const val EXTRA_DURATION = "duration"
        const val EXTRA_IS_SHUFFLED = "is_shuffled"
        const val EXTRA_REPEAT_MODE = "repeat_mode"

        // Reference to the WebView for evaluating JS commands
        var webViewRef: WebView? = null

        // mirrors the isPlaying the frontend last reported via onStartCommand's metadata update => 
        // needed because ACTION_PLAY_PAUSE (unlike MediaSessionCompat.Callback's onPlay()/onPause())
        // doesn't know which direction to flip without this
        // note: the very first notification tap after a cold play could pick the wrong direction
        @Volatile
        var lastKnownIsPlaying = false

        // Android ends the app when the service is stopped between startForegroundService and startForeground
        private var starting = 0
        private var stopsOnceStarted = false

        @Synchronized
        fun start(context: Context, intent: Intent) {
            stopsOnceStarted = false
            ContextCompat.startForegroundService(context, intent)
            starting++
        }

        @Synchronized
        fun stop(context: Context) {
            AuralisPlayer.service = null
            if (starting > 0) stopsOnceStarted = true
            else context.stopService(Intent(context, MediaNotificationService::class.java))
        }

        /** Whether it is to stop after all. */
        @Synchronized
        private fun started(): Boolean {
            starting--
            return starting == 0 && stopsOnceStarted
        }

        /** Has Audion's own queue play a track by its id in the browse tree. The page does so too, once [condition] holds there. */
        fun playTrack(mediaId: String, condition: String = "true") {
            val script = "if ($condition) window.__audionPlayTrackId?.('$mediaId')"
            webViewRef?.let { it.post { it.evaluateJavascript(script, null) } }
            // starting a track from auto's browse/search ui also starts playback
            lastKnownIsPlaying = true
            AudionLibraryBridge.playTrack(mediaId)
        }
    }

    private var mediaSession: MediaSessionCompat? = null
    private val serviceScope = CoroutineScope(Dispatchers.IO + SupervisorJob())
    private var currentArtBitmap: Bitmap? = null
    private var currentArtUrl: String? = null

    // merged "last known" state, kept up to date by both the js driven path
    // (onStartCommand's else branch) and the native path
    // (onNativeAudioEvent) => whichever fires most recently wins
    // a native trackChanged event reuses whatever was last known
    private var currentTitle = "Unknown Title"
    private var currentArtist = "Unknown Artist"
    private var currentAlbum = ""
    private var currentIsLoved = false
    private var currentIsShuffled = false
    private var currentRepeatMode = "none"
    private var currentDurationSecs: Double? = null
    private var currentPositionSecs: Double = 0.0

    // not readable by that other process until we explicitly grant it read access for exactly this package
    // onGetRoot is called once per client connection, before any onLoadChildren/onSearch
    // call from that client, so caching it here is safe
    private var browsingClientPackageName: String? = null

    private lateinit var audioManager: AudioManager
    private var audioFocusRequest: AudioFocusRequest? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var hasAudioFocus = false
    private var pausedByFocusLoss = false
    private var lacksFocusForNow = false
    private var isDucked = false
    private var showedAuralis = false

    private fun updateWakeLock(playing: Boolean) {
        try {
            if (playing) {
                if (wakeLock == null) {
                    val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
                    wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Audion::PlaybackWakeLock").apply {
                        setReferenceCounted(false)
                    }
                }
                if (wakeLock?.isHeld == false) {
                    wakeLock?.acquire()
                }
                // Auralis's queue goes on without the page
                if (!AuralisPlayer.writes()) keepPageAwake()
            } else {
                if (wakeLock?.isHeld == true) {
                    wakeLock?.release()
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "Failed to update WakeLock", e)
        }
    }

    /**
     * The page decides what plays once the queue ran out. Leaving the app while paused puts it to sleep, and
     * MainActivity.onPause only keeps it up when something played then: playing on from here has to wake it.
     */
    private fun keepPageAwake() {
        webViewRef?.onResume()
        webViewRef?.resumeTimers()
    }

    private val focusChangeListener = AudioManager.OnAudioFocusChangeListener { focusChange ->
        when (focusChange) {
            AudioManager.AUDIOFOCUS_GAIN -> {
                lacksFocusForNow = false
                // between the ringing and the call, or by mistake in the middle of one
                if (!isCalled()) goOn()
            }
            AudioManager.AUDIOFOCUS_LOSS -> {
                pausedByFocusLoss = false
                hasAudioFocus = false
                lacksFocusForNow = false
                if (!AuralisPlayer.takes("focusLost") && lastKnownIsPlaying) {
                    if (webViewRef != null) {
                        evaluateJs("window.__audionMediaAction?.('pause')")
                    } else {
                        AudionLibraryBridge.pause()
                    }
                    lastKnownIsPlaying = false
                }
                abandonAppAudioFocus()
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                lacksFocusForNow = true
                pauseForNow()
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> {
                lacksFocusForNow = true
                if (lastKnownIsPlaying && !isDucked && !AuralisPlayer.takes("duck")) {
                    isDucked = true
                    evaluateJs("window.__audionAudioFocus?.('duck', 0.3)")
                }
            }
        }
    }

    private fun pauseForNow() {
        if (!AuralisPlayer.takes("focusLost forNow") && lastKnownIsPlaying) {
            pausedByFocusLoss = true
            if (webViewRef != null) {
                evaluateJs("window.__audionMediaAction?.('pause')")
            } else {
                AudionLibraryBridge.pause()
            }
            lastKnownIsPlaying = false
        }
    }

    /** Plays on what [pauseForNow] paused, as loud as before. */
    private fun goOn() {
        AuralisPlayer.takes("unduck")
        if (AuralisPlayer.takes("focusGained")) pausedByFocusLoss = false
        if (isDucked) {
            isDucked = false
            evaluateJs("window.__audionAudioFocus?.('unduck', 1.0)")
        }
        if (pausedByFocusLoss) {
            pausedByFocusLoss = false
            if (webViewRef != null) {
                evaluateJs("window.__audionMediaAction?.('play')")
            } else {
                AudionLibraryBridge.resume()
            }
            lastKnownIsPlaying = true
        }
    }

    /**
     * Android mutes what plays during a call, but gives the focus back in the middle of some. So the call itself
     * counts too, or a podcast runs on unheard.
     */
    private var callListener: AudioManager.OnModeChangedListener? = null

    private fun listenForCalls() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
        val listener = AudioManager.OnModeChangedListener { mode ->
            when (mode) {
                AudioManager.MODE_IN_CALL, AudioManager.MODE_IN_COMMUNICATION -> pauseForNow()
                AudioManager.MODE_NORMAL -> if (!lacksFocusForNow) goOn()
            }
        }
        audioManager.addOnModeChangedListener(mainExecutor, listener)
        callListener = listener
    }

    /** Whether the phone rings or is in a call. Never so where its end would not be heard of. */
    private fun isCalled() = callListener != null && audioManager.mode in
        listOf(AudioManager.MODE_RINGTONE, AudioManager.MODE_IN_CALL, AudioManager.MODE_IN_COMMUNICATION)

    private val becomingNoisyReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) {
                Log.i(TAG, "ACTION_AUDIO_BECOMING_NOISY received — pausing playback")
                pausedByFocusLoss = false
                if (!AuralisPlayer.takes("unplugged") && lastKnownIsPlaying) {
                    if (webViewRef != null) {
                        evaluateJs("window.__audionMediaAction?.('pause')")
                    } else {
                        AudionLibraryBridge.pause()
                    }
                    lastKnownIsPlaying = false
                }
                evaluateJs("window.__audionAndroidAudioRoute?.('becoming_noisy', 'disconnect', '')")
            }
        }
    }

    private val audioDeviceCallback = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(addedDevices: Array<out AudioDeviceInfo>) {
            for (d in addedDevices) {
                if (!d.isSink) continue
                val kind = classifyAndroidAudioDevice(d.type) ?: continue
                val name = d.productName?.toString()?.replace("'", "\\'") ?: kind
                Log.i(TAG, "Audio output device added: type=$kind name=$name")
                evaluateJs("window.__audionAndroidAudioRoute?.('added', '$kind', '$name')")
            }
        }

        override fun onAudioDevicesRemoved(removedDevices: Array<out AudioDeviceInfo>) {
            for (d in removedDevices) {
                if (!d.isSink) continue
                val kind = classifyAndroidAudioDevice(d.type) ?: continue
                val name = d.productName?.toString()?.replace("'", "\\'") ?: kind
                Log.i(TAG, "Audio output device removed: type=$kind name=$name")
                evaluateJs("window.__audionAndroidAudioRoute?.('removed', '$kind', '$name')")
            }
        }
    }

    private fun classifyAndroidAudioDevice(type: Int): String? {
        return when (type) {
            AudioDeviceInfo.TYPE_WIRED_HEADSET,
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES -> "wired"
            AudioDeviceInfo.TYPE_USB_HEADSET,
            AudioDeviceInfo.TYPE_USB_DEVICE -> "usb_dac"
            AudioDeviceInfo.TYPE_BLUETOOTH_A2DP,
            AudioDeviceInfo.TYPE_BLE_HEADSET -> "bluetooth"
            else -> null
        }
    }

    private fun requestAppAudioFocus(): Boolean {
        if (hasAudioFocus) return true
        val res = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val req = audioFocusRequest ?: AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build()
                )
                .setAcceptsDelayedFocusGain(true)
                .setOnAudioFocusChangeListener(focusChangeListener)
                .build()
                .also { audioFocusRequest = it }
            audioManager.requestAudioFocus(req)
        } else {
            @Suppress("DEPRECATION")
            audioManager.requestAudioFocus(
                focusChangeListener,
                AudioManager.STREAM_MUSIC,
                AudioManager.AUDIOFOCUS_GAIN
            )
        }
        hasAudioFocus = (res == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
        return hasAudioFocus
    }

    private fun abandonAppAudioFocus() {
        if (!hasAudioFocus) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            audioFocusRequest?.let { audioManager.abandonAudioFocusRequest(it) }
        } else {
            @Suppress("DEPRECATION")
            audioManager.abandonAudioFocus(focusChangeListener)
        }
        hasAudioFocus = false
    }

    // no manual onBind override => MediaBrowserServiceCompat's own implementation
    // handles the browse binding protocol auto/aaos/bluetooth avrcp clients use

    override fun onCreate() {
        super.onCreate()
        AuralisPlayer.menu = this
        audioManager = getSystemService(Context.AUDIO_SERVICE) as AudioManager
        registerReceiver(becomingNoisyReceiver, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        audioManager.registerAudioDeviceCallback(audioDeviceCallback, android.os.Handler(android.os.Looper.getMainLooper()))
        listenForCalls()
        createNotificationChannel()
        setupMediaSession()
        // exposes the session to browsing clients, required for MediaBrowserServiceCompat
        sessionToken = mediaSession?.sessionToken
        // native (rust) -> kotlin notification sync, 
        // see onNativeAudioEvent
        // this needs to happen even if the webview never comes up
        AudionLibraryBridge.registerNotificationCallback(this)
    }

    /**
     * AudionLibraryBridge.NativeNotificationCallback
     * (see notify_track_changed/notify_position/notify_playing_state in jni_bridge.rs)
     * on whichever native thread produced the event, => hop over before touching mediaSession/notification apis
     */
    override fun onNativeAudioEvent(json: String) {
        val handler = android.os.Handler(android.os.Looper.getMainLooper())
        handler.post {
            if (AuralisPlayer.writes()) return@post
            try {
                val obj = JSONObject(json)
                when (obj.optString("type")) {
                    "trackChanged" -> {
                        currentTitle = obj.optString("title", "Unknown Title")
                        currentArtist = obj.optString("artist", "Unknown Artist")
                        val album = obj.optString("album", "")
                        // without the app nothing else says that the book is over
                        if (webViewRef == null && album != currentAlbum) {
                            skipsByTime = false
                            playbackSpeed = 1f
                        }
                        currentAlbum = album
                        currentDurationSecs = if (obj.has("durationSecs") && !obj.isNull("durationSecs")) {
                            obj.optDouble("durationSecs")
                        } else {
                            null
                        }
                        currentPositionSecs = 0.0
                        lastKnownIsPlaying = obj.optBoolean("isPlaying", true)
                        if (lastKnownIsPlaying) {
                            requestAppAudioFocus()
                        }
                        updateWakeLock(lastKnownIsPlaying)
                        // local paths need the file:// scheme added
                        val artPath = if (obj.isNull("artPath")) null else obj.optString("artPath", null)
                        val artUrlForNotification = when {
                            artPath.isNullOrEmpty() -> null
                            artPath.startsWith("http://") || artPath.startsWith("https://") || artPath.startsWith("file://") -> artPath
                            else -> "file://$artPath"
                        }
                        // art changed => force a reload by clearing the cached bitmap/url
                        if (artUrlForNotification != currentArtUrl) {
                            currentArtBitmap = null
                            // or the same cover would not be loaded again after a song without one
                            if (artUrlForNotification == null) currentArtUrl = null
                        }
                        applyNotificationState(artUrlForNotification)
                    }
                    "position" -> {
                        currentPositionSecs = obj.optDouble("positionSecs", currentPositionSecs)
                        applyNotificationState(null)
                    }
                    "playbackState" -> {
                        catchUpPosition()
                        lastKnownIsPlaying = obj.optBoolean("isPlaying", lastKnownIsPlaying)
                        if (lastKnownIsPlaying) {
                            requestAppAudioFocus()
                        }
                        updateWakeLock(lastKnownIsPlaying)
                        applyNotificationState(null)
                    }
                    else -> {
                        Log.w(TAG, "onNativeAudioEvent: unknown type in $json")
                    }
                }
            } catch (e: Exception) {
                Log.e(TAG, "onNativeAudioEvent: failed to parse $json", e)
            }
        }
    }

    /** Shows what Auralis's queue plays. */
    fun show(sign: AuralisPlayer.Sign) {
        showedAuralis = true
        skipsByTime = sign.skipsByTime
        playbackSpeed = sign.speed
        currentTitle = sign.title
        currentArtist = sign.artist
        currentAlbum = sign.album
        currentIsShuffled = sign.isShuffled
        currentRepeatMode = sign.repeatMode
        currentDurationSecs = sign.duration
        currentPositionSecs = sign.position()
        lastKnownIsPlaying = sign.isPlaying
        if (sign.isPlaying) requestAppAudioFocus()
        updateWakeLock(sign.isPlaying)
        if (sign.art != currentArtUrl) {
            currentArtBitmap = null
            if (sign.art == null) currentArtUrl = null
        }
        applyNotificationState(sign.art)
    }

    /** Puts away what Auralis's queue showed. A car may keep this service on, so it is shown as paused first. */
    fun hide() {
        lastKnownIsPlaying = false
        updateWakeLock(false)
        applyNotificationState(null)
        stopForeground(STOP_FOREGROUND_REMOVE)
        stop(this)
    }

    private fun startedForAuralis(isCounted: Boolean): Int {
        // Android wants something shown at each start
        val sign = AuralisPlayer.sign
        if (sign != null) show(sign) else hide()
        if (!isCounted || !started()) return START_STICKY
        stopSelf()
        return START_NOT_STICKY
    }

    /** The place is said only when it jumps. In between it is as far as the session has counted. */
    private fun catchUpPosition() {
        val state = mediaSession?.controller?.playbackState ?: return
        if (state.state != PlaybackStateCompat.STATE_PLAYING || state.position < 0) return
        val passed = android.os.SystemClock.elapsedRealtime() - state.lastPositionUpdateTime
        currentPositionSecs = (state.position + passed * state.playbackSpeed) / 1000.0
    }

    private fun applyNotificationState(artUrlOverride: String?) {
        updateNotification(
            currentTitle,
            currentArtist,
            currentAlbum,
            lastKnownIsPlaying,
            currentIsLoved,
            artUrlOverride,
            formatSecondsForNotification(currentPositionSecs),
            currentDurationSecs?.let { formatSecondsForNotification(it) },
            currentIsShuffled,
            currentRepeatMode
        )
    }

    /** updateNotification expects currentTime/duration as the same string format onStartCommand's EXTRA_CURRENT_TIME/EXTRA_DURATION already use */
    private fun formatSecondsForNotification(totalSeconds: Double): String {
        val total = totalSeconds.toLong().coerceAtLeast(0)
        val h = total / 3600
        val m = (total % 3600) / 60
        val s = total % 60
        return if (h > 0) String.format("%d:%02d:%02d", h, m, s) else String.format("%d:%02d", m, s)
    }

    override fun onGetRoot(
        clientPackageName: String,
        clientUid: Int,
        rootHints: Bundle?
    ): BrowserRoot {
        // rootHints/clientPackageName let us vary the tree per caller later
        // (e.g. a slimmer tree for bluetooth avrcp vs full for auto) (not needed yet)
        //
        // also cached so 
        // onLoadChildren/onSearch know who to grant iconUri read access to
        // (see browsingClientPackageName above)
        browsingClientPackageName = clientPackageName
        val extras = Bundle().apply {
            putBoolean(MediaConstants.BROWSER_SERVICE_EXTRAS_KEY_SEARCH_SUPPORTED, true)
        }
        return BrowserRoot(AudionLibraryBridge.ROOT_ID, extras)
    }

    override fun onLoadChildren(parentId: String, result: Result<List<MediaItem>>) {
        // detach because the bridge call may not resolve synchronously
        result.detach()
        serviceScope.launch {
            val children = AudionLibraryBridge.getChildren(applicationContext, parentId)
            grantArtUriPermissions(children)
            withContext(Dispatchers.Main) {
                result.sendResult(children)
            }
        }
    }

    override fun onSearch(query: String, extras: Bundle?, result: Result<List<MediaItem>>) {
        // auto's search box has no concept of our 4 library chips (tracks/
        // albums/artists/playlists) => query every scope and merge, capped
        // to a single reasonable list length rather than 4x the per-scope limit
        result.detach()
        serviceScope.launch {
            val own = listOf("tracks", "albums", "artists", "playlists")
                .flatMap { scope -> AudionLibraryBridge.search(applicationContext, scope, query) }
                .take(30)
            // the best few podcasts and books come first, or the songs would leave no room for them
            val spoken = AudionLibraryBridge.search(applicationContext, "auralis", query)
            val merged = spoken.take(5) + own + spoken.drop(5).take(15)
            grantArtUriPermissions(merged)
            withContext(Dispatchers.Main) {
                result.sendResult(merged)
            }
        }
    }

    /**
     * our FileProvider is exported="false",
     * so every content:// iconUri we hand back
     * has to be explicitly granted to the browsing client
     */
    private fun grantArtUriPermissions(items: List<MediaItem>) {
        val clientPackageName = browsingClientPackageName ?: return
        for (item in items) {
            val iconUri = item.description.iconUri ?: continue
            if (iconUri.scheme == "content") {
                try {
                    grantUriPermission(
                        clientPackageName,
                        iconUri,
                        Intent.FLAG_GRANT_READ_URI_PERMISSION
                    )
                } catch (e: SecurityException) {
                    Log.w(TAG, "failed to grant art uri permission for $iconUri to $clientPackageName", e)
                }
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        AuralisPlayer.service = this
        if (intent?.action == null && AuralisPlayer.writes()) return startedForAuralis(intent != null)
        when (intent?.action) {
            ACTION_PLAY_PAUSE -> {
                if (AuralisPlayer.takes("playPause")) return START_STICKY
                if (webViewRef != null) {
                    evaluateJs("window.__audionMediaAction?.('playPause')")
                } else {
                    if (lastKnownIsPlaying) AudionLibraryBridge.pause() else AudionLibraryBridge.resume()
                }
            }
            ACTION_PREVIOUS -> step(false)
            ACTION_NEXT -> step(true)
            ACTION_LOVE -> {
                evaluateJs("window.__audionMediaAction?.('love')")
                // no JNI fallback: love/like has no native export
                // so this action is webview only for now
            }
            ACTION_STOP -> {
                if (AuralisPlayer.takes("stop")) return START_NOT_STICKY
                evaluateJs("window.__audionMediaAction?.('stop')")
                AudionLibraryBridge.stop()
                stopSelf()
                return START_NOT_STICKY
            }
            else -> {
                // Update notification with metadata from intent
                val title = intent?.getStringExtra(EXTRA_TITLE) ?: "Unknown Title"
                val artist = intent?.getStringExtra(EXTRA_ARTIST) ?: "Unknown Artist"
                val album = intent?.getStringExtra(EXTRA_ALBUM) ?: ""
                val isPlaying = intent?.getBooleanExtra(EXTRA_IS_PLAYING, false) ?: false
                if (isPlaying) {
                    requestAppAudioFocus()
                }
                updateWakeLock(isPlaying)
                lastKnownIsPlaying = isPlaying
                // a song without a cover would keep that of Auralis's before it
                if (showedAuralis && intent?.getStringExtra(EXTRA_ART_URL) == null) {
                    showedAuralis = false
                    currentArtBitmap = null
                    currentArtUrl = null
                }
                val isLoved = intent?.getBooleanExtra(EXTRA_IS_LOVED, false) ?: false
                val artUrl = intent?.getStringExtra(EXTRA_ART_URL)
                val currentTime = intent?.getStringExtra(EXTRA_CURRENT_TIME) ?: null
                val duration = intent?.getStringExtra(EXTRA_DURATION) ?: null
                val isShuffled = intent?.getBooleanExtra(EXTRA_IS_SHUFFLED, false) ?: false
                val repeatMode = intent?.getStringExtra(EXTRA_REPEAT_MODE) ?: "none"

                // keep the shared last known state (see field doc comments) in sync with whatever the js side just reported
                // so a native side event arriving later 
                // (position tick, playbackState flip) merges against real values
                currentTitle = title
                currentArtist = artist
                currentAlbum = album
                currentIsLoved = isLoved
                currentIsShuffled = isShuffled
                currentRepeatMode = repeatMode
                parseTimeToMillis(currentTime)?.let { currentPositionSecs = it / 1000.0 }
                currentDurationSecs = parseTimeToMillis(duration)?.let { it / 1000.0 }

                Log.d(TAG, "onStartCommand: title=$title artUrl=${artUrl?.let { it.take(80) + if (it.length > 80) "..." else "" }} (len=${artUrl?.length ?: 0}, prefix=${artUrl?.take(16)})")

                updateNotification(title, artist, album, isPlaying, isLoved, artUrl, currentTime, duration, isShuffled, repeatMode)
                if (intent != null && started()) {
                    stopSelf()
                    return START_NOT_STICKY
                }
            }
        }

        return START_STICKY
    }

    private fun createNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                CHANNEL_ID,
                "Music Playback",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "Shows current playing track with controls"
                setShowBadge(false)
                lockscreenVisibility = Notification.VISIBILITY_PUBLIC
            }

            val notificationManager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            notificationManager.createNotificationChannel(channel)
        }
    }

    private fun setupMediaSession() {
        mediaSession = MediaSessionCompat(this, "AudionMediaSession").apply {
            setFlags(
                MediaSessionCompat.FLAG_HANDLES_MEDIA_BUTTONS or
                MediaSessionCompat.FLAG_HANDLES_TRANSPORT_CONTROLS
            )

            setCallback(object : MediaSessionCompat.Callback() {
                override fun onPlay() {
                    if (AuralisPlayer.takes("play")) return
                    pausedByFocusLoss = false
                    if (webViewRef != null) {
                        evaluateJs("window.__audionMediaAction?.('play')")
                    } else {
                        AudionLibraryBridge.resume()
                    }
                    lastKnownIsPlaying = true
                }
                override fun onPause() {
                    if (AuralisPlayer.takes("pause")) return
                    pausedByFocusLoss = false
                    if (webViewRef != null) {
                        evaluateJs("window.__audionMediaAction?.('pause')")
                    } else {
                        AudionLibraryBridge.pause()
                    }
                    lastKnownIsPlaying = false
                }
                override fun onSkipToPrevious() = step(false)
                override fun onSkipToNext() = step(true)
                override fun onRewind() = step(false)
                override fun onFastForward() = step(true)
                override fun onCustomAction(action: String?, extras: Bundle?) {
                    when (action) {
                        ACTION_BACK -> step(false)
                        ACTION_FORWARD -> step(true)
                    }
                }

                // The session lists no next or previous for a book, so that its two buttons are the skips, and
                // Android would drop those keys of a headset or a car.
                override fun onMediaButtonEvent(mediaButtonEvent: Intent?): Boolean {
                    @Suppress("DEPRECATION")
                    val key = mediaButtonEvent?.getParcelableExtra<KeyEvent>(Intent.EXTRA_KEY_EVENT)
                    if (skipsByTime && key != null) {
                        val forward = when (key.keyCode) {
                            KeyEvent.KEYCODE_MEDIA_NEXT, KeyEvent.KEYCODE_MEDIA_FAST_FORWARD,
                            KeyEvent.KEYCODE_MEDIA_SKIP_FORWARD, KeyEvent.KEYCODE_MEDIA_STEP_FORWARD -> true
                            KeyEvent.KEYCODE_MEDIA_PREVIOUS, KeyEvent.KEYCODE_MEDIA_REWIND,
                            KeyEvent.KEYCODE_MEDIA_SKIP_BACKWARD, KeyEvent.KEYCODE_MEDIA_STEP_BACKWARD -> false
                            else -> return super.onMediaButtonEvent(mediaButtonEvent)
                        }
                        if (key.action == KeyEvent.ACTION_DOWN && key.repeatCount == 0) step(forward)
                        return true
                    }
                    return super.onMediaButtonEvent(mediaButtonEvent)
                }
                override fun onStop() {
                    if (AuralisPlayer.takes("stop")) return
                    evaluateJs("window.__audionMediaAction?.('stop')")
                    AudionLibraryBridge.stop()
                    stopSelf()
                }
                override fun onSeekTo(pos: Long) {
                    if (!AuralisPlayer.takes("seek ${pos / 1000.0}")) AudionLibraryBridge.seek(pos / 1000.0)
                }
                override fun onSetShuffleMode(shuffleMode: Int) {
                    val isOn = shuffleMode != PlaybackStateCompat.SHUFFLE_MODE_NONE
                    if (AuralisPlayer.takes(if (isOn) "shuffle on" else "shuffle off")) return
                    // the frontend only exposes a toggle, not "set to this exact
                    // mode" => each tap just flips current state
                    evaluateJs("window.__audionMediaAction?.('toggleShuffle')")
                    AudionLibraryBridge.setShuffle(isOn)
                }
                override fun onSetRepeatMode(repeatMode: Int) {
                    val mode = when (repeatMode) {
                        PlaybackStateCompat.REPEAT_MODE_ONE -> "one"
                        PlaybackStateCompat.REPEAT_MODE_ALL, PlaybackStateCompat.REPEAT_MODE_GROUP -> "all"
                        else -> "none"
                    }
                    if (AuralisPlayer.takes("repeat $mode")) return
                    // same deal as shuffle, but cycling none -> one -> all -> none
                    evaluateJs("window.__audionMediaAction?.('cycleRepeat')")
                    AudionLibraryBridge.setRepeat(mode)
                }
                override fun onPlayFromMediaId(mediaId: String?, extras: Bundle?) {
                    // fired when a track is tapped in auto's browse/search ui
                    // (not onPlay() => that's only for the transport play button)
                    if (mediaId == null || AuralisPlayer.takes("play $mediaId")) return
                    // a podcast or a book that auralis's queue does not play is the page's, see car.rs
                    if (mediaId.startsWith("abs:")) {
                        evaluateJs("window.__auralisPlayFromCar?.(${JSONObject.quote(mediaId)})")
                        return
                    }
                    // validate against our own "track:<id>" scheme before it ever reaches evaluateJs,
                    //  since this string becomes
                    // literal js source below
                    if (mediaId.matches(Regex("^track:\\d+$"))) playTrack(mediaId)
                }
            })

            isActive = true
        }
    }

    private fun updateNotification(
        title: String,
        artist: String,
        album: String,
        isPlaying: Boolean,
        isLoved: Boolean,
        artUrl: String?,
        currentTime: String?,
        duration: String?,
        isShuffled: Boolean,
        repeatMode: String
    ) {
        // Update media session metadata
        val durationMs = parseTimeToMillis(duration)
        val metadataBuilder = MediaMetadataCompat.Builder()
            .putString(MediaMetadataCompat.METADATA_KEY_TITLE, title)
            .putString(MediaMetadataCompat.METADATA_KEY_ARTIST, artist)
            .putString(MediaMetadataCompat.METADATA_KEY_ALBUM, album)

        // only claim a duration when we actually parsed one => auto/wear/lock-screen
        // progress bars read this, leaving it unset is safer than reporting 0
        if (durationMs != null) {
            metadataBuilder.putLong(MediaMetadataCompat.METADATA_KEY_DURATION, durationMs)
        }

        currentArtBitmap?.let {
            metadataBuilder.putBitmap(MediaMetadataCompat.METADATA_KEY_ALBUM_ART, it)
        }

        mediaSession?.setMetadata(metadataBuilder.build())

        // shuffle/repeat live on the session itself, not the playback state =>
        // this drives auto/aaos's shuffle/repeat icon highlight state
        mediaSession?.setShuffleMode(
            if (isShuffled) PlaybackStateCompat.SHUFFLE_MODE_ALL else PlaybackStateCompat.SHUFFLE_MODE_NONE
        )
        mediaSession?.setRepeatMode(repeatModeToCompat(repeatMode))

        // Update playback state with transport controls.
        val positionMs = parseTimeToMillis(currentTime) ?: PlaybackStateCompat.PLAYBACK_POSITION_UNKNOWN
        val stateBuilder = PlaybackStateCompat.Builder()
            .setActions(
                // earbuds send play and pause as keys of their own, and Android drops a key that is not listed
                PlaybackStateCompat.ACTION_PLAY or
                PlaybackStateCompat.ACTION_PAUSE or
                PlaybackStateCompat.ACTION_PLAY_PAUSE or
                (if (skipsByTime) PlaybackStateCompat.ACTION_REWIND or PlaybackStateCompat.ACTION_FAST_FORWARD
                else PlaybackStateCompat.ACTION_SKIP_TO_PREVIOUS or PlaybackStateCompat.ACTION_SKIP_TO_NEXT) or
                PlaybackStateCompat.ACTION_STOP or
                PlaybackStateCompat.ACTION_SEEK_TO or
                PlaybackStateCompat.ACTION_SET_SHUFFLE_MODE or
                PlaybackStateCompat.ACTION_SET_REPEAT_MODE
            )
            .setState(
                if (isPlaying) PlaybackStateCompat.STATE_PLAYING else PlaybackStateCompat.STATE_PAUSED,
                positionMs,
                playbackSpeed
            )

        // the system fills the places of previous and next with these, as the session lists neither
        if (skipsByTime) {
            stateBuilder
                .addCustomAction(ACTION_BACK, "Back 30 seconds", R.drawable.ic_time_back)
                .addCustomAction(ACTION_FORWARD, "Forward 15 seconds", R.drawable.ic_time_forward)
        }

        mediaSession?.setPlaybackState(stateBuilder.build())

        // Load album art asynchronously if URL changed
        Log.d(TAG, "updateNotification: artUrl=${artUrl?.take(60)} currentArtUrl=${currentArtUrl?.take(60)} changed=${artUrl != currentArtUrl} hasBitmap=${currentArtBitmap != null}")

        if (artUrl != null && artUrl != currentArtUrl && artUrl.isNotEmpty()) {
            currentArtUrl = artUrl
            serviceScope.launch {
                try {
                    Log.d(TAG, "Loading art from: ${artUrl.take(120)}")
                    val bitmap = loadBitmap(artUrl)
                    if (bitmap != null) {
                        Log.d(TAG, "Art loaded successfully: ${bitmap.width}x${bitmap.height}")
                        // another song may have come meanwhile
                        if (artUrl != currentArtUrl) return@launch
                        currentArtBitmap = bitmap
                        // Re-update with the loaded bitmap
                        withContext(Dispatchers.Main) {
                            val sign = AuralisPlayer.sign?.takeIf { AuralisPlayer.writes() }
                            if (sign != null) show(sign)
                            else {
                                // the song may have begun or moved on while the cover was read
                                catchUpPosition()
                                applyNotificationState(null)
                            }
                        }
                    } else {
                        Log.w(TAG, "Art load returned null bitmap for url: ${artUrl.take(120)}")
                        // tried again the next time something is shown
                        if (AuralisPlayer.writes() && artUrl == currentArtUrl) currentArtUrl = null
                    }
                } catch (e: Exception) {
                    Log.e(TAG, "Art loading failed for url: ${artUrl.take(120)}", e)
                }
            }
        }

        // Build notification
        val notification = buildNotification(title, artist, album, isPlaying, isLoved)
        startForeground(NOTIFICATION_ID, notification)
    }

    private fun buildNotification(
        title: String,
        artist: String,
        album: String,
        isPlaying: Boolean,
        isLoved: Boolean
    ): Notification {
        Log.d(TAG, "buildNotification: smallIcon=R.drawable.ic_notification hasLargeIconBitmap=${currentArtBitmap != null}${currentArtBitmap?.let { " (${it.width}x${it.height})" } ?: ""}")

        // Intent to open the app when notification is tapped
        val contentIntent = packageManager.getLaunchIntentForPackage(packageName)?.let {
            PendingIntent.getActivity(
                this, 0, it,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
        }

        // Action intents
        val previousIntent = PendingIntent.getService(
            this, 1,
            Intent(this, MediaNotificationService::class.java).apply { action = ACTION_PREVIOUS },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val playPauseIntent = PendingIntent.getService(
            this, 2,
            Intent(this, MediaNotificationService::class.java).apply { action = ACTION_PLAY_PAUSE },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val nextIntent = PendingIntent.getService(
            this, 3,
            Intent(this, MediaNotificationService::class.java).apply { action = ACTION_NEXT },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val stopIntent = PendingIntent.getService(
            this, 4,
            Intent(this, MediaNotificationService::class.java).apply { action = ACTION_STOP },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val builder = NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle(title)
            .setContentText(artist)
            .setSubText(album)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentIntent(contentIntent)
            .setDeleteIntent(stopIntent)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setOngoing(isPlaying)
            .setShowWhen(false)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .addAction(
                if (skipsByTime) R.drawable.ic_time_back else R.drawable.ic_skip_previous,
                if (skipsByTime) "Back 30 seconds" else "Previous",
                previousIntent
            )
            .addAction(
                if (isPlaying) R.drawable.ic_pause else R.drawable.ic_play,
                if (isPlaying) "Pause" else "Play",
                playPauseIntent
            )
            .addAction(
                if (skipsByTime) R.drawable.ic_time_forward else R.drawable.ic_skip_next,
                if (skipsByTime) "Forward 15 seconds" else "Next",
                nextIntent
            )
            .setStyle(
                MediaStyle()
                    .setMediaSession(mediaSession?.sessionToken)
                    .setShowActionsInCompactView(0, 1, 2) // previous, play/pause, next
                    .setShowCancelButton(true)
                    .setCancelButtonIntent(stopIntent)
            )

        currentArtBitmap?.let {
            builder.setLargeIcon(it)
            Log.d(TAG, "buildNotification: setLargeIcon applied (${it.width}x${it.height})")
        } ?: Log.d(TAG, "buildNotification: no largeIcon set (currentArtBitmap is null)")

        return builder.build()
    }

    private suspend fun loadBitmap(urlStr: String): Bitmap? {
        return withContext(Dispatchers.IO) {
            try {
                // Handle data: URIs
                if (urlStr.startsWith("data:")) {
                    val base64Data = urlStr.substringAfter(",")
                    val decoded = android.util.Base64.decode(base64Data, android.util.Base64.DEFAULT)
                    Log.d(TAG, "loadBitmap: decoding data: URI, base64 len=${base64Data.length}, decoded bytes=${decoded.size}")
                    val bmp = BitmapFactory.decodeByteArray(decoded, 0, decoded.size)
                    Log.d(TAG, "loadBitmap: data: URI decode result=${if (bmp != null) "${bmp.width}x${bmp.height}" else "null (bad image data)"}")
                    return@withContext bmp
                }

                // Handle file:// and http(s):// URLs
                Log.d(TAG, "loadBitmap: opening URLConnection to ${urlStr.take(150)}")
                val url = URL(urlStr)
                val connection = url.openConnection()
                connection.connectTimeout = 5000
                connection.readTimeout = 5000
                val inputStream = connection.getInputStream()
                val bitmap = BitmapFactory.decodeStream(inputStream)
                inputStream.close()
                Log.d(TAG, "loadBitmap: URLConnection result=${if (bitmap != null) "${bitmap.width}x${bitmap.height}" else "null (decodeStream failed)"}")
                bitmap
            } catch (e: Exception) {
                // NOTE: if you see this log line
                // with an asset.localhost URL, the frontend fix in
                // android-notification.ts (fetch()+base64 for that host)
                // isn't taking effect => check it's actually reaching this
                // function as a data: URI instead
                Log.e(TAG, "loadBitmap: failed to load '${urlStr.take(150)}': ${e.javaClass.simpleName}: ${e.message}")
                null
            }
        }
    }

    private fun repeatModeToCompat(mode: String): Int = when (mode) {
        "one" -> PlaybackStateCompat.REPEAT_MODE_ONE
        "all" -> PlaybackStateCompat.REPEAT_MODE_ALL
        else -> PlaybackStateCompat.REPEAT_MODE_NONE
    }

    /**
     * inverse of the frontend's formatDuration
     * (parses "m:ss" or "h:mm:ss") back into milliseconds
     * returns null for the "--:--" unknown sentinel or anything else that doesn't parse, so callers can fall back safely
     */
    private fun parseTimeToMillis(time: String?): Long? {
        if (time.isNullOrEmpty()) return null
        val parts = time.split(":")
        return try {
            val seconds = when (parts.size) {
                2 -> parts[0].toLong() * 60 + parts[1].toLong()
                3 -> parts[0].toLong() * 3600 + parts[1].toLong() * 60 + parts[2].toLong()
                else -> return null
            }
            seconds * 1000
        } catch (e: NumberFormatException) {
            null
        }
    }

    /** Next or previous, which the app turns into a skip by time for a book. Without the app, that is done here. */
    private fun step(forward: Boolean) {
        if (AuralisPlayer.takes(if (forward) "next" else "back")) return
        if (webViewRef != null) {
            evaluateJs("window.__audionMediaAction?.('${if (forward) "next" else "previous"}')")
        } else if (skipsByTime) {
            val end = currentDurationSecs?.minus(1) ?: Double.MAX_VALUE
            AudionLibraryBridge.seek((currentPositionSecs + if (forward) 15 else -30).coerceIn(0.0, maxOf(0.0, end)))
        } else if (forward) {
            AudionLibraryBridge.next()
        } else {
            AudionLibraryBridge.previous()
        }
    }

    private fun evaluateJs(script: String) {
        val wv = webViewRef ?: return
        android.os.Handler(android.os.Looper.getMainLooper()).post {
            wv.evaluateJavascript(script, null)
        }
    }

    override fun onDestroy() {
        if (AuralisPlayer.service === this) AuralisPlayer.service = null
        if (AuralisPlayer.menu === this) AuralisPlayer.menu = null
        try {
            unregisterReceiver(becomingNoisyReceiver)
        } catch (_: IllegalArgumentException) {}
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            callListener?.let { audioManager.removeOnModeChangedListener(it) }
        }
        try {
            audioManager.unregisterAudioDeviceCallback(audioDeviceCallback)
        } catch (_: Exception) {}
        abandonAppAudioFocus()
        updateWakeLock(false)
        serviceScope.cancel()
        mediaSession?.release()
        mediaSession = null
        currentArtBitmap = null
        super.onDestroy()
    }
}
