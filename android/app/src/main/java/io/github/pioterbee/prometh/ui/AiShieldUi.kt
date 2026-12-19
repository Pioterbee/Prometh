package io.github.pioterbee.prometh.ui

import android.content.Intent
import android.provider.Settings
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AiShield
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr

/**
 * Klawiatura w trybie incognito w każdym polu tekstowym: prosi klawiaturę,
 * żeby nie uczyła się wpisywanego tekstu (IME_FLAG_NO_PERSONALIZED_LEARNING).
 * Klawiatury Gboard, Samsung i SwiftKey honorują tę prośbę.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
fun IncognitoKeyboard(content: @Composable () -> Unit) {
    InterceptPlatformTextInput(
        interceptor = { request, nextHandler ->
            val incognito = object : PlatformTextInputMethodRequest {
                override fun createInputConnection(outAttributes: EditorInfo): InputConnection {
                    val connection = request.createInputConnection(outAttributes)
                    outAttributes.imeOptions =
                        outAttributes.imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
                    return connection
                }
            }
            nextHandler.startInputMethod(incognito)
        },
        content = content,
    )
}

/** Ustawienia „Ochrona przed AI” (etap 19). */
@Composable
fun AiShieldSettings() {
    val context = LocalContext.current
    val revision = AppState.revision
    var mode by remember { mutableStateOf(AiShield.notificationContent(context)) }
    var trustedVersion by remember { mutableStateOf(0) }
    val watchers = remember(revision, trustedVersion) { runCatching { AiShield.watchers(context) }.getOrDefault(emptyList()) }
    val trusted = remember(revision, trustedVersion) { AiShield.trusted(context) }

    Text(
        tr(R.string.ai_shield_title),
        style = MaterialTheme.typography.titleMedium,
        modifier = Modifier.semantics { heading() },
    )
    Text(tr(R.string.ai_shield_info), style = MaterialTheme.typography.bodySmall)

    Text(tr(R.string.notif_content_title), style = MaterialTheme.typography.bodyMedium)
    val options = listOf(
        AiShield.NotificationContent.FULL to R.string.notif_content_full,
        AiShield.NotificationContent.SENDER to R.string.notif_content_sender,
        AiShield.NotificationContent.NONE to R.string.notif_content_none,
    )
    for ((value, label) in options) {
        Row(
            Modifier.fillMaxWidth().selectable(
                selected = mode == value,
                role = Role.RadioButton,
                onClick = {
                    mode = value
                    AiShield.setNotificationContent(context, value)
                },
            ),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            RadioButton(selected = mode == value, onClick = null)
            Text(tr(label), modifier = Modifier.padding(start = 8.dp))
        }
    }
    if (mode == AiShield.NotificationContent.FULL) {
        Text(
            tr(R.string.notif_content_full_warning),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.error,
        )
    }

    Text(tr(R.string.watchers_title), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(top = 8.dp))
    if (watchers.isEmpty()) {
        Text(tr(R.string.watchers_none), style = MaterialTheme.typography.bodySmall)
    } else {
        Text(tr(R.string.watchers_info), style = MaterialTheme.typography.bodySmall)
        for (w in watchers) {
            Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
                Text(w.label, style = MaterialTheme.typography.bodyMedium)
                Text(
                    tr(if (w.access == AiShield.Access.SCREEN) R.string.watcher_screen else R.string.watcher_notifications) +
                        (if (w.system) tr(R.string.watcher_system_suffix) else ""),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (!w.system && w.key !in trusted) {
                    TextButton(onClick = {
                        AiShield.trust(context, w)
                        trustedVersion++
                    }) { Text(tr(R.string.watcher_trust)) }
                }
            }
        }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
        OutlinedButton(onClick = { openSettings(context, Settings.ACTION_ACCESSIBILITY_SETTINGS) }, modifier = Modifier.weight(1f)) {
            Text(tr(R.string.watchers_open_accessibility))
        }
        OutlinedButton(
            onClick = { openSettings(context, "android.settings.ACTION_NOTIFICATION_LISTENER_SETTINGS") },
            modifier = Modifier.weight(1f),
        ) { Text(tr(R.string.watchers_open_notifications)) }
    }
}

private fun openSettings(context: android.content.Context, action: String) {
    runCatching {
        context.startActivity(Intent(action).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }.onFailure {
        runCatching { context.startActivity(Intent(Settings.ACTION_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }
}

/**
 * Pasek na liście rozmów: program spoza systemu, którego użytkownik jeszcze
 * nie przejrzał, może widzieć ekran albo czytać powiadomienia.
 */
@Composable
fun WatchersBanner(onReview: () -> Unit) {
    val context = LocalContext.current
    val revision = AppState.revision
    val unreviewed = remember(revision) { runCatching { AiShield.unreviewed(context) }.getOrDefault(emptyList()) }
    if (unreviewed.isEmpty()) return
    val names = unreviewed.map { it.label }.distinct().joinToString(", ")
    Text(
        tr(R.string.watchers_banner, names),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onErrorContainer,
        modifier = Modifier.fillMaxWidth()
            .background(MaterialTheme.colorScheme.errorContainer)
            .clickable(onClickLabel = tr(R.string.ai_shield_title), onClick = onReview)
            .padding(16.dp),
    )
}
