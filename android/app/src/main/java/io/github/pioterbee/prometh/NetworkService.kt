package io.github.pioterbee.prometh

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat

/**
 * Usługa pierwszoplanowa: utrzymuje proces (a więc usługę .onion) przy życiu,
 * gdy aplikacja jest w tle, żeby kontakty mogły dostarczać wiadomości (US-4.3).
 * Samo połączenie z Torem żyje w [PromethApp].
 */
class NetworkService : Service() {

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
        } else {
            0
        }
        ServiceCompat.startForeground(
            this,
            Notifications.CONNECTION_ID,
            Notifications.connection(this, "Odbieranie wiadomości przez sieć Tor"),
            type,
        )
        PromethApp.instance.ensureNetwork()
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        /** Tryb oszczędzania baterii — bez stałej usługi (US-4.4). */
        fun stop(context: Context) {
            context.stopService(Intent(context, NetworkService::class.java))
        }

        fun start(context: Context) {
            try {
                ContextCompat.startForegroundService(context, Intent(context, NetworkService::class.java))
            } catch (_: Exception) {
                // Np. start z tła zablokowany przez system — sieć i tak działa, póki aplikacja jest otwarta.
            }
        }
    }
}
