package io.github.pioterbee.prometh.ui

import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.background
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.PENDING_ONION

private data class Page(val title: String, val body: String)

private val pages = listOf(
    Page(
        tr(R.string.onb_no_server),
        tr(R.string.onb_no_server_text),
    ),
    Page(
        tr(R.string.onb_e2e),
        tr(R.string.onb_e2e_text),
    ),
    Page(
        tr(R.string.onb_contacts),
        tr(R.string.onb_contacts_text),
    ),
    Page(
        tr(R.string.onb_history),
        tr(R.string.onb_history_text),
    ),
)

/** Wprowadzenie dla nowego użytkownika (US-1.4). */
@Composable
fun OnboardingScreen(onFinish: () -> Unit) {
    var index by remember { mutableIntStateOf(0) }
    val page = pages[index]
    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.safeDrawingPadding().padding(32.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                TextButton(onClick = onFinish) { Text(tr(R.string.skip)) }
            }
            Spacer(Modifier.weight(1f))
            Text(
                page.title,
                style = MaterialTheme.typography.headlineMedium,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(16.dp))
            Text(
                page.body,
                style = MaterialTheme.typography.bodyLarge,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.weight(1f))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                pages.indices.forEach { i ->
                    Box(
                        Modifier.size(8.dp).clip(CircleShape).background(
                            if (i == index) MaterialTheme.colorScheme.primary
                            else MaterialTheme.colorScheme.outlineVariant,
                        ),
                    )
                }
            }
            Spacer(Modifier.height(24.dp))
            Button(
                onClick = { if (index < pages.lastIndex) index++ else onFinish() },
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(if (index < pages.lastIndex) tr(R.string.next) else tr(R.string.get_started))
            }
        }
    }
}

/** Ustawienie nazwy przy pierwszym uruchomieniu (US-1.1, US-1.2). */
@Composable
fun ProfileSetupScreen(onRestore: () -> Unit) {
    var name by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    val trimmed = name.trim()
    val valid = trimmed.isNotEmpty() && trimmed.length <= 40

    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.safeDrawingPadding().padding(32.dp),
            verticalArrangement = Arrangement.Center,
        ) {
            Text(tr(R.string.your_name_q), style = MaterialTheme.typography.headlineMedium)
            Spacer(Modifier.height(8.dp))
            Text(
                tr(R.string.your_name_info),
                style = MaterialTheme.typography.bodyMedium,
            )
            Spacer(Modifier.height(24.dp))
            OutlinedTextField(
                value = name,
                onValueChange = { if (it.length <= 40) name = it },
                label = { Text(tr(R.string.name)) },
                singleLine = true,
                supportingText = { Text(error ?: "${trimmed.length}/40") },
                isError = error != null,
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.Words,
                    imeAction = ImeAction.Done,
                ),
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(16.dp))
            Button(
                enabled = valid,
                onClick = {
                    mutate { core.setProfile(trimmed, core.profile().onion.ifEmpty { PENDING_ONION }) }
                        .onFailure { error = it.userMessage() }
                },
                modifier = Modifier.fillMaxWidth(),
            ) { Text(tr(R.string.next)) }
            Spacer(Modifier.height(24.dp))
            TextButton(onClick = onRestore, modifier = Modifier.fillMaxWidth()) {
                Text(tr(R.string.have_backup))
            }
            // Drugie urządzenie (stary telefon, tablet) jako skrzynka offline (US-9.1).
            TextButton(
                onClick = {
                    mutate {
                        core.setMailboxMode(true)
                        core.setProfile(tr(R.string.mailbox_name), core.profile().onion.ifEmpty { PENDING_ONION })
                    }.onFailure { error = it.userMessage() }
                },
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(tr(R.string.use_as_mailbox))
            }
        }
    }
}
