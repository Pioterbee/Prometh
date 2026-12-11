package io.github.pioterbee.prometh.ui

import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.heading
import androidx.compose.foundation.selection.toggleable
import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.PowerMode
import io.github.pioterbee.prometh.Prefs

/** Tryb pracy: stałe połączenie albo oszczędzanie baterii (US-4.4). */
@Composable
fun PowerSettings() {
    val context = LocalContext.current
    var saver by remember { mutableStateOf(Prefs.batterySaver(context)) }
    var follow by remember { mutableStateOf(Prefs.followSystemSaver(context)) }
    // Odświeżane przy każdej zmianie stanu (np. włączeniu oszczędzania energii w systemie).
    val system = remember(AppState.revision, follow) { PowerMode.systemSaver(context) }
    val active = PowerMode.saverActive(saver, follow, system)

    fun choose(on: Boolean) {
        saver = on
        Prefs.setBatterySaver(context, on)
        PowerMode.apply(context)
    }

    Text(tr(R.string.power_mode), style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
    ModeRow(
        selected = !saver,
        title = tr(R.string.always_connected),
        text = PowerMode.delayText(false) + tr(R.string.more_battery),
    ) { choose(false) }
    ModeRow(
        selected = saver,
        title = tr(R.string.battery_saver),
        text = PowerMode.delayText(true),
    ) { choose(true) }
    Row(
        Modifier.fillMaxWidth().toggleable(value = follow, role = Role.Switch, onValueChange = { on ->
            follow = on
            Prefs.setFollowSystemSaver(context, on)
            PowerMode.apply(context)
        }),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            tr(R.string.follow_system_saver),
            style = MaterialTheme.typography.bodyMedium,
            modifier = Modifier.weight(1f),
        )
        Switch(checked = follow, onCheckedChange = null)
    }
    Text(
        tr(R.string.now) + when {
            active && !saver -> tr(R.string.saver_by_system)
            active -> tr(R.string.saver_lower)
            else -> tr(R.string.always_connected_lower)
        },
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun ModeRow(selected: Boolean, title: String, text: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().selectable(selected = selected, role = Role.RadioButton, onClick = onClick),
        verticalAlignment = Alignment.Top,
    ) {
        RadioButton(selected = selected, onClick = null)
        Spacer(Modifier.width(8.dp))
        Column {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            Text(text, style = MaterialTheme.typography.bodySmall)
        }
    }
}
