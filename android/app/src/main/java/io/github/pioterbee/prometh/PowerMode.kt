package io.github.pioterbee.prometh

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.PowerManager
import androidx.core.content.ContextCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import io.github.pioterbee.prometh.core.NetworkPhase
import io.github.pioterbee.prometh.core.saverIntervalMs
import kotlinx.coroutines.delay
import java.util.concurrent.TimeUnit

/**
 * Tryb pracy (US-4.4).
 *
 * - **Stałe połączenie**: usługa pierwszoplanowa trzyma Tor stale — wiadomości
 *   dochodzą w kilka sekund.
 * - **Oszczędzanie baterii**: gdy aplikacja jest w tle, Tor jest wyłączony,
 *   a co ok. 15 minut [SyncWorker] łączy się na krótko: wysyła kolejkę, daje
 *   znać kontaktom z niedawnych rozmów („jestem w sieci”) i odbiera zaległe
 *   wiadomości. Przy otwartej aplikacji połączenie jest zawsze stałe.
 */
object PowerMode {
    const val WORK_NAME = "prometh-oszczedny"

    /** Czysta reguła (testowana): tryb oszczędny ręcznie albo razem z systemowym. */
    fun saverActive(manual: Boolean, followSystem: Boolean, systemSaver: Boolean): Boolean =
        manual || (followSystem && systemSaver)

    fun systemSaver(context: Context): Boolean =
        context.getSystemService(PowerManager::class.java)?.isPowerSaveMode == true

    fun isSaver(context: Context): Boolean =
        // Skrzynka offline musi być stale osiągalna (US-9.1).
        !isMailboxDevice() && saverActive(
            Prefs.batterySaver(context),
            Prefs.followSystemSaver(context),
            systemSaver(context),
        )

    private fun isMailboxDevice(): Boolean =
        runCatching { PromethApp.instance.core?.isMailbox() == true }.getOrDefault(false)

    /** Szacowane opóźnienie wiadomości w trybie (pokazywane w ustawieniach). */
    fun delayText(saver: Boolean): String = if (saver) {
        val minutes = saverIntervalMs() / 60_000
        tr(R.string.saver_delay, minutes)
    } else {
        tr(R.string.saver_delay_off)
    }

    /** Wywoływane przy starcie aplikacji. */
    fun init(app: PromethApp) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = apply(context)
        }
        ContextCompat.registerReceiver(
            app,
            receiver,
            IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        apply(app)
    }

    /** Ustawia sieć zgodnie z bieżącym trybem i stanem aplikacji. */
    fun apply(context: Context) {
        val app = context.applicationContext as PromethApp
        val wm = WorkManager.getInstance(app)
        if (isSaver(app)) {
            val request = PeriodicWorkRequestBuilder<SyncWorker>(saverIntervalMs(), TimeUnit.MILLISECONDS)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .build()
            wm.enqueueUniquePeriodicWork(WORK_NAME, ExistingPeriodicWorkPolicy.KEEP, request)
            NetworkService.stop(app)
            if (AppState.inForeground) app.ensureNetwork() else app.stopNetworkLater()
        } else {
            wm.cancelUniqueWork(WORK_NAME)
            app.ensureNetwork()
            NetworkService.start(app)
        }
    }
}

/**
 * Krótka sesja w sieci w trybie oszczędnym: połącz, daj znać, odbierz, rozłącz.
 */
class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val app = applicationContext as PromethApp
        val core = app.core ?: return Result.success()
        // Aplikacja otwarta albo tryb stały — sieć działa i bez nas.
        if (AppState.inForeground || !PowerMode.isSaver(app)) return Result.success()

        val start = System.currentTimeMillis()
        app.ensureNetwork()
        // Czekamy na opublikowanie adresu .onion (najwyżej 3 min).
        while (app.phase != NetworkPhase.ONLINE && System.currentTimeMillis() - start < 180_000) {
            delay(2_000)
        }
        if (app.phase == NetworkPhase.ONLINE) {
            runCatching { core.announceAwake(System.currentTimeMillis()) }
            app.flush()
            // Czas na odpowiedzi kontaktów; dłużej, dopóki coś czeka na wysłanie (do 6 min).
            val online = System.currentTimeMillis()
            delay(60_000)
            while (System.currentTimeMillis() - online < 360_000 &&
                runCatching { core.outboxPending() }.getOrDefault(0u) > 0u
            ) {
                app.flush()
                delay(10_000)
            }
        }
        if (!AppState.inForeground && PowerMode.isSaver(app)) app.stopNetworkNow()
        return Result.success()
    }
}
