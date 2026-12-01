package io.github.pioterbee.prometh.ui

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.PromethApp
import io.github.pioterbee.prometh.core.minBackupPasswordChars
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Tworzenie zaszyfrowanej kopii zapasowej (US-6.3). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BackupScreen(nav: Navigator) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val revision = AppState.revision
    val lastBackup = remember(revision) { runCatching { core.lastBackupAt() }.getOrNull() }
    var password by remember { mutableStateOf("") }
    var repeat by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    var pendingBytes by remember { mutableStateOf<ByteArray?>(null) }
    val minChars = minBackupPasswordChars().toInt()
    val valid = password.length >= minChars && password == repeat

    val saveFile = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/octet-stream"),
    ) { uri: Uri? ->
        val bytes = pendingBytes
        pendingBytes = null
        if (uri == null || bytes == null) {
            busy = false
            return@rememberLauncherForActivityResult
        }
        scope.launch {
            val r = withContext(Dispatchers.IO) {
                runCatching {
                    context.contentResolver.openOutputStream(uri)!!.use { it.write(bytes) }
                }
            }
            busy = false
            message = if (r.isSuccess) {
                password = ""
                repeat = ""
                AppState.changed()
                "Kopia zapisana. Przechowuj plik i hasło osobno — bez hasła kopii nie da się odczytać."
            } else {
                "Nie udało się zapisać pliku: ${r.exceptionOrNull()?.message}"
            }
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Kopia zapasowa") },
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
            Text(
                "Twoje rozmowy są tylko na tym telefonie. Kopia zapasowa to jeden plik zaszyfrowany " +
                    "Twoim hasłem — możesz go trzymać na karcie, komputerze albo w chmurze. " +
                    "Zawiera tożsamość, kontakty, historię i adres w sieci Tor.",
                style = MaterialTheme.typography.bodyMedium,
            )
            Text(
                "Ostatnia kopia: " + (lastBackup?.let { formatDate(it) } ?: "nigdy"),
                style = MaterialTheme.typography.titleSmall,
            )
            PasswordField(password, { password = it; message = null }, "Hasło kopii (min. $minChars znaków)")
            PasswordField(repeat, { repeat = it; message = null }, "Powtórz hasło")
            if (repeat.isNotEmpty() && repeat != password) {
                Text("Hasła się różnią", color = MaterialTheme.colorScheme.error)
            }
            Button(
                enabled = valid && !busy,
                onClick = {
                    busy = true
                    message = null
                    scope.launch {
                        val r = withContext(Dispatchers.Default) {
                            runCatching { PromethApp.instance.exportBackup(password) }
                        }
                        r.onSuccess {
                            pendingBytes = it
                            saveFile.launch("prometh-kopia-${fileDate()}.prometh")
                        }.onFailure {
                            busy = false
                            message = it.userMessage()
                        }
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            ) { Text(if (busy) "Szyfrowanie…" else "Utwórz kopię i zapisz plik") }
            message?.let { Text(it) }
            Text(
                "Uwaga: przywrócenie kopii na nowym telefonie przenosi tam Twoje konto. " +
                    "Stary telefon trzeba potem wyczyścić (Ustawienia → Usuń wszystkie dane).",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** Przywracanie konta z kopii przy pierwszym uruchomieniu (US-6.4). */
@Composable
fun RestoreScreen(onCancel: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var file by remember { mutableStateOf<Uri?>(null) }
    var password by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            file = uri
            error = null
        }
    }

    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.safeDrawingPadding().padding(32.dp).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Text("Przywróć z kopii", style = MaterialTheme.typography.headlineMedium)
            Text(
                "Wybierz plik kopii zapasowej Prometh i podaj hasło. Odzyskasz tożsamość, kontakty, " +
                    "historię i adres w sieci Tor. Kontakty zostaną powiadomione o nowym telefonie.",
                style = MaterialTheme.typography.bodyMedium,
            )
            OutlinedButton(onClick = { pick.launch(arrayOf("*/*")) }, modifier = Modifier.fillMaxWidth()) {
                Text(if (file == null) "Wybierz plik kopii" else "Wybrano plik ✓")
            }
            PasswordField(password, { password = it; error = null }, "Hasło kopii")
            error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            Button(
                enabled = file != null && password.isNotEmpty() && !busy,
                onClick = {
                    val uri = file ?: return@Button
                    busy = true
                    scope.launch {
                        val r = withContext(Dispatchers.IO) {
                            runCatching {
                                val bytes = context.contentResolver.openInputStream(uri)!!.use { it.readBytes() }
                                PromethApp.instance.restoreBackup(bytes, password)
                            }
                        }
                        busy = false
                        r.onFailure { error = it.userMessage() }
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            ) { Text(if (busy) "Przywracanie… (to może potrwać kilka sekund)" else "Przywróć") }
            OutlinedButton(onClick = onCancel, enabled = !busy, modifier = Modifier.fillMaxWidth()) {
                Text("Wróć — załóż nowe konto")
            }
        }
    }
}

@Composable
fun PasswordField(value: String, onChange: (String) -> Unit, label: String) {
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        singleLine = true,
        visualTransformation = PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
        modifier = Modifier.fillMaxWidth(),
    )
}

private fun formatDate(ms: Long): String =
    SimpleDateFormat("d MMMM yyyy, HH:mm", Locale("pl", "PL")).format(Date(ms))

private fun fileDate(): String = SimpleDateFormat("yyyy-MM-dd", Locale.ROOT).format(Date())
