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

private const val CHANNEL = "running"
private const val HOLD = 60 * 60 * 1000L

class Keep : Service() {
    private var awake: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?) = null

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        if (intent?.action == "stop") {
            App.halt()
            stopSelf()
            return START_NOT_STICKY
        }
        val note = note(intent?.getBooleanExtra("asking", false) == true)
        if (Build.VERSION.SDK_INT >= 34) startForeground(1, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE) else startForeground(1, note)
        val lock = awake ?: getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "gray:turn")
            .apply { setReferenceCounted(false) }.also { awake = it }
        lock.acquire(HOLD)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        awake?.release()
        super.onDestroy()
    }

    private fun note(asking: Boolean): Notification {
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel(CHANNEL, "Gray at work", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, packageManager.getLaunchIntentForPackage(packageName), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, Keep::class.java).setAction("stop"), PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, CHANNEL).setSmallIcon(resources.getIdentifier("notify", "drawable", packageName))
            .setContentTitle(if (asking) "Gray needs an answer" else "Gray is working on this phone")
            .setContentIntent(open).setOngoing(true).setOnlyAlertOnce(true)
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .apply { if (Build.VERSION.SDK_INT >= 31) setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE) }
            .build()
    }

    companion object {
        fun show(from: Context, asking: Boolean) {
            from.startForegroundService(Intent(from, Keep::class.java).putExtra("asking", asking))
        }

        fun hide(from: Context) {
            from.stopService(Intent(from, Keep::class.java))
        }
    }
}
