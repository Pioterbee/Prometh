package io.github.pioterbee.prometh.ui

import android.app.Activity
import android.app.KeyguardManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.TextButton
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import io.github.pioterbee.prometh.PromethApp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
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
import io.github.pioterbee.prometh.PENDING_ONION
import io.github.pioterbee.prometh.Prefs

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

            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Ochrona ekranu", style = MaterialTheme.typography.titleMedium)
                    Text(
                        "Blokuje zrzuty i nagrywanie ekranu, ukrywa podgląd w ostatnich aplikacjach.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                Switch(checked = AppState.secureScreen, onCheckedChange = { on ->
                    Prefs.setSecureScreen(context, on)
                    AppState.secureScreen = on
                })
            }

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp)) {
                    Text("Połączenie", style = MaterialTheme.typography.titleMedium)
                    Text(networkLabel(AppState.net), style = MaterialTheme.typography.bodyMedium)
                    val onion = profile.onion.takeIf { it != PENDING_ONION && it.isNotEmpty() }
                    Text(
                        if (onion != null) "Twój adres w sieci Tor:\n$onion" else "Adres w sieci Tor jeszcze niegotowy",
                        fontFamily = FontFamily.Monospace,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    AppState.net?.detail?.takeIf { it.isNotBlank() }?.let {
                        Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    // Samosprawdzenie osiągalności adresu (co 10 min).
                    AppState.net?.let { net ->
                        val checked = net.checkedAt
                        val r = net.reachable
                        if (checked != null && r != null) {
                            Text(
                                if (r) "Adres osiągalny (sprawdzono ${formatTime(checked)})"
                                else "Adres nie odpowiadał (${formatTime(checked)}) — w razie potrzeby zostanie opublikowany ponownie",
                                style = MaterialTheme.typography.bodySmall,
                                color = if (r) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
                            )
                        }
                    }
                    AppState.netError?.let {
                        Text("Błąd sieci: $it", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                }
            }

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    PowerSettings()
                }
            }

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    NearbySettings()
                }
            }

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp)) { AppLockSettings() }
            }

            OutlinedButton(onClick = { nav.push(Screen.Backup) }, modifier = Modifier.fillMaxWidth()) {
                Text("Kopia zapasowa")
            }

            OutlinedButton(onClick = onShowOnboarding, modifier = Modifier.fillMaxWidth()) {
                Text("Pokaż wprowadzenie")
            }

            WipeSection()

            Text(
                "Prometh $version · wolne oprogramowanie na licencji GNU GPL v3",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** Usunięcie tożsamości i wszystkich danych z telefonu (US-7.4). */
@Composable
private fun WipeSection() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var step by remember { mutableStateOf(0) } // 0 = nic, 1 = ostrzeżenie, 2 = wpisz USUŃ
    var typed by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }

    fun wipe() {
        busy = true
        scope.launch {
            withContext(Dispatchers.IO) { PromethApp.instance.wipeEverything() }
            (context as? Activity)?.recreate()
        }
    }

    val confirmCredential = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult(),
    ) { result -> if (result.resultCode == Activity.RESULT_OK) wipe() }

    OutlinedButton(
        onClick = { step = 1 },
        enabled = !busy,
        modifier = Modifier.fillMaxWidth(),
    ) { Text(if (busy) "Usuwanie…" else "Usuń wszystkie dane", color = MaterialTheme.colorScheme.error) }

    if (step == 1) {
        AlertDialog(
            onDismissRequest = { step = 0 },
            title = { Text("Usunąć wszystko?") },
            text = {
                Text(
                    "Z telefonu znikną: Twoja tożsamość, kontakty, wszystkie rozmowy i adres w sieci Tor. " +
                        "Bez kopii zapasowej nie da się ich odzyskać. Kontakty nie dostaną żadnej informacji.",
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    step = 0
                    val keyguard = context.getSystemService(KeyguardManager::class.java)
                    @Suppress("DEPRECATION")
                    val intent = if (keyguard?.isDeviceSecure == true) {
                        keyguard.createConfirmDeviceCredentialIntent(
                            "Usuń wszystkie dane Prometh",
                            "Potwierdź blokadą ekranu",
                        )
                    } else {
                        null
                    }
                    if (intent != null) confirmCredential.launch(intent) else step = 2
                }) { Text("Usuń", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { step = 0 }) { Text("Anuluj") } },
        )
    }
    if (step == 2) {
        // Telefon bez blokady ekranu — potwierdzenie słowem.
        AlertDialog(
            onDismissRequest = { step = 0 },
            title = { Text("Potwierdź usunięcie") },
            text = {
                Column {
                    Text("Wpisz USUŃ, aby potwierdzić.")
                    OutlinedTextField(value = typed, onValueChange = { typed = it }, singleLine = true)
                }
            },
            confirmButton = {
                TextButton(
                    enabled = typed.trim().uppercase() == "USUŃ",
                    onClick = { step = 0; wipe() },
                ) { Text("Usuń wszystko", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { step = 0 }) { Text("Anuluj") } },
        )
    }
}
