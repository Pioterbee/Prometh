package io.github.pioterbee.prometh.ui

import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.semantics.Role
import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import io.github.pioterbee.prometh.AppLock
import io.github.pioterbee.prometh.AppState
import kotlinx.coroutines.delay

private const val BIOMETRIC_TYPES =
    BiometricManager.Authenticators.BIOMETRIC_STRONG or BiometricManager.Authenticators.BIOMETRIC_WEAK

fun biometricsAvailable(activity: FragmentActivity): Boolean =
    BiometricManager.from(activity).canAuthenticate(BIOMETRIC_TYPES) == BiometricManager.BIOMETRIC_SUCCESS

fun askBiometric(activity: FragmentActivity, onSuccess: () -> Unit) {
    val prompt = BiometricPrompt(
        activity,
        ContextCompat.getMainExecutor(activity),
        object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                onSuccess()
            }
        },
    )
    prompt.authenticate(
        BiometricPrompt.PromptInfo.Builder()
            .setTitle(tr(R.string.unlock_prometh))
            .setNegativeButtonText(tr(R.string.use_pin))
            .setAllowedAuthenticators(BIOMETRIC_TYPES)
            .build(),
    )
}

/** Ekran blokady aplikacji (US-1.3). Wiadomości są w tym czasie nadal odbierane w tle. */
@Composable
fun LockScreen() {
    val context = LocalContext.current
    val activity = context as? FragmentActivity
    val lock = remember { AppLock.of(context) }
    var pin by remember { mutableStateOf("") }
    var message by remember { mutableStateOf<String?>(null) }
    var lockedUntil by remember { mutableLongStateOf(lock.lockedOutUntil()) }
    var nowTick by remember { mutableLongStateOf(System.currentTimeMillis()) }
    val canBio = activity != null && lock.biometricEnabled && biometricsAvailable(activity)

    LaunchedEffect(Unit) {
        if (canBio) askBiometric(activity!!) { AppState.locked = false }
    }
    LaunchedEffect(lockedUntil) {
        while (lockedUntil > System.currentTimeMillis()) {
            nowTick = System.currentTimeMillis()
            delay(1000)
        }
        nowTick = System.currentTimeMillis()
    }
    val waiting = lockedUntil > nowTick

    fun submit() {
        when (val r = lock.check(pin)) {
            AppLock.Result.Ok -> AppState.locked = false
            is AppLock.Result.Wrong -> {
                message = if (r.attemptsLeftBeforeDelay > 0) {
                    tr(R.string.wrong_pin_left, r.attemptsLeftBeforeDelay)
                } else {
                    tr(R.string.wrong_pin_last)
                }
            }
            is AppLock.Result.LockedOut -> {
                lockedUntil = r.untilMs
                message = null
            }
        }
        pin = ""
    }

    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.safeDrawingPadding().padding(32.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(tr(R.string.prometh_locked), style = MaterialTheme.typography.headlineSmall)
            Spacer(Modifier.height(24.dp))
            OutlinedTextField(
                value = pin,
                onValueChange = { v -> if (v.length <= AppLock.MAX_PIN && v.all { it.isDigit() }) pin = v },
                label = { Text("PIN") },
                singleLine = true,
                enabled = !waiting,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(8.dp))
            if (waiting) {
                Text(
                    tr(R.string.too_many_attempts_wait, ((lockedUntil - nowTick) / 1000) + 1),
                    color = MaterialTheme.colorScheme.error,
                    textAlign = TextAlign.Center,
                )
            }
            message?.let { Text(it, color = MaterialTheme.colorScheme.error, textAlign = TextAlign.Center) }
            Spacer(Modifier.height(16.dp))
            Button(
                enabled = !waiting && pin.length >= AppLock.MIN_PIN,
                onClick = { submit() },
                modifier = Modifier.fillMaxWidth(),
            ) { Text(tr(R.string.unlock)) }
            if (canBio) {
                Spacer(Modifier.height(8.dp))
                OutlinedButton(
                    onClick = { askBiometric(activity!!) { AppState.locked = false } },
                    modifier = Modifier.fillMaxWidth(),
                ) { Text(tr(R.string.use_biometric)) }
            }
        }
    }
}

/** Sekcja ustawień blokady aplikacji. */
@Composable
fun AppLockSettings() {
    val context = LocalContext.current
    val activity = context as? FragmentActivity
    val lock = remember { AppLock.of(context) }
    var enabled by remember { mutableStateOf(lock.enabled) }
    var bio by remember { mutableStateOf(lock.biometricEnabled) }
    var timeout by remember { mutableLongStateOf(lock.timeoutMs) }
    var dialog by remember { mutableIntStateOf(0) } // 1 = ustaw PIN, 2 = potwierdź wyłączenie

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            Modifier.fillMaxWidth().toggleable(
                value = enabled,
                role = Role.Switch,
                onValueChange = { on -> dialog = if (on) 1 else 2 },
            ),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(tr(R.string.app_lock), style = MaterialTheme.typography.titleMedium)
                Text(
                    tr(R.string.app_lock_info),
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            Switch(checked = enabled, onCheckedChange = null)
        }
        if (enabled) {
            if (activity != null && biometricsAvailable(activity)) {
                Row(
                    Modifier.fillMaxWidth().toggleable(
                        value = bio,
                        role = Role.Switch,
                        onValueChange = { lock.biometricEnabled = it; bio = it },
                    ),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(tr(R.string.biometric), Modifier.weight(1f))
                    Switch(checked = bio, onCheckedChange = null)
                }
            }
            Text(tr(R.string.lock_after), style = MaterialTheme.typography.bodyMedium)
            val labels = listOf(R.string.lock_immediately, R.string.lock_1min, R.string.lock_5min, R.string.lock_30min).map { tr(it) }
            AppLock.TIMEOUTS_MS.forEachIndexed { i, ms ->
                Row(
                    Modifier.fillMaxWidth().selectable(selected = timeout == ms, role = Role.RadioButton, onClick = {
                        lock.timeoutMs = ms
                        timeout = ms
                    }),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RadioButton(selected = timeout == ms, onClick = null)
                    Text(labels[i], Modifier.padding(start = 8.dp))
                }
            }
            TextButton(onClick = { dialog = 1 }) { Text(tr(R.string.change_pin)) }
        }
    }

    when (dialog) {
        1 -> SetPinDialog(
            onDone = { newPin ->
                lock.setPin(newPin)
                enabled = true
                dialog = 0
            },
            onCancel = { dialog = 0 },
        )
        2 -> ConfirmPinDialog(
            lock = lock,
            onConfirmed = {
                lock.disable()
                enabled = false
                bio = false
                dialog = 0
            },
            onCancel = { dialog = 0 },
        )
    }
}

@Composable
private fun SetPinDialog(onDone: (String) -> Unit, onCancel: () -> Unit) {
    var a by remember { mutableStateOf("") }
    var b by remember { mutableStateOf("") }
    val ok = AppLock.isValidPin(a) && a == b
    AlertDialog(
        onDismissRequest = onCancel,
        title = { Text(tr(R.string.set_pin)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                PinField(a, { a = it }, tr(R.string.new_pin))
                PinField(b, { b = it }, tr(R.string.repeat_pin))
                if (b.isNotEmpty() && a != b) Text(tr(R.string.pins_differ), color = MaterialTheme.colorScheme.error)
                Text(
                    tr(R.string.pin_warning),
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        },
        confirmButton = { TextButton(enabled = ok, onClick = { onDone(a) }) { Text(tr(R.string.save)) } },
        dismissButton = { TextButton(onClick = onCancel) { Text(tr(R.string.cancel)) } },
    )
}

@Composable
private fun ConfirmPinDialog(lock: AppLock, onConfirmed: () -> Unit, onCancel: () -> Unit) {
    var pin by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    AlertDialog(
        onDismissRequest = onCancel,
        title = { Text(tr(R.string.disable_lock_q)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                PinField(pin, { pin = it; error = null }, tr(R.string.current_pin))
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = {
            TextButton(onClick = {
                when (lock.check(pin)) {
                    AppLock.Result.Ok -> onConfirmed()
                    is AppLock.Result.Wrong -> error = tr(R.string.wrong_pin)
                    is AppLock.Result.LockedOut -> error = tr(R.string.too_many_attempts)
                }
            }) { Text(tr(R.string.turn_off)) }
        },
        dismissButton = { TextButton(onClick = onCancel) { Text(tr(R.string.cancel)) } },
    )
}

@Composable
private fun PinField(value: String, onChange: (String) -> Unit, label: String) {
    OutlinedTextField(
        value = value,
        onValueChange = { v -> if (v.length <= AppLock.MAX_PIN && v.all { it.isDigit() }) onChange(v) },
        label = { Text(label) },
        singleLine = true,
        visualTransformation = PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
    )
}
