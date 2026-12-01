package io.github.pioterbee.prometh.ui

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
            .setTitle("Odblokuj Prometh")
            .setNegativeButtonText("Użyj PIN-u")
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
                    "Zły PIN. Pozostało prób: ${r.attemptsLeftBeforeDelay}"
                } else {
                    "Zły PIN. Kolejna pomyłka wstrzyma wpisywanie."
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
            Text("Prometh jest zablokowany", style = MaterialTheme.typography.headlineSmall)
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
                    "Za dużo błędnych prób. Spróbuj za ${((lockedUntil - nowTick) / 1000) + 1} s.",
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
            ) { Text("Odblokuj") }
            if (canBio) {
                Spacer(Modifier.height(8.dp))
                OutlinedButton(
                    onClick = { askBiometric(activity!!) { AppState.locked = false } },
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Użyj odcisku palca lub twarzy") }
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
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Blokada aplikacji", style = MaterialTheme.typography.titleMedium)
                Text(
                    "PIN (min. 6 cyfr) przy otwieraniu Prometh.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            Switch(checked = enabled, onCheckedChange = { on -> dialog = if (on) 1 else 2 })
        }
        if (enabled) {
            if (activity != null && biometricsAvailable(activity)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("Odcisk palca / twarz", Modifier.weight(1f))
                    Switch(checked = bio, onCheckedChange = { lock.biometricEnabled = it; bio = it })
                }
            }
            Text("Blokuj po wyjściu z aplikacji:", style = MaterialTheme.typography.bodyMedium)
            val labels = listOf("od razu", "po 1 min", "po 5 min", "po 30 min")
            AppLock.TIMEOUTS_MS.forEachIndexed { i, ms ->
                Row(
                    Modifier.fillMaxWidth().selectable(selected = timeout == ms, onClick = {
                        lock.timeoutMs = ms
                        timeout = ms
                    }),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RadioButton(selected = timeout == ms, onClick = null)
                    Text(labels[i], Modifier.padding(start = 8.dp))
                }
            }
            TextButton(onClick = { dialog = 1 }) { Text("Zmień PIN") }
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
        title = { Text("Ustaw PIN") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                PinField(a, { a = it }, "Nowy PIN (6–12 cyfr)")
                PinField(b, { b = it }, "Powtórz PIN")
                if (b.isNotEmpty() && a != b) Text("PIN-y się różnią", color = MaterialTheme.colorScheme.error)
                Text(
                    "Zapamiętaj PIN — nie da się go odzyskać. Zapomniany PIN oznacza konieczność " +
                        "przywrócenia konta z kopii zapasowej.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        },
        confirmButton = { TextButton(enabled = ok, onClick = { onDone(a) }) { Text("Zapisz") } },
        dismissButton = { TextButton(onClick = onCancel) { Text("Anuluj") } },
    )
}

@Composable
private fun ConfirmPinDialog(lock: AppLock, onConfirmed: () -> Unit, onCancel: () -> Unit) {
    var pin by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    AlertDialog(
        onDismissRequest = onCancel,
        title = { Text("Wyłączyć blokadę?") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                PinField(pin, { pin = it; error = null }, "Obecny PIN")
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = {
            TextButton(onClick = {
                when (lock.check(pin)) {
                    AppLock.Result.Ok -> onConfirmed()
                    is AppLock.Result.Wrong -> error = "Zły PIN"
                    is AppLock.Result.LockedOut -> error = "Za dużo prób — spróbuj później"
                }
            }) { Text("Wyłącz") }
        },
        dismissButton = { TextButton(onClick = onCancel) { Text("Anuluj") } },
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
