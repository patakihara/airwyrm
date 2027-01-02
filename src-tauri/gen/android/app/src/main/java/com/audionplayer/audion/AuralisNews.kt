package com.audionplayer.audion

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
import android.graphics.BitmapFactory
import android.webkit.JavascriptInterface
import androidx.core.app.NotificationCompat
import org.json.JSONObject

/**
 * Notifications of new episodes, which src-tauri/src/auralis/news.rs finds. Android runs the app for that about once an
 * hour, at a time that suits it. The person turns them off where Android has all notifications, and then the server is
 * asked only what the queue plays next, to download it. All of this but `Page` is on the main thread.
 */
object AuralisNews {
    private const val JOB = 7302
    private const val EVERY_MS = 60 * 60_000L
    private const val CHANNEL = "auralis_news"
    private const val GROUP = "auralis_news"
    /** Of every episode's notification, whose tag is the episode, and of the one that holds them together. */
    private const val EPISODE = 7302
    private const val ALL = 7303
    private const val OPENS = "auralis_opens"

    private class Run(val service: NewsJob, val params: JobParameters)

    private var run: Run? = null

    /** The episode whose notification was tapped, until the page takes it. */
    @Volatile private var opens: String? = null

    /** What the page asks, on a thread of its own. */
    object Page {
        @JavascriptInterface
        fun take(): String? = opens.also { opens = null }
    }

    /** The app runs, whatever for. */
    fun start(context: Context) {
        val channel = NotificationChannel(CHANNEL, "New episodes", NotificationManager.IMPORTANCE_DEFAULT)
        notifications(context).createNotificationChannel(channel)
        val jobs = context.getSystemService(JobScheduler::class.java)
        // asked for again, it would begin its hour anew
        if (jobs.getPendingJob(JOB) != null) return
        val job = JobInfo.Builder(JOB, ComponentName(context, NewsJob::class.java))
            .setPeriodic(EVERY_MS)
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
            // kept when the phone restarts
            .setPersisted(true)
        jobs.schedule(job.build())
    }

    fun begin(service: NewsJob, params: JobParameters): Boolean {
        run = Run(service, params)
        val isStarted = AuralisPlayer.news(isWanted(service))
        if (!isStarted) run = null
        return isStarted
    }

    fun end() {
        run = null
    }

    /** `found` is null when nobody knows what is new. */
    fun hear(context: Context, found: JSONObject?) {
        if (found != null) show(context, found)
        val ended = run ?: return
        run = null
        ended.service.jobFinished(ended.params, false)
    }

    /** Whether `intent` is the tap on an episode's notification, which the page is then to open. */
    fun tapped(context: Context, intent: Intent): Boolean {
        val episode = intent.getStringExtra(OPENS) ?: return false
        // or a later look at the same intent would open it again
        intent.removeExtra(OPENS)
        opens = episode
        tidy(context, shown(context) - episode)
        return true
    }

    private fun notifications(context: Context) = context.getSystemService(NotificationManager::class.java)

    private fun isWanted(context: Context): Boolean {
        val all = notifications(context)
        return all.areNotificationsEnabled() &&
            all.getNotificationChannel(CHANNEL)?.importance != NotificationManager.IMPORTANCE_NONE
    }

    /** The episodes whose notifications are up. */
    private fun shown(context: Context): List<String> =
        notifications(context).activeNotifications.filter { it.id == EPISODE }.mapNotNull { it.tag }

    private fun show(context: Context, found: JSONObject) {
        val all = notifications(context)
        val still = found.getJSONArray("still").let { ids -> List(ids.length()) { ids.getString(it) } }
        // begun or played meanwhile, here or elsewhere
        val (kept, over) = shown(context).partition { it in still }
        over.forEach { all.cancel(it, EPISODE) }
        val fresh = found.getJSONArray("fresh").let { list -> List(list.length()) { list.getJSONObject(it) } }
        fresh.forEachIndexed { at, it ->
            // several that come at once sound once
            all.notify(it.getString("id"), EPISODE, notification(context, it, isSilent = at > 0))
        }
        tidy(context, kept + fresh.map { it.getString("id") })
    }

    /** Two or more stand together, which takes a notification for all of them. It goes with the last. */
    private fun tidy(context: Context, shown: List<String>) {
        val all = notifications(context)
        if (shown.isEmpty()) return all.cancel(ALL)
        if (shown.size < 2) return
        val together = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("New episodes")
            .setGroup(GROUP)
            .setGroupSummary(true)
            .setContentIntent(open(context, null))
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .build()
        all.notify(ALL, together)
    }

    private fun notification(context: Context, episode: JSONObject, isSilent: Boolean): Notification {
        val title = episode.getString("title")
        val cover = if (episode.isNull("cover")) null else BitmapFactory.decodeFile(episode.getString("cover"))
        return NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setLargeIcon(cover)
            .setContentTitle(if (episode.isNull("podcast")) "New episode" else episode.getString("podcast"))
            .setContentText(title)
            .setStyle(NotificationCompat.BigTextStyle().bigText(title))
            .setWhen(episode.getLong("at"))
            .setShowWhen(true)
            .setGroup(GROUP)
            .setContentIntent(open(context, episode.getString("id")))
            .setAutoCancel(true)
            .setSilent(isSilent)
            .build()
    }

    private fun open(context: Context, episode: String?): PendingIntent {
        val intent = Intent(context, MainActivity::class.java)
        // what an intent carries does not tell it from another, its action does
        if (episode != null) intent.setAction("$OPENS $episode").putExtra(OPENS, episode)
        return PendingIntent.getActivity(
            context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
    }
}

/** What Android runs once an hour. */
class NewsJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean = AuralisNews.begin(this, params)

    override fun onStopJob(params: JobParameters): Boolean {
        AuralisNews.end()
        return false
    }
}
