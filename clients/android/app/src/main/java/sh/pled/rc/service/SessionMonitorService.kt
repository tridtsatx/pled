package sh.pled.rc.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import sh.pled.rc.MainActivity
import sh.pled.rc.R
import sh.pled.rc.data.ConnectionBadgeKind
import sh.pled.rc.data.ConnectionUiState

/**
 * In-process tracker so [SessionMonitorService] knows whether the app UI is visible and
 * avoids posting redundant alerts while the user is already looking at the chat.
 */
object AppForegroundTracker {
    private val _isForeground = MutableStateFlow(false)
    val isForeground: StateFlow<Boolean> = _isForeground.asStateFlow()

    fun setForeground(foreground: Boolean) {
        _isForeground.value = foreground
    }
}

/**
 * Non-exported foreground service showing a privacy-safe ongoing connection notification
 * (`VISIBILITY_SECRET`) and lock-screen-safe alerts when permissions or questions arrive while
 * the app is backgrounded.
 */
class SessionMonitorService : Service() {

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureChannels()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_ALERT_PERMISSION -> {
                if (!AppForegroundTracker.isForeground.value) {
                    val count = intent.getIntExtra(EXTRA_COUNT, 1)
                    postActionAlert(
                        notificationId = NOTIF_ID_PERMISSION,
                        title = "Approval required",
                        body = if (count > 1) "$count pending requests waiting in Pled RC." else "A remote host is waiting for approval.",
                    )
                }
            }
            ACTION_ALERT_QUESTION -> {
                if (!AppForegroundTracker.isForeground.value) {
                    val count = intent.getIntExtra(EXTRA_COUNT, 1)
                    postActionAlert(
                        notificationId = NOTIF_ID_QUESTION,
                        title = "Input requested",
                        body = if (count > 1) "$count questions waiting in Pled RC." else "A remote host has a question.",
                    )
                }
            }
            ACTION_UPDATE_STATUS, null -> {
                val label = intent?.getStringExtra(EXTRA_STATUS_TEXT) ?: "Monitoring remote session"
                val notification = buildStatusNotification(label)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    ServiceCompat.startForeground(
                        this,
                        NOTIF_ID_STATUS,
                        notification,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
                    )
                } else {
                    startForeground(NOTIF_ID_STATUS, notification)
                }
            }
        }
        return START_NOT_STICKY
    }

    private fun buildStatusNotification(publicStatus: String): Notification {
        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_STATUS)
            .setSmallIcon(android.R.drawable.stat_notify_sync_noanim)
            .setContentTitle("Pled RC")
            .setContentText(publicStatus)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setVisibility(NotificationCompat.VISIBILITY_SECRET)
            .setContentIntent(openIntent)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .build()
    }

    private fun postActionAlert(notificationId: Int, title: String, body: String) {
        val openIntent = PendingIntent.getActivity(
            this,
            notificationId,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(this, CHANNEL_ALERTS)
            .setSmallIcon(android.R.drawable.stat_sys_warning)
            .setContentTitle(title)
            .setContentText(body)
            .setAutoCancel(true)
            .setVisibility(NotificationCompat.VISIBILITY_SECRET)
            .setContentIntent(openIntent)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .build()
        val manager = getSystemService(NotificationManager::class.java)
        manager?.notify(notificationId, notification)
    }

    private fun ensureChannels() {
        val manager = getSystemService(NotificationManager::class.java) ?: return
        val statusChannel = NotificationChannel(
            CHANNEL_STATUS,
            getString(R.string.notif_channel_status_name),
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = getString(R.string.notif_channel_status_desc)
            lockscreenVisibility = Notification.VISIBILITY_SECRET
            setShowBadge(false)
        }
        val alertsChannel = NotificationChannel(
            CHANNEL_ALERTS,
            getString(R.string.notif_channel_alerts_name),
            NotificationManager.IMPORTANCE_HIGH,
        ).apply {
            description = getString(R.string.notif_channel_alerts_desc)
            lockscreenVisibility = Notification.VISIBILITY_SECRET
        }
        manager.createNotificationChannel(statusChannel)
        manager.createNotificationChannel(alertsChannel)
    }

    companion object {
        private const val CHANNEL_STATUS = "pled_rc_status"
        private const val CHANNEL_ALERTS = "pled_rc_alerts"
        private const val NOTIF_ID_STATUS = 1001
        private const val NOTIF_ID_PERMISSION = 1002
        private const val NOTIF_ID_QUESTION = 1003

        const val ACTION_UPDATE_STATUS = "sh.pled.rc.action.UPDATE_STATUS"
        const val ACTION_STOP = "sh.pled.rc.action.STOP"
        const val ACTION_ALERT_PERMISSION = "sh.pled.rc.action.ALERT_PERMISSION"
        const val ACTION_ALERT_QUESTION = "sh.pled.rc.action.ALERT_QUESTION"
        const val EXTRA_STATUS_TEXT = "status_text"
        const val EXTRA_COUNT = "count"

        fun syncConnection(context: Context, state: ConnectionUiState) {
            when (state.kind) {
                ConnectionBadgeKind.CONNECTED,
                ConnectionBadgeKind.CONNECTING,
                ConnectionBadgeKind.RECONNECTING,
                -> {
                    // Never include hostnames, paths, or prompts in lock-screen-visible strings.
                    val text = when (state.kind) {
                        ConnectionBadgeKind.CONNECTED -> "Connected to remote host"
                        ConnectionBadgeKind.CONNECTING -> "Connecting to remote host…"
                        ConnectionBadgeKind.RECONNECTING -> "Reconnecting to remote host…"
                        ConnectionBadgeKind.DISCONNECTED -> "Disconnected"
                    }
                    val intent = Intent(context, SessionMonitorService::class.java).apply {
                        action = ACTION_UPDATE_STATUS
                        putExtra(EXTRA_STATUS_TEXT, text)
                    }
                    try {
                        context.startForegroundService(intent)
                    } catch (_: IllegalStateException) {
                        // Android 12+ background start restrictions: ignore cleanly.
                    }
                }
                ConnectionBadgeKind.DISCONNECTED -> {
                    val intent = Intent(context, SessionMonitorService::class.java).apply {
                        action = ACTION_STOP
                    }
                    try {
                        context.stopService(intent)
                    } catch (_: Throwable) {
                    }
                }
            }
        }

        fun notifyPermission(context: Context, count: Int) {
            val intent = Intent(context, SessionMonitorService::class.java).apply {
                action = ACTION_ALERT_PERMISSION
                putExtra(EXTRA_COUNT, count)
            }
            try {
                context.startService(intent)
            } catch (_: IllegalStateException) {
            }
        }

        fun notifyQuestion(context: Context, count: Int) {
            val intent = Intent(context, SessionMonitorService::class.java).apply {
                action = ACTION_ALERT_QUESTION
                putExtra(EXTRA_COUNT, count)
            }
            try {
                context.startService(intent)
            } catch (_: IllegalStateException) {
            }
        }
    }
}
