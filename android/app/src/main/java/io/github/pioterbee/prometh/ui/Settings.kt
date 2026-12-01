package io.github.pioterbee.prometh.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState

/** Ustawienia: profil, potwierdzenia przeczytania, informacje. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(nav: Navigator, onShowOnboarding: () -> Unit) {
    val revision = AppState.revision
    val profile = remember(revision) { core.profile() }
    val receipts = remember(revision) { runCatching { core.readReceipts() }.getOrDefault(true) }
    val context = LocalContext.current
    val version = remember {
        runCatching {
            context.packageManager.getPackageInfo(context.packageName, 0).versionName
        }.getOrNull() ?: "?"
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Ustawienia") },
                navigationIcon = {
                    IconButton(onClick = { nav.back() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Wstecz")
                    }
                },
            )
        },
    ) { padding ->
        Column(
            Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp)) {
                    Text("Twój profil", style = MaterialTheme.typography.titleMedium)
                    Text(profile.name, style = MaterialTheme.typography.headlineSmall)
                    Text(
                        "Klucz tożsamości: ${profile.ed25519.take(16)}…",
                        fontFamily = FontFamily.Monospace,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }

            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Potwierdzenia przeczytania", style = MaterialTheme.typography.titleMedium)
                    Text(
                        "Wyłączone: nie wysyłasz ich i nie widzisz cudzych.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                Switch(checked = receipts, onCheckedChange = { on -> mutate { core.setReadReceipts(on) } })
            }

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp)) {
                    Text("Połączenie", style = MaterialTheme.typography.titleMedium)
                    Text(
                        "Wersja testowa: łączenie telefonów przez sieć Tor dojdzie w następnym etapie. " +
                            "Do tego czasu wiadomości czekają w kolejce na wysłanie.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }

            OutlinedButton(onClick = onShowOnboarding, modifier = Modifier.fillMaxWidth()) {
                Text("Pokaż wprowadzenie")
            }

            Text(
                "Prometh $version · wolne oprogramowanie na licencji GNU GPL v3",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
