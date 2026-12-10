package io.github.pioterbee.prometh.ui

import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.Role
import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.RadioButton
import io.github.pioterbee.prometh.core.ContactState
import io.github.pioterbee.prometh.core.describeDisappearing
import io.github.pioterbee.prometh.core.disappearingOptions

/** Szczegóły kontaktu: weryfikacja numerem bezpieczeństwa, nazwa, blokada, usunięcie. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ContactInfoScreen(nav: Navigator, contactId: Long) {
    val revision = AppState.revision
    val contact = remember(revision) { runCatching { core.contact(contactId) }.getOrNull() }
    if (contact == null) {
        LaunchedEffect(Unit) { nav.stack.removeAll { it is Screen.Chat || it is Screen.ContactInfo } }
        return
    }
    val safety = remember(contactId) { runCatching { core.safetyNumber(contactId) }.getOrDefault("") }
    var localName by remember(contactId) { mutableStateOf(contact.localName ?: "") }
    var confirmDelete by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(if (contact.state == ContactState.GROUP_ONLY) tr(R.string.group_member) else tr(R.string.contact)) },
                navigationIcon = {
                    IconButton(onClick = { nav.back() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr(R.string.back))
                    }
                },
            )
        },
    ) { padding ->
        Column(
            Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Avatar(contact.displayName, size = 56)
                Column(Modifier.padding(start = 16.dp)) {
                    Text(contact.displayName, style = MaterialTheme.typography.titleLarge)
                    if (contact.localName != null) {
                        Text(
                            tr(R.string.name_set_by_contact, contact.name),
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }

            if (contact.state == ContactState.GROUP_ONLY) {
                Text(
                    tr(R.string.introduced_info),
                    style = MaterialTheme.typography.bodySmall,
                )
            }

            // Numer bezpieczeństwa (US-2.3)
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(tr(R.string.safety_number), style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
                    Spacer(Modifier.height(12.dp))
                    Text(
                        formatSafetyNumber(safety),
                        fontFamily = FontFamily.Monospace,
                        style = MaterialTheme.typography.titleMedium,
                        textAlign = TextAlign.Center,
                    )
                    Spacer(Modifier.height(12.dp))
                    Text(
                        tr(R.string.safety_compare, contact.name),
                        style = MaterialTheme.typography.bodySmall,
                        textAlign = TextAlign.Center,
                    )
                    Spacer(Modifier.height(12.dp))
                    if (contact.verified) {
                        Text(tr(R.string.verified_check), color = MaterialTheme.colorScheme.primary)
                    } else {
                        Button(onClick = { mutate { core.markVerified(contactId) } }) {
                            Text(tr(R.string.mark_verified))
                        }
                    }
                }
            }

            // Lokalna nazwa (US-2.6)
            OutlinedTextField(
                value = localName,
                onValueChange = { if (it.length <= 40) localName = it },
                label = { Text(tr(R.string.your_name_for_contact)) },
                supportingText = { Text(tr(R.string.visible_only_to_you)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                TextButton(onClick = {
                    mutate { core.renameContact(contactId, localName.trim().ifEmpty { null }) }
                        .onFailure { error = it.userMessage() }
                }) { Text(tr(R.string.save_name)) }
            }

            // Znikające wiadomości (US-7.1)
            if (contact.state == ContactState.ACTIVE) {
                Text(tr(R.string.disappearing), style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
                Text(
                    tr(R.string.disappearing_info),
                    style = MaterialTheme.typography.bodySmall,
                )
                (listOf(0u) + disappearingOptions()).forEach { secs ->
                    Row(
                        Modifier.fillMaxWidth().selectable(
                            selected = contact.disappearSecs == secs,
                            role = Role.RadioButton,
                            onClick = {
                                mutate { core.setDisappearing(contactId, secs, now()) }
                                    .onFailure { error = it.userMessage() }
                            },
                        ),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected = contact.disappearSecs == secs, onClick = null)
                        Text(describeDisappearing(secs).replaceFirstChar { it.uppercase() }, Modifier.padding(start = 8.dp))
                    }
                }
            }

            HorizontalDivider()

            // Blokada (US-7.3)
            if (contact.state == ContactState.BLOCKED) {
                OutlinedButton(
                    onClick = { mutate { core.unblockContact(contactId, now()) }.onFailure { error = it.userMessage() } },
                    modifier = Modifier.fillMaxWidth(),
                ) { Text(tr(R.string.unlock)) }
            } else if (contact.state == ContactState.ACTIVE) {
                OutlinedButton(
                    onClick = { mutate { core.blockContact(contactId) } },
                    modifier = Modifier.fillMaxWidth(),
                ) { Text(tr(R.string.block)) }
            }
            if ((contact.state == ContactState.ACTIVE || contact.state == ContactState.GROUP_ONLY) &&
                !contact.renewingSession
            ) {
                OutlinedButton(
                    onClick = { mutate { core.renewSession(contactId, now()) }.onFailure { error = it.userMessage() } },
                    modifier = Modifier.fillMaxWidth(),
                ) { Text(tr(R.string.renew_session)) }
                Text(
                    tr(R.string.renew_hint),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (contact.state != ContactState.GROUP_ONLY) {
                OutlinedButton(onClick = { confirmDelete = true }, modifier = Modifier.fillMaxWidth()) {
                    Text(tr(R.string.delete_contact), color = MaterialTheme.colorScheme.error)
                }
            }
            error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        }
    }

    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text(tr(R.string.delete_contact_q, contact.displayName)) },
            text = {
                Text(
                    tr(R.string.delete_contact_info),
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    mutate { core.deleteContact(contactId, false) }
                }) { Text(tr(R.string.delete_with_history)) }
            },
            dismissButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    mutate { core.deleteContact(contactId, true) }
                }) { Text(tr(R.string.keep_history)) }
            },
        )
    }
}
