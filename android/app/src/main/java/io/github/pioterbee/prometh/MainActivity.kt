package io.github.pioterbee.prometh

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.mutableStateOf
import io.github.pioterbee.prometh.ui.PromethRoot
import io.github.pioterbee.prometh.ui.PromethTheme

class MainActivity : ComponentActivity() {

    /** Link zaproszenia, z którym otwarto aplikację (prometh://dodaj#...). */
    private val pendingInvite = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        handle(intent)
        if (PromethApp.instance.core != null) NetworkService.start(this)
        setContent {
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
        AppState.inForeground = true
        PromethApp.instance.flush()
    }

    override fun onStop() {
        AppState.inForeground = false
        super.onStop()
    }

    private fun handle(intent: Intent?) {
        if (intent == null) return
        if (intent.action == Intent.ACTION_VIEW) {
            intent.dataString?.takeIf { it.startsWith("prometh://dodaj") }?.let { pendingInvite.value = it }
        }
        val contactId = intent.getLongExtra(Notifications.EXTRA_CONTACT_ID, -1)
        if (contactId >= 0) AppState.pendingChatId = contactId
    }
}
