package id.alignment.gray

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.PowerManager
import id.alignment.gray.wire.Local
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private const val ASKS = "asks"
private const val DONE = "done"
private const val NEWS = "news"
private const val WATCHING = "watching"
private const val ALERT = 3
private const val HOLD = 60 * 60 * 1000L

private val notes get() = context.getSystemService(NotificationManager::class.java)

private fun icon(from: Context) = from.resources.getIdentifier("notify", "drawable", from.packageName)

actual object Bell {
    private var ending: Job? = null
    private var stopped = false

    actual fun watch(on: Boolean) {
        ending?.cancel()
        if (!on) {
            ending = App.scope.launch {
                delay(10_000)
                context.stopService(Intent(context, Watch::class.java))
            }
        } else if (!stopped) {
            Local.allow()
            runCatching { context.startForegroundService(Intent(context, Watch::class.java)) }
        }
    }

    fun stop() {
        stopped = true
    }

    actual fun ring(computer: String, chat: String, title: String, text: String, asks: Boolean) {
        val channel = if (asks) NotificationChannel(ASKS, "Needs an answer", NotificationManager.IMPORTANCE_HIGH)
        else NotificationChannel(DONE, "Finished", NotificationManager.IMPORTANCE_DEFAULT)
        post(channel, computer, chat, title, text) { putExtra("chat", chat) }
    }

    fun tell(news: News) =
        post(NotificationChannel(NEWS, "While you were away", NotificationManager.IMPORTANCE_HIGH), news.computer, news.key, news.title, news.text) {}

    private fun post(channel: NotificationChannel, computer: String, chat: String, title: String, text: String, more: Intent.() -> Unit) {
        notes.createNotificationChannel(channel)
        val open = context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?.setAction("chat/$computer/$chat")?.putExtra("computer", computer)?.apply(more) ?: return
        val tap = PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val note = Notification.Builder(context, channel.id).setSmallIcon(icon(context))
            .setContentTitle(title).setContentText(text).setContentIntent(tap).setAutoCancel(true).build()
        notes.notify("$computer/$chat", ALERT, note)
    }

    actual fun hush(computer: String, chat: String) = notes.cancel("$computer/$chat", ALERT)

    actual fun clear() {
        stopped = false
        notes.activeNotifications.filter { it.id == ALERT }.forEach { notes.cancel(it.tag, ALERT) }
    }
}

class Watch : Service() {
    private var awake: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?) = null

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        if (intent?.action == "stop") {
            Bell.stop()
            stopSelf()
            return START_NOT_STICKY
        }
        if (Build.VERSION.SDK_INT >= 34) startForeground(2, note(), ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE) else startForeground(2, note())
        val lock = awake ?: getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "gray:watch")
            .apply { setReferenceCounted(false) }.also { awake = it }
        lock.acquire(HOLD)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        awake?.release()
        super.onDestroy()
    }

    private fun note(): Notification {
        notes.createNotificationChannel(NotificationChannel(WATCHING, "Watching a computer", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, packageManager.getLaunchIntentForPackage(packageName), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 2, Intent(this, Watch::class.java).setAction("stop"), PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, WATCHING).setSmallIcon(icon(this))
            .setContentTitle("Gray is working on your computer").setContentText("You get an alert when a chat needs you or has finished.")
            .setContentIntent(open).setOngoing(true).setOnlyAlertOnce(true)
            .addAction(Notification.Action.Builder(null, "Stop watching", stop).build())
            .build()
    }
}
