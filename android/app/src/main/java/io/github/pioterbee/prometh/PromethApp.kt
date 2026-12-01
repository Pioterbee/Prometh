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
import io.github.pioterbee.prometh.core.PromethCore
import java.io.File

/** Adres używany, dopóki usługa Tor nie poda własnego adresu `.onion`. */
const val PENDING_ONION = "oczekuje-na-tor.onion"

class PromethApp : Application() {

    /** Rdzeń albo błąd jego otwarcia (np. utracony klucz Keystore). */
    var core: PromethCore? = null
        private set
    var startupError: Throwable? = null
        private set
    var network: Network? = null
        private set

    private val main = Handler(Looper.getMainLooper())

    override fun onCreate() {
        super.onCreate()
        instance = this
        Notifications.createChannels(this)
        try {
            val key = DbKeyStore.getOrCreate(this)
            val dbFile = File(noBackupFilesDir, "prometh.db")
            core = PromethCore.open(dbFile.absolutePath, key)
            key.fill(0)
        } catch (t: Throwable) {
            startupError = t
            return
        }
        ensureNetwork()
    }

    /** Uruchamia Tor, jeśli jeszcze nie działa. */
    @Synchronized
    fun ensureNetwork() {
        val c = core ?: return
        if (network != null) return
        try {
            val stateDir = File(noBackupFilesDir, "tor/state").apply { mkdirs() }
            val cacheDir = File(cacheDir, "tor").apply { mkdirs() }
            network = Network.start(c, stateDir.absolutePath, cacheDir.absolutePath, listener)
        } catch (t: Throwable) {
            main.post { AppState.netError = t.message }
        }
    }

    /** Wyślij kolejkę od razu (np. po napisaniu wiadomości). */
    fun flush() {
        network?.flush()
    }

    private val listener = object : NetListener {
        override fun onEvent(event: Event) {
            main.post {
                AppState.changed()
                notifyAbout(event)
            }
        }

        override fun onStatus(status: NetworkStatus) {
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
                val text = runCatching {
                    c.messages(event.contactId).lastOrNull { it.id == event.messageId }?.text
                }.getOrNull() ?: return
                Notifications.message(this, event.contactId, contact.displayName, text)
            }
            is Event.ContactRequest -> {
                val contact = runCatching { c.contact(event.contactId) }.getOrNull() ?: return
                Notifications.message(
                    this,
                    event.contactId,
                    "Prośba o kontakt",
                    "${contact.name} chce dodać Cię do kontaktów",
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

    /** Rozmowa do otwarcia po dotknięciu powiadomienia. */
    var pendingChatId by mutableStateOf<Long?>(null)

    fun changed() {
        revision++
    }
}

object Prefs {
    private const val NAME = "prometh_prefs"
    private const val ONBOARDING_DONE = "onboarding_done"
    private const val ASKED_NOTIFICATIONS = "asked_notifications"

    private fun prefs(context: Context) = context.getSharedPreferences(NAME, Context.MODE_PRIVATE)

    fun onboardingDone(context: Context): Boolean = prefs(context).getBoolean(ONBOARDING_DONE, false)

    fun setOnboardingDone(context: Context, done: Boolean) {
        prefs(context).edit().putBoolean(ONBOARDING_DONE, done).apply()
    }

    fun askedNotifications(context: Context): Boolean = prefs(context).getBoolean(ASKED_NOTIFICATIONS, false)

    fun setAskedNotifications(context: Context) {
        prefs(context).edit().putBoolean(ASKED_NOTIFICATIONS, true).apply()
    }
}
