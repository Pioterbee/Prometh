package io.github.pioterbee.prometh.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.Attachments
import io.github.pioterbee.prometh.PromethApp
import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Początek kodu parowania skrzynki (zgodnie z rdzeniem). */
private const val MAILBOX_CODE_PREFIX = "prometh-skrzynka:"

/**
 * Ekran urządzenia w trybie „Skrzynka” (US-9.1): kod parowania, stan
 * połączenia i liczba przechowywanych (zaszyfrowanych) wiadomości.
 */
@Composable
fun MailboxDeviceScreen() {
    val revision = AppState.revision
    var tick by remember { mutableIntStateOf(0) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(5_000)
            tick++
        }
    }
    val stats = remember(revision, tick) { runCatching { core.mailboxStats() }.getOrNull() }
    val owner = remember(revision, tick) { runCatching { core.mailboxOwner() }.getOrNull() }
    var showCode by remember { mutableStateOf(false) }

    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.safeDrawingPadding().verticalScroll(rememberScrollState()).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Text(
                tr(R.string.mailbox_title),
                style = MaterialTheme.typography.headlineMedium,
                modifier = Modifier.semantics { heading() },
            )
            Text(tr(R.string.mailbox_device_info), style = MaterialTheme.typography.bodyMedium)

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(networkLabel(AppState.net), style = MaterialTheme.typography.titleMedium)
                    AppState.net?.let { net ->
                        val checked = net.checkedAt
                        val r = net.reachable
                        if (checked != null && r != null) {
                            Text(
                                if (r) tr(R.string.onion_reachable, formatTime(checked))
                                else tr(R.string.onion_unreachable, formatTime(checked)),
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                    }
                    Text(
                        if (owner != null) tr(R.string.mailbox_paired) else tr(R.string.mailbox_not_paired),
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    stats?.let { s ->
                        Text(
                            if (s.frames == 0u) tr(R.string.mailbox_empty)
                            else tr(
                                R.string.mailbox_holding,
                                s.frames.toInt(),
                                Attachments.formatSize(s.bytes.toLong()),
                                s.oldestAt?.let { formatTime(it) } ?: "—",
                            ),
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                }
            }

            if (showCode || owner == null) {
                MailboxPairingCode()
            } else {
                OutlinedButton(onClick = { showCode = true }, modifier = Modifier.fillMaxWidth()) {
                    Text(tr(R.string.mailbox_pair_again))
                }
            }
            Text(
                tr(R.string.mailbox_keep_plugged),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            WipeSection()
        }
    }
}

/** Jednorazowy kod QR do sparowania z telefonem; odświeżany co 9 minut. */
@Composable
private fun MailboxPairingCode() {
    val net = AppState.net
    var code by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(net?.onion) {
        while (true) {
            code = withContext(Dispatchers.IO) {
                runCatching { core.mailboxPairingCode(now()) }.getOrNull()
            }
            delay(if (code == null) 5_000 else 9 * 60_000)
        }
    }
    Card(Modifier.fillMaxWidth()) {
        Column(
            Modifier.fillMaxWidth().padding(16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(tr(R.string.mailbox_scan_with_phone), style = MaterialTheme.typography.titleMedium)
            val c = code
            if (c == null) {
                CircularProgressIndicator()
                Text(tr(R.string.onion_pending_info), style = MaterialTheme.typography.bodySmall)
            } else {
                val bitmap = remember(c) { qrBitmap(c).asImageBitmap() }
                Image(
                    bitmap,
                    contentDescription = tr(R.string.mailbox_qr),
                    modifier = Modifier.size(260.dp).clip(RoundedCornerShape(12.dp)).background(Color.White),
                )
                Text(tr(R.string.mailbox_code_info), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

/** Ustawienia telefonu: połączenie ze skrzynką offline (US-9.2, 9.3). */
@Composable
fun MailboxSettings() {
    val revision = AppState.revision
    val scope = rememberCoroutineScope()
    val mine = remember(revision) { runCatching { core.myMailbox() }.getOrNull() }
    var busy by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    var confirmRemove by remember { mutableStateOf(false) }

    fun pair(code: String) {
        if (!code.trim().startsWith(MAILBOX_CODE_PREFIX)) {
            message = tr(R.string.mailbox_not_a_code)
            return
        }
        val network = PromethApp.instance.network
        if (network == null) {
            message = tr(R.string.mailbox_no_network)
            return
        }
        busy = true
        message = null
        scope.launch {
            val r = withContext(Dispatchers.IO) { runCatching { network.pairMailbox(code.trim()) } }
            busy = false
            r.onSuccess {
                message = tr(R.string.mailbox_pair_done)
                AppState.changed()
                PromethApp.instance.flush()
            }.onFailure { message = it.userMessage() }
        }
    }

    val scanner = androidx.activity.compose.rememberLauncherForActivityResult(ScanContract()) { result ->
        result.contents?.let { pair(it) }
    }

    Text(
        tr(R.string.mailbox_settings_title),
        style = MaterialTheme.typography.titleMedium,
        modifier = Modifier.semantics { heading() },
    )
    Text(tr(R.string.mailbox_settings_info), style = MaterialTheme.typography.bodySmall)
    if (mine != null) {
        Text(tr(R.string.mailbox_connected), style = MaterialTheme.typography.bodyMedium)
        Text(
            mine.take(16) + "…",
            fontFamily = FontFamily.Monospace,
            style = MaterialTheme.typography.bodySmall,
        )
        AppState.net?.let { net ->
            val at = net.mailboxCheckedAt
            val ok = net.mailboxOk
            if (at != null && ok != null) {
                Text(
                    if (ok) tr(R.string.mailbox_fetched, formatTime(at))
                    else tr(R.string.mailbox_fetch_failed, formatTime(at)),
                    style = MaterialTheme.typography.bodySmall,
                    color = if (ok) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
                )
            }
        }
    }
    if (busy) {
        CircularProgressIndicator(Modifier.size(24.dp))
        Text(tr(R.string.mailbox_pairing), style = MaterialTheme.typography.bodySmall)
    }
    message?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
    Button(
        enabled = !busy,
        onClick = {
            scanner.launch(
                ScanOptions()
                    .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                    .setPrompt(tr(R.string.mailbox_scan_prompt))
                    .setBeepEnabled(false)
                    .setOrientationLocked(false),
            )
        },
        modifier = Modifier.fillMaxWidth(),
    ) { Text(if (mine == null) tr(R.string.mailbox_connect) else tr(R.string.mailbox_change)) }
    if (mine != null) {
        TextButton(onClick = { confirmRemove = true }, modifier = Modifier.fillMaxWidth()) {
            Text(tr(R.string.mailbox_disconnect), color = MaterialTheme.colorScheme.error)
        }
    }
    if (confirmRemove) {
        AlertDialog(
            onDismissRequest = { confirmRemove = false },
            title = { Text(tr(R.string.mailbox_disconnect_q)) },
            text = { Text(tr(R.string.mailbox_disconnect_info)) },
            confirmButton = {
                TextButton(onClick = {
                    confirmRemove = false
                    mutate { core.removeMyMailbox() }.onFailure { message = it.userMessage() }
                }) { Text(tr(R.string.mailbox_disconnect), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirmRemove = false }) { Text(tr(R.string.cancel)) } },
        )
    }
}
