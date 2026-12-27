package com.audionplayer.audion

import android.app.ActivityManager
import android.app.ActivityManager.RunningAppProcessInfo
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.core.app.NotificationCompat
import org.json.JSONObject

/**
 * Keeps the app running while something is left to download, which src-tauri/src/auralis/offline.rs does by itself as
 * long as it runs. Android starts the app for it too, once there is a network it may use. All of this is on the main
 * thread.
 */
object AuralisDownloads {
    private const val JOB = 7301
    private const val NOTIFICATION = 7301
    private const val CHANNEL = "auralis_downloads"

    /** How long nothing may be fetched, as when the server is away, before Android is to try again later. */
    private const val PATIENCE_MS = 60_000L

    /** `title` is null while nothing comes in. */
    private class Work(json: JSONObject) {
        private val loading = json.optJSONObject("loading")
        val left = json.getInt("left")
        val anyNetwork = json.getBoolean("anyNetwork")
        val title: String? = loading?.getString("title")
        val percent = loading?.getInt("percent") ?: 0
    }

    private class Run(val service: DownloadJob, val params: JobParameters) {
        val isUsers = Build.VERSION.SDK_INT >= 34 && params.isUserInitiatedJob
    }

    private val main = Handler(Looper.getMainLooper())
    private val giveUp = Runnable {
        isResting = false
        finish(again = true)
    }
    private var isResting = false
    private var work: Work? = null
    private var run: Run? = null

    /** Whether the person opened the app since the job was last asked for. */
    private var isOpened = false

    /** The person opened the app: what waits is tried now, however long Android was to leave it after failures. */
    fun opened() {
        isOpened = true
        AuralisPlayer.resume(opened = true)
    }

    fun hear(context: Context, said: JSONObject) {
        val now = Work(said)
        // one that is done was fetched, also when that was too quick to be told
        if (now.left != work?.left) stopWatch()
        work = now
        if (now.left == 0) {
            finish(again = false)
            context.getSystemService(JobScheduler::class.java).cancel(JOB)
            return
        }
        schedule(context, now)
        watch()
        show()
    }

    /** Android has the app run for this now. False when there is nothing it could do. */
    fun begin(service: DownloadJob, params: JobParameters): Boolean {
        run = Run(service, params)
        // Android ends the app if this one is not shown within seconds
        show()
        if (!AuralisPlayer.resume(opened = false)) {
            run = null
            return false
        }
        watch()
        return true
    }

    /** Android takes that back. True to have it again once it can be. */
    fun end(): Boolean {
        run = null
        watch()
        return work?.left != 0
    }

    private fun finish(again: Boolean) {
        val ended = run ?: return
        run = null
        watch()
        ended.service.jobFinished(ended.params, again)
    }

    private fun stopWatch() {
        isResting = false
        main.removeCallbacks(giveUp)
    }

    private fun watch() {
        val rests = run != null && work?.title == null
        if (rests == isResting) return
        if (!rests) return stopWatch()
        isResting = true
        main.postDelayed(giveUp, PATIENCE_MS)
    }

    private fun schedule(context: Context, work: Work) {
        val jobs = context.getSystemService(JobScheduler::class.java)
        val network = if (work.anyNetwork) JobInfo.NETWORK_TYPE_ANY else JobInfo.NETWORK_TYPE_UNMETERED
        val old = jobs.getPendingJob(JOB)
        @Suppress("DEPRECATION")
        val fits = old != null && old.networkType == network
        // asked for again, one that runs would be stopped, and one that waits loses its wait
        val isAnew = isOpened && run == null
        isOpened = false
        // kept when the phone restarts
        fun job() = JobInfo.Builder(JOB, ComponentName(context, DownloadJob::class.java))
            .setRequiredNetworkType(network)
            .setPersisted(true)
        // One that a person asked for runs for as long as it takes, but starts only from the open app. Any other, and
        // each on an older Android, runs ten minutes at a time.
        if (Build.VERSION.SDK_INT >= 34) {
            if (fits && !isAnew && old!!.isUserInitiated) return
            if (isOpen() && jobs.schedule(job().setUserInitiated(true).build()) == JobScheduler.RESULT_SUCCESS) return
        }
        if (!fits || isAnew) jobs.schedule(job().build())
    }

    private fun isOpen(): Boolean {
        val state = RunningAppProcessInfo()
        ActivityManager.getMyMemoryState(state)
        return state.importance == RunningAppProcessInfo.IMPORTANCE_FOREGROUND
    }

    private fun show() {
        val run = run ?: return
        if (Build.VERSION.SDK_INT < 34 || !run.isUsers) return
        run.service.setNotification(
            run.params, NOTIFICATION, notification(run.service), JobService.JOB_END_NOTIFICATION_POLICY_REMOVE
        )
    }

    private fun notification(context: Context): Notification {
        val channel = NotificationChannel(CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW)
        channel.setShowBadge(false)
        context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        val open = PendingIntent.getActivity(
            context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val title = work?.title
        val more = (work?.left ?: 0) - 1
        return NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(title ?: "Downloading")
            .setContentText(if (more > 0) "$more more after this" else null)
            .setProgress(100, work?.percent ?: 0, title == null)
            .setContentIntent(open)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setOngoing(true)
            .build()
    }
}

/** What Android runs while there is something left to download. */
class DownloadJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean = AuralisDownloads.begin(this, params)

    override fun onStopJob(params: JobParameters): Boolean = AuralisDownloads.end()
}
