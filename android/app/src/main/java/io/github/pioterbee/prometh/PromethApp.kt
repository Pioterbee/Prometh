package io.github.pioterbee.prometh

import android.app.Application
import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.pioterbee.prometh.core.Event
import io.github.pioterbee.prometh.core.NetListener
import io.github.pioterbee.prometh.core.Network
import io.github.pioterbee.prometh.core.NetworkPhase
import io.github.pioterbee.prometh.core.NetworkStatus
import io.github.pioterbee.prometh.core.NearbyPeer
import io.github.pioterbee.prometh.core.PromethCore
import io.github.pioterbee.prometh.core.Route
import io.github.pioterbee.prometh.core.setLanguage
import java.io.File

/** Adres używany, dopóki usługa Tor nie poda własnego adresu `.onion`. */
const val PENDING_ONION = "oczekuje-na-tor.onion"

class PromethApp : Application() {

    /** Rdzeń albo błąd jego otwarcia (np. utracony klucz Keystore). */
    @Volatile
    var core: PromethCore? = null
        private set
    var startupError: Throwable? = null
        private set
    @Volatile
    var network: Network? = null
        private set

    /** Ostatni stan sieci (poza Compose — dla zadania w tle). */
    @Volatile
    var phase: NetworkPhase? = null
        private set

    private val main = Handler(Looper.getMainLooper())

    private val dbFile get() = File(noBackupFilesDir, "prometh.db")
    private val torStateDir get() = File(noBackupFilesDir, "tor/state")
    private val torCacheDir get() = File(cacheDir, "tor")

    override fun onCreate() {
        super.onCreate()
        instance = this
        CrashLog.install(this)
        // Komunikaty systemowe w rozmowach w języku telefonu (TS-10).
        setLanguage(currentLanguageTag())
        main.postDelayed({ CrashLog.startupSurvived(this) }, 60_000)
        Notifications.createChannels(this)
        // Odszyfrowane podglądy plików z poprzedniego uruchomienia — usuwamy.
        Attachments.clearCache(this)
        openCore()
        // Stałe połączenie albo okresowe (tryb oszczędzania baterii, US-4.4).
        PowerMode.init(this)
    }

    /** Zmiana języka telefonu (albo języka aplikacji w Androidzie 13+). */
    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        setLanguage(currentLanguageTag())
        Notifications.createChannels(this)
        AppState.changed()
    }

    private fun openCore() {
        CrashLog.step(this, "otwieranie zaszyfrowanej bazy")
        try {
            val key = DbKeyStore.getOrCreate(this)
            core = PromethCore.open(dbFile.absolutePath, key)
            key.fill(0)
            startupError = null
        } catch (t: Throwable) {
            startupError = t
        }
    }

    /** Uruchamia Tor, jeśli jeszcze nie działa. */
    @Synchronized
    fun ensureNetwork() {
        val c = core ?: return
        if (network != null) return
        CrashLog.step(this, "uruchamianie sieci Tor")
        try {
            torStateDir.mkdirs()
            torCacheDir.mkdirs()
            network = Network.start(c, torStateDir.absolutePath, torCacheDir.absolutePath, listener)
        } catch (t: Throwable) {
            main.post { AppState.netError = t.message }
        }
    }

    @Synchronized
    private fun stopNetwork() {
        LocalTransport.stop()
        network?.let {
            it.stop()
            it.close()
        }
        network = null
        phase = null
        main.post { AppState.net = null }
        // Chwila na zamknięcie plików przez Tora.
        Thread.sleep(500)
    }

    /** Tryb oszczędny: rozłącz Tora teraz (wywoływać poza wątkiem UI). */
    fun stopNetworkNow() = stopNetwork()

    /** Tryb oszczędny: rozłącz Tora za minutę, jeśli aplikacja nadal jest w tle. */
    fun stopNetworkLater() {
        main.removeCallbacks(stopIfIdle)
        main.postDelayed(stopIfIdle, 60_000)
    }

    private val stopIfIdle = Runnable {
        if (!AppState.inForeground && PowerMode.isSaver(this)) Thread { stopNetwork() }.start()
    }

    /** Wyślij kolejkę od razu (np. po napisaniu wiadomości). */
    fun flush() {
        network?.flush()
    }

    /** Tworzy zaszyfrowaną kopię zapasową (US-6.3). Wywoływać poza wątkiem UI. */
    fun exportBackup(password: String): ByteArray =
        (core ?: error("Brak rdzenia")).exportBackup(password, torStateDir.absolutePath, System.currentTimeMillis())

    /**
     * Przywraca konto z kopii (US-6.4), zastępując bieżące (puste) konto.
     * Najpierw przywraca do plików tymczasowych — przy złym haśle nic się nie zmienia.
     * Wywoływać poza wątkiem UI (Argon2 + zapis bazy).
     */
    @Synchronized
    fun restoreBackup(backup: ByteArray, password: String) {
        val tmpDb = File(noBackupFilesDir, "prometh-restore.db")
        val tmpTor = File(noBackupFilesDir, "tor-restore")
        deleteDb(tmpDb)
        tmpTor.deleteRecursively()
        val key = DbKeyStore.getOrCreate(this)
        try {
            PromethCore.restore(
                tmpDb.absolutePath, key, backup, password, tmpTor.absolutePath, System.currentTimeMillis(),
            ).close()
        } catch (t: Throwable) {
            deleteDb(tmpDb)
            tmpTor.deleteRecursively()
            key.fill(0)
            throw t
        }
        key.fill(0)

        // Kopia poprawna — podmieniamy konto.
        stopNetwork()
        core?.close()
        core = null
        deleteDb(dbFile)
        for (suffix in listOf("", "-wal", "-shm")) {
            File(tmpDb.path + suffix).takeIf { it.exists() }?.renameTo(File(dbFile.path + suffix))
        }
        torStateDir.deleteRecursively()
        torStateDir.parentFile?.mkdirs()
        if (tmpTor.exists()) tmpTor.renameTo(torStateDir)
        openCore()
        ensureNetwork()
        main.post { AppState.changed() }
    }

    /** Usuwa tożsamość, rozmowy i klucze z tego telefonu (US-7.4). */
    @Synchronized
    fun wipeEverything() {
        stopNetwork()
        core?.close()
        core = null
        deleteDb(dbFile)
        File(noBackupFilesDir, "tor").deleteRecursively()
        torCacheDir.deleteRecursively()
        DbKeyStore.destroy(this)
        Attachments.clearCache(this)
        Prefs.clear(this)
        AppLock.clear(this)
        androidx.core.app.NotificationManagerCompat.from(this).cancelAll()
        // Nowe, puste konto — aplikacja wraca do ekranu powitalnego.
        openCore()
        ensureNetwork()
        main.post {
            AppState.net = null
            AppState.changed()
        }
    }

    private fun deleteDb(f: File) {
        for (suffix in listOf("", "-wal", "-shm", "-journal")) File(f.path + suffix).delete()
    }

    private val listener = object : NetListener {
        @Volatile
        private var lastProgressRefresh = 0L

        override fun onEvent(event: Event) {
            // Fragmenty plików przychodzą setkami — odświeżamy ekran najwyżej 3 razy na sekundę.
            if (event is Event.FileProgress) {
                val t = System.currentTimeMillis()
                if (t - lastProgressRefresh < 300) return
                lastProgressRefresh = t
            }
            main.post {
                AppState.changed()
                notifyAbout(event)
            }
        }

        override fun onMailbox() {
            main.post { AppState.changed() }
        }

        override fun onNearby(peers: List<NearbyPeer>) {
            LocalTransport.linked = peers.map { it.contactId }.toSet()
            main.post {
                AppState.nearby = peers.associate { it.contactId to it.route }
                AppState.changed()
            }
        }

        override fun onStatus(status: NetworkStatus) {
            phase = status.phase
            CrashLog.step(this@PromethApp, "sieć Tor: ${status.phase} ${status.bootstrapPercent.toInt()}%")
            main.post {
                AppState.net = status
                if (status.phase == NetworkPhase.ONLINE || status.onion != null) AppState.changed()
            }
        }
    }

    private fun notifyAbout(event: Event) {
        val c = core ?: return
        when (event) {
            is Event.MessageReceived -> {
                if (AppState.openChatId == event.contactId && AppState.inForeground) return
                val contact = runCatching { c.contact(event.contactId) }.getOrNull() ?: return
                val m = runCatching {
                    c.messages(event.contactId).lastOrNull { it.id == event.messageId }
                }.getOrNull() ?: return
                val att = m.attachment
                val text = when {
                    att == null -> m.text
                    m.text.isBlank() -> Attachments.label(att)
                    else -> Attachments.label(att) + ": " + m.text
                }
                Notifications.message(this, event.contactId, contact.displayName, text)
            }
            is Event.ContactChangedDevice -> {
                val contact = runCatching { c.contact(event.contactId) }.getOrNull() ?: return
                Notifications.message(
                    this,
                    event.contactId,
                    contact.displayName,
                    tr(R.string.notif_changed_device, contact.name),
                )
            }
            is Event.GroupMessageReceived -> {
                if (AppState.openGroupId == event.groupId && AppState.inForeground) return
                val group = runCatching { c.group(event.groupId) }.getOrNull() ?: return
                val m = runCatching {
                    c.groupMessages(event.groupId).lastOrNull { it.id == event.messageId }
                }.getOrNull() ?: return
                val sender = runCatching { c.contact(event.contactId).displayName }.getOrDefault("?")
                Notifications.group(this, event.groupId, group.name, "$sender: ${m.text}")
            }
            is Event.GroupChanged -> {
                // Powiadamiamy tylko o nowej grupie — o innych zmianach mówi historia czatu.
                val group = runCatching { c.group(event.groupId) }.getOrNull() ?: return
                val msgs = runCatching { c.groupMessages(event.groupId) }.getOrDefault(emptyList())
                if (msgs.size == 1 && msgs[0].system && !msgs[0].outgoing) {
                    Notifications.group(this, event.groupId, group.name, msgs[0].text)
                }
            }
            is Event.ContactRequest -> {
                val contact = runCatching { c.contact(event.contactId) }.getOrNull() ?: return
                Notifications.message(
                    this,
                    event.contactId,
                    tr(R.string.contact_request),
                    tr(R.string.notif_contact_request, contact.name),
                )
            }
            else -> Unit
        }
    }

    companion object {
        lateinit var instance: PromethApp
            private set
    }
}

/**
 * Stan współdzielony przez ekrany. [revision] rośnie przy każdej zmianie danych,
 * a ekrany przeładowują dane, gdy się zmieni.
 */
object AppState {
    var revision by mutableIntStateOf(0)
        private set

    /** Ostatni status sieci Tor. */
    var net by mutableStateOf<NetworkStatus?>(null)

    /** Błąd uruchomienia sieci (rzadkie). */
    var netError by mutableStateOf<String?>(null)

    /** Otwarta rozmowa — bez powiadomień o jej wiadomościach. */
    var openChatId by mutableStateOf<Long?>(null)

    /** Czy aplikacja jest na ekranie. */
    var inForeground by mutableStateOf(false)

    /** Ochrona ekranu: bez zrzutów i podglądu w ostatnich aplikacjach (US-7.5). */
    var secureScreen by mutableStateOf(false)

    /** Czy pokazać ekran blokady (US-1.3). */
    var locked by mutableStateOf(false)

    /** Od kiedy aplikacja jest w tle (null = jeszcze nie była — zimny start). */
    var backgroundSince: Long? = null

    /** Rozmowa do otwarcia po dotknięciu powiadomienia. */
    var pendingChatId by mutableStateOf<Long?>(null)

    /** Otwarty czat grupowy — bez powiadomień o jego wiadomościach. */
    var openGroupId by mutableStateOf<String?>(null)

    /** Grupa do otwarcia po dotknięciu powiadomienia. */
    var pendingGroupId by mutableStateOf<String?>(null)

    /** Kontakty połączone teraz bezpośrednio (US-5.2): id → droga. */
    var nearby by mutableStateOf<Map<Long, Route>>(emptyMap())

    /** Wizytówki osób w pobliżu na ekranie „Dodaj osobę w pobliżu” (US-2.5). */
    val nearbyCards = androidx.compose.runtime.mutableStateListOf<String>()

    fun changed() {
        revision++
    }
}

object Prefs {
    private const val NAME = "prometh_prefs"
    private const val ONBOARDING_DONE = "onboarding_done"
    private const val ASKED_NOTIFICATIONS = "asked_notifications"

    private fun prefs(context: Context) = context.getSharedPreferences(NAME, Context.MODE_PRIVATE)

    /** Ustawienia dla innych części aplikacji (np. [AiShield]). */
    fun raw(context: Context) = prefs(context)

    fun onboardingDone(context: Context): Boolean = prefs(context).getBoolean(ONBOARDING_DONE, false)

    fun setOnboardingDone(context: Context, done: Boolean) {
        prefs(context).edit().putBoolean(ONBOARDING_DONE, done).apply()
    }

    fun askedNotifications(context: Context): Boolean = prefs(context).getBoolean(ASKED_NOTIFICATIONS, false)

    fun setAskedNotifications(context: Context) {
        prefs(context).edit().putBoolean(ASKED_NOTIFICATIONS, true).apply()
    }

    // Domyślnie włączona: zrzuty, nagrywanie i podgląd ekranu przez asystentów AI
    // nie widzą rozmów (etap 19). Można wyłączyć w ustawieniach.
    fun secureScreen(context: Context): Boolean = prefs(context).getBoolean("secure_screen", true)

    fun setSecureScreen(context: Context, on: Boolean) {
        prefs(context).edit().putBoolean("secure_screen", on).apply()
    }

    /** Tryb oszczędzania baterii włączony ręcznie (US-4.4). */
    fun batterySaver(context: Context): Boolean = prefs(context).getBoolean("battery_saver", false)

    fun setBatterySaver(context: Context, on: Boolean) {
        prefs(context).edit().putBoolean("battery_saver", on).apply()
    }

    /** Tryb oszczędny także wtedy, gdy system oszczędza energię — domyślnie tak. */
    fun followSystemSaver(context: Context): Boolean = prefs(context).getBoolean("follow_system_saver", true)

    fun setFollowSystemSaver(context: Context, on: Boolean) {
        prefs(context).edit().putBoolean("follow_system_saver", on).apply()
    }

    /** Łączność w pobliżu (Bluetooth, Wi-Fi) — domyślnie włączona. */
    fun nearbyEnabled(context: Context): Boolean = prefs(context).getBoolean("nearby", true)

    fun setNearbyEnabled(context: Context, on: Boolean) {
        prefs(context).edit().putBoolean("nearby", on).apply()
    }

    fun clear(context: Context) {
        prefs(context).edit().clear().apply()
    }
}
