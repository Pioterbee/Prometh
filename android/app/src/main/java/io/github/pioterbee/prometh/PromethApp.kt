package io.github.pioterbee.prometh

import android.app.Application
import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import io.github.pioterbee.prometh.core.PromethCore
import java.io.File

/** Adres używany, dopóki aplikacja nie ma własnej usługi Tor (etap 3). */
const val PENDING_ONION = "oczekuje-na-tor.onion"

class PromethApp : Application() {

    /** Rdzeń albo błąd jego otwarcia (np. utracony klucz Keystore). */
    var core: PromethCore? = null
        private set
    var startupError: Throwable? = null
        private set

    override fun onCreate() {
        super.onCreate()
        instance = this
        try {
            val key = DbKeyStore.getOrCreate(this)
            val dbFile = File(noBackupFilesDir, "prometh.db")
            core = PromethCore.open(dbFile.absolutePath, key)
            key.fill(0)
        } catch (t: Throwable) {
            startupError = t
        }
    }

    companion object {
        lateinit var instance: PromethApp
            private set
    }
}

/**
 * Prosty licznik zmian: każda operacja zmieniająca dane go zwiększa,
 * a ekrany przeładowują dane, gdy się zmieni.
 */
object AppState {
    var revision by mutableIntStateOf(0)
        private set

    fun changed() {
        revision++
    }
}

object Prefs {
    private const val NAME = "prometh_prefs"
    private const val ONBOARDING_DONE = "onboarding_done"

    fun onboardingDone(context: Context): Boolean =
        context.getSharedPreferences(NAME, Context.MODE_PRIVATE).getBoolean(ONBOARDING_DONE, false)

    fun setOnboardingDone(context: Context, done: Boolean) {
        context.getSharedPreferences(NAME, Context.MODE_PRIVATE)
            .edit().putBoolean(ONBOARDING_DONE, done).apply()
    }
}
