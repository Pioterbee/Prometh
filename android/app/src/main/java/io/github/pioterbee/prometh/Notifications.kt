package io.github.pioterbee.prometh

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

/** Kanały i powiadomienia aplikacji. */
object Notifications {
    const val CHANNEL_CONNECTION = "polaczenie"
    const val CHANNEL_MESSAGES = "wiadomosci"
    const val CONNECTION_ID = 1
    const val EXTRA_CONTACT_ID = "contact_id"
    const val EXTRA_GROUP_ID = "group_id"

    fun createChannels(context: Context) {
        val nm = context.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL_CONNECTION, tr(R.string.channel_connection), NotificationManager.IMPORTANCE_MIN).apply {
                description = tr(R.string.channel_connection_desc)
                setShowBadge(false)
            },
        )
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL_MESSAGES, tr(R.string.channel_messages), NotificationManager.IMPORTANCE_HIGH).apply {
                description = tr(R.string.channel_messages_desc)
            },
        )
    }

    private fun openApp(context: Context, contactId: Long?): PendingIntent {
        val intent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
            if (contactId != null) putExtra(EXTRA_CONTACT_ID, contactId)
        }
        return PendingIntent.getActivity(
            context,
            contactId?.toInt() ?: 0,
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }

    fun connection(context: Context, text: String): Notification =
        NotificationCompat.Builder(context, CHANNEL_CONNECTION)
            .setSmallIcon(R.drawable.ic_stat_prometh)
            .setContentTitle("Prometh")
            .setContentText(text)
            .setOngoing(true)
            .setSilent(true)
            .setContentIntent(openApp(context, null))
            .build()

    /** Powiadomienie o wiadomości od kontaktu (US-4.3); co widać — [AiShield.notificationContent]. */
    fun message(context: Context, contactId: Long, rawTitle: String, rawText: String) {
        if (!canNotify(context)) return
        val (title, text) = AiShield.notificationTexts(AiShield.notificationContent(context), rawTitle, rawText)
        val n = NotificationCompat.Builder(context, CHANNEL_MESSAGES)
            .setSmallIcon(R.drawable.ic_stat_prometh)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setAutoCancel(true)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(openApp(context, contactId))
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(lockScreenVersion(context, CHANNEL_MESSAGES))
            .build()
        try {
            NotificationManagerCompat.from(context).notify(1000 + contactId.toInt(), n)
        } catch (_: SecurityException) {
            // Brak zgody na powiadomienia — nic nie robimy.
        }
    }

    /** Na zablokowanym ekranie zawsze tylko „Nowa wiadomość”. */
    private fun lockScreenVersion(context: Context, channel: String): Notification =
        NotificationCompat.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_stat_prometh)
            .setContentTitle("Prometh")
            .setContentText(tr(R.string.notif_new_message))
            .build()

    private fun groupNotificationId(groupId: String) = 100_000 + (groupId.hashCode() and 0xffff)

    /** Powiadomienie o wiadomości w grupie: nazwa grupy, nadawca i treść. */
    fun group(context: Context, groupId: String, rawTitle: String, rawText: String) {
        if (!canNotify(context)) return
        val (title, text) = AiShield.notificationTexts(AiShield.notificationContent(context), rawTitle, rawText)
        val id = groupNotificationId(groupId)
        val intent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
            putExtra(EXTRA_GROUP_ID, groupId)
        }
        val pending = PendingIntent.getActivity(
            context, id, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val n = NotificationCompat.Builder(context, CHANNEL_MESSAGES)
            .setSmallIcon(R.drawable.ic_stat_prometh)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setAutoCancel(true)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(pending)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(lockScreenVersion(context, CHANNEL_MESSAGES))
            .build()
        try {
            NotificationManagerCompat.from(context).notify(id, n)
        } catch (_: SecurityException) {
            // Brak zgody na powiadomienia — nic nie robimy.
        }
    }

    fun cancelForGroup(context: Context, groupId: String) {
        NotificationManagerCompat.from(context).cancel(groupNotificationId(groupId))
    }

    fun cancelForContact(context: Context, contactId: Long) {
        NotificationManagerCompat.from(context).cancel(1000 + contactId.toInt())
    }

    fun canNotify(context: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED
}
