package io.github.pioterbee.prometh.ui

import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.selection.toggleable
import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
import android.content.Intent
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.LocalTransport
import io.github.pioterbee.prometh.Prefs
import io.github.pioterbee.prometh.PromethApp
import io.github.pioterbee.prometh.core.InviteKind
import io.github.pioterbee.prometh.core.Message
import io.github.pioterbee.prometh.core.MessageStatus
import io.github.pioterbee.prometh.core.Route
import io.github.pioterbee.prometh.core.invitePreview
import kotlinx.coroutines.delay

/** Nazwa drogi do wyświetlenia (US-5.3). */
fun routeName(r: Route?): String = when (r) {
    Route.TOR -> tr(R.string.route_tor)
    Route.BLUETOOTH -> "Bluetooth"
    Route.WIFI -> tr(R.string.route_wifi)
    Route.MAILBOX -> tr(R.string.route_mailbox)
    Route.MESH -> tr(R.string.route_mesh)
    null -> tr(R.string.route_unknown)
}

/** Krótki dopisek przy wiadomości, gdy poszła bez internetu. */
fun routeBadge(r: Route?): String = when (r) {
    Route.BLUETOOTH -> " · Bluetooth"
    Route.WIFI -> " · Wi-Fi"
    Route.MESH -> " · mesh"
    else -> ""
}

/** „w pobliżu · Bluetooth” dla kontaktu połączonego bezpośrednio. */
fun nearbyLabel(contactId: Long): String? =
    AppState.nearby[contactId]?.let { if (it == Route.BLUETOOTH) tr(R.string.nearby_bt) else tr(R.string.nearby_wifi) }

/** Szczegóły wiadomości: czasy, status i droga (US-5.3). */
@Composable
fun MessageDetailsDialog(m: Message, onDismiss: () -> Unit) {
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(tr(R.string.message_details)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text((if (m.outgoing) tr(R.string.sent_at) else tr(R.string.sent_by_sender)) + formatTime(m.sentAt))
                m.receivedAt?.let { Text(tr(R.string.received_at) + formatTime(it)) }
                if (m.outgoing) {
                    Text(
                        tr(R.string.status) + when (m.status) {
                            MessageStatus.PENDING -> tr(R.string.status_pending)
                            MessageStatus.DELIVERED -> tr(R.string.status_delivered)
                            MessageStatus.READ -> tr(R.string.status_read)
                            MessageStatus.FAILED -> tr(R.string.status_failed)
                        },
                    )
                }
                Text(
                    tr(R.string.route) + if (m.outgoing && m.status == MessageStatus.PENDING && m.route == null) {
                        tr(R.string.not_sent_yet)
                    } else {
                        routeName(m.route ?: Route.TOR.takeIf { m.status != MessageStatus.PENDING })
                    },
                )
                Text(
                    tr(R.string.same_encryption),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        confirmButton = { androidx.compose.material3.TextButton(onClick = onDismiss) { Text("OK") } },
    )
}

/** Ustawienia łączności w pobliżu (US-5.1). */
@Composable
fun NearbySettings() {
    val context = LocalContext.current
    var enabled by remember { mutableStateOf(Prefs.nearbyEnabled(context)) }
    var refresh by remember { mutableIntStateOf(0) }
    val bt = remember(refresh, AppState.revision) { LocalTransport.bluetoothState(context) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        refresh++
        LocalTransport.restart(context)
    }

    val toggle: (Boolean) -> Unit = { on ->
        enabled = on
        Prefs.setNearbyEnabled(context, on)
        if (on) LocalTransport.start(context) else LocalTransport.stop()
    }
    Row(
        Modifier.fillMaxWidth().toggleable(value = enabled, role = Role.Switch, onValueChange = toggle),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(tr(R.string.nearby_title), style = MaterialTheme.typography.titleMedium)
            Text(
                tr(R.string.nearby_info),
                style = MaterialTheme.typography.bodySmall,
            )
        }
        Switch(checked = enabled, onCheckedChange = null)
    }
    if (enabled) {
        Text(
            "Wi-Fi: " + tr(R.string.wifi_on),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            "Bluetooth: " + when (bt) {
                LocalTransport.BluetoothState.READY -> tr(R.string.bt_on)
                LocalTransport.BluetoothState.NEEDS_PERMISSION -> tr(R.string.bt_needs_permission)
                LocalTransport.BluetoothState.OFF -> tr(R.string.bt_off)
                LocalTransport.BluetoothState.UNSUPPORTED -> tr(R.string.bt_unsupported)
            },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        when (bt) {
            LocalTransport.BluetoothState.NEEDS_PERMISSION -> OutlinedButton(
                onClick = { ask.launch(LocalTransport.bluetoothPermissions()) },
                modifier = Modifier.fillMaxWidth(),
            ) { Text(tr(R.string.allow_bluetooth)) }
            LocalTransport.BluetoothState.OFF -> OutlinedButton(
                onClick = {
                    runCatching { context.startActivity(Intent(Settings.ACTION_BLUETOOTH_SETTINGS)) }
                    refresh++
                },
                modifier = Modifier.fillMaxWidth(),
            ) { Text(tr(R.string.enable_bluetooth)) }
            else -> Unit
        }
        MeshRelaySetting()
    }
}

/** Przekazywanie cudzych wiadomości przez łącza w pobliżu (US-5.4). */
@Composable
private fun MeshRelaySetting() {
    val revision = AppState.revision
    var relay by remember { mutableStateOf(runCatching { core.meshRelay() }.getOrDefault(false)) }
    val carrying = remember(revision, relay) { runCatching { core.meshCarrying() }.getOrDefault(0u) }
    val toggle: (Boolean) -> Unit = { on ->
        mutate { core.setMeshRelay(on) }.onSuccess { relay = on }
    }
    Row(
        Modifier.fillMaxWidth().toggleable(value = relay, role = Role.Switch, onValueChange = toggle),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(tr(R.string.mesh_relay), style = MaterialTheme.typography.bodyMedium)
            Text(
                tr(R.string.mesh_relay_info),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Switch(checked = relay, onCheckedChange = null)
    }
    if (relay && carrying > 0u) {
        Text(
            tr(R.string.mesh_carrying, carrying.toInt()),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** Dodanie osoby w pobliżu (US-2.5): obie osoby otwierają ten ekran. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NearbyAddScreen(nav: Navigator) {
    val context = LocalContext.current
    val visibleMs = 5 * 60 * 1000L
    var left by remember { mutableStateOf(visibleMs) }
    var error by remember { mutableStateOf<String?>(null) }
    val bt = remember { LocalTransport.bluetoothState(context) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        LocalTransport.restart(context)
        LocalTransport.setVisible(true)
    }

    // Widoczność: domyślnie wyłączona, tu włączona najwyżej na 5 minut.
    DisposableEffect(Unit) {
        AppState.nearbyCards.clear()
        val card = runCatching { core.nearbyCard(now()) }.getOrNull()
        PromethApp.instance.network?.setVisibleCard(card)
        LocalTransport.onCard = { c ->
            android.os.Handler(android.os.Looper.getMainLooper()).post {
                if (c !in AppState.nearbyCards) AppState.nearbyCards.add(c)
            }
        }
        LocalTransport.start(context)
        LocalTransport.setVisible(true)
        onDispose {
            LocalTransport.setVisible(false)
            LocalTransport.onCard = null
            PromethApp.instance.network?.setVisibleCard(null)
        }
    }
    LaunchedEffect(Unit) {
        while (left > 0) {
            delay(1000)
            left -= 1000
        }
        nav.back()
    }

    // Wizytówki tej samej osoby mogą przyjść kilka razy (Bluetooth i Wi-Fi) — liczymy raz.
    val people = AppState.nearbyCards.mapNotNull { card ->
        runCatching { invitePreview(card) }.getOrNull()?.takeIf { it.kind == InviteKind.LINK }?.let { card to it }
    }.distinctBy { it.first }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(tr(R.string.people_nearby)) },
                navigationIcon = {
                    IconButton(onClick = { nav.back() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr(R.string.back))
                    }
                },
            )
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    tr(R.string.nearby_visible, left / 60_000, "%02d".format((left / 1000) % 60)),
                    style = MaterialTheme.typography.bodyMedium,
                )
                Text(
                    tr(R.string.nearby_confirm_info),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (bt == LocalTransport.BluetoothState.NEEDS_PERMISSION) {
                    OutlinedButton(onClick = { ask.launch(LocalTransport.bluetoothPermissions()) }) {
                        Text(tr(R.string.allow_bluetooth))
                    }
                } else if (bt != LocalTransport.BluetoothState.READY) {
                    Text(
                        tr(R.string.bt_unavailable_wifi_only),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
            HorizontalDivider()
            if (people.isEmpty()) {
                Text(
                    tr(R.string.searching),
                    textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().padding(32.dp),
                )
            }
            LazyColumn {
                items(people, key = { it.first }) { (card, p) ->
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Avatar(p.name)
                        Spacer(Modifier.width(16.dp))
                        Text(p.name, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                        Button(onClick = {
                            mutate { core.acceptInvite(card, now()) }
                                .onSuccess { id -> nav.replace(Screen.ContactInfo(id)) }
                                .onFailure { error = it.userMessage() }
                        }) { Text(tr(R.string.add)) }
                    }
                    HorizontalDivider()
                }
            }
        }
    }
}
