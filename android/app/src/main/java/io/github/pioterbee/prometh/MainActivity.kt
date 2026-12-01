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
        pendingInvite.value = inviteFrom(intent)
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
        inviteFrom(intent)?.let { pendingInvite.value = it }
    }

    private fun inviteFrom(intent: Intent?): String? {
        if (intent?.action != Intent.ACTION_VIEW) return null
        return intent.dataString?.takeIf { it.startsWith("prometh://dodaj") }
    }
}
