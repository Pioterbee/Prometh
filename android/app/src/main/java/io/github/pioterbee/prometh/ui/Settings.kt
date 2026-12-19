package io.github.pioterbee.prometh.ui

import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.heading
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.semantics.Role
import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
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
                title = { Text(tr(R.string.settings)) },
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
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp)) {
                    Text(tr(R.string.your_profile), style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
                    Text(profile.name, style = MaterialTheme.typography.headlineSmall)
                    Text(
                        tr(R.string.identity_key, profile.ed25519.take(16)),
                        fontFamily = FontFamily.Monospace,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }

            Row(
                Modifier.fillMaxWidth().toggleable(
                    value = receipts,
                    role = Role.Switch,
                    onValueChange = { on -> mutate { core.setReadReceipts(on) } },
                ),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(tr(R.string.read_receipts), style = MaterialTheme.typography.titleMedium)
                    Text(
                        tr(R.string.read_receipts_info),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                Switch(checked = receipts, onCheckedChange = null)
            }

            Row(
                Modifier.fillMaxWidth().toggleable(
                    value = AppState.secureScreen,
                    role = Role.Switch,
                    onValueChange = { on ->
                        Prefs.setSecureScreen(context, on)
                        AppState.secureScreen = on
                    },
                ),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(tr(R.string.screen_security), style = MaterialTheme.typography.titleMedium)
                    Text(
                        tr(R.string.screen_security_info),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                Switch(checked = AppState.secureScreen, onCheckedChange = null)
            }

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp)) {
                    Text(tr(R.string.connection), style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
                    Text(networkLabel(AppState.net), style = MaterialTheme.typography.bodyMedium)
                    val onion = profile.onion.takeIf { it != PENDING_ONION && it.isNotEmpty() }
                    Text(
                        if (onion != null) tr(R.string.your_onion, onion) else tr(R.string.onion_not_ready),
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
                                if (r) tr(R.string.onion_reachable, formatTime(checked))
                                else tr(R.string.onion_unreachable, formatTime(checked)),
                                style = MaterialTheme.typography.bodySmall,
                                color = if (r) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
                            )
                        }
                    }
                    AppState.netError?.let {
                        Text(tr(R.string.network_error, it), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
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

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    AiShieldSettings()
                }
            }

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    MailboxSettings()
                }
            }

            OutlinedButton(onClick = { nav.push(Screen.Backup) }, modifier = Modifier.fillMaxWidth()) {
                Text(tr(R.string.backup))
            }

            OutlinedButton(onClick = onShowOnboarding, modifier = Modifier.fillMaxWidth()) {
                Text(tr(R.string.show_intro))
            }

            WipeSection()

            Text(
                tr(R.string.about, version),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** Usunięcie tożsamości i wszystkich danych z telefonu (US-7.4). */
@Composable
fun WipeSection() {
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
    ) { Text(if (busy) tr(R.string.deleting) else tr(R.string.delete_all_data), color = MaterialTheme.colorScheme.error) }

    if (step == 1) {
        AlertDialog(
            onDismissRequest = { step = 0 },
            title = { Text(tr(R.string.delete_all_q)) },
            text = {
                Text(
                    tr(R.string.delete_all_info),
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    step = 0
                    val keyguard = context.getSystemService(KeyguardManager::class.java)
                    @Suppress("DEPRECATION")
                    val intent = if (keyguard?.isDeviceSecure == true) {
                        keyguard.createConfirmDeviceCredentialIntent(
                            tr(R.string.delete_all_prometh),
                            tr(R.string.confirm_screen_lock),
                        )
                    } else {
                        null
                    }
                    if (intent != null) confirmCredential.launch(intent) else step = 2
                }) { Text(tr(R.string.delete), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { step = 0 }) { Text(tr(R.string.cancel)) } },
        )
    }
    if (step == 2) {
        // Telefon bez blokady ekranu — potwierdzenie słowem.
        AlertDialog(
            onDismissRequest = { step = 0 },
            title = { Text(tr(R.string.confirm_delete)) },
            text = {
                Column {
                    Text(tr(R.string.type_to_confirm, tr(R.string.confirm_word)))
                    OutlinedTextField(value = typed, onValueChange = { typed = it }, singleLine = true)
                }
            },
            confirmButton = {
                TextButton(
                    enabled = typed.trim().uppercase() == tr(R.string.confirm_word).uppercase(),
                    onClick = { step = 0; wipe() },
                ) { Text(tr(R.string.delete_everything), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { step = 0 }) { Text(tr(R.string.cancel)) } },
        )
    }
}
