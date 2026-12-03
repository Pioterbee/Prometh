package io.github.pioterbee.prometh

import android.content.Intent
import android.os.Bundle
import android.view.WindowManager
import androidx.compose.runtime.LaunchedEffect
import androidx.fragment.app.FragmentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.mutableStateOf
import io.github.pioterbee.prometh.ui.PromethRoot
import io.github.pioterbee.prometh.ui.PromethTheme

// FragmentActivity (podklasa ComponentActivity) — wymagana przez okno biometrii.
class MainActivity : FragmentActivity() {

    /** Link zaproszenia, z którym otwarto aplikację (prometh://dodaj#...). */
    private val pendingInvite = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        handle(intent)
        if (PromethApp.instance.core != null) NetworkService.start(this)
        AppState.secureScreen = Prefs.secureScreen(this)
        setContent {
            // Ochrona ekranu (US-7.5): blokuje zrzuty i nagrywanie, a w „ostatnich
            // aplikacjach” system pokazuje pusty ekran zamiast rozmowy.
            LaunchedEffect(AppState.secureScreen) {
                if (AppState.secureScreen) {
                    window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
                } else {
                    window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
                }
            }
            PromethTheme {
                PromethRoot(
                    pendingInvite = pendingInvite.value,
                    onInviteHandled = { pendingInvite.value = null },
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    override fun onStart() {
        super.onStart()
        if (AppLock.of(this).shouldLock(AppState.backgroundSince)) AppState.locked = true
        AppState.inForeground = true
        PromethApp.instance.flush()
        main.removeCallbacks(stopNearby)
        LocalTransport.start(this)
    }

    override fun onStop() {
        AppState.backgroundSince = System.currentTimeMillis()
        AppState.inForeground = false
        // Łączność w pobliżu działa przy otwartej aplikacji (US-5.1) — z minutą zapasu
        // na przełączenie się do innej aplikacji i z powrotem.
        main.postDelayed(stopNearby, 60_000)
        super.onStop()
    }

    private val main = android.os.Handler(android.os.Looper.getMainLooper())
    private val stopNearby = Runnable { if (!AppState.inForeground) LocalTransport.stop() }

    private fun handle(intent: Intent?) {
        if (intent == null) return
        if (intent.action == Intent.ACTION_VIEW) {
            intent.dataString?.takeIf { it.startsWith("prometh://dodaj") }?.let { pendingInvite.value = it }
        }
        val contactId = intent.getLongExtra(Notifications.EXTRA_CONTACT_ID, -1)
        if (contactId >= 0) AppState.pendingChatId = contactId
        intent.getStringExtra(Notifications.EXTRA_GROUP_ID)?.let { AppState.pendingGroupId = it }
    }
}
