package io.github.pioterbee.prometh.ui

import android.content.Intent
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.Button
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
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.core.InviteKind
import io.github.pioterbee.prometh.core.linkInviteTtlMs
import io.github.pioterbee.prometh.core.qrInviteTtlMs
import kotlinx.coroutines.delay

/** Dodawanie kontaktu: mój kod QR, skaner, link (US-2.1, US-2.2). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddContactScreen(nav: Navigator) {
    val context = LocalContext.current
    val revision = AppState.revision
    val ready = remember(revision) { hasOnion() }
    if (!ready) {
        WaitingForOnion(nav)
        return
    }
    var error by remember { mutableStateOf<String?>(null) }
    var pasted by remember { mutableStateOf("") }

    // Kod QR wygasa po 10 minutach — generujemy nowy przed wygaśnięciem.
    var qrGeneration by remember { mutableIntStateOf(0) }
    val qrText = remember(qrGeneration) {
        runCatching { core.createInvite(InviteKind.QR, qrInviteTtlMs(), now()) }
            .onFailure { error = it.userMessage() }
            .getOrNull()
    }
    val qrImage = remember(qrText) { qrText?.let { qrBitmap(it).asImageBitmap() } }
    LaunchedEffect(qrGeneration) {
        delay(qrInviteTtlMs() - 30_000)
        qrGeneration++
    }

    fun accept(text: String) {
        mutate { core.acceptInvite(extractInvite(text), now()) }
            .onSuccess { id -> nav.replace(Screen.Chat(id)) }
            .onFailure { error = it.userMessage() }
    }

    val scanner = androidx.activity.compose.rememberLauncherForActivityResult(ScanContract()) { result ->
        result.contents?.let { accept(it) }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Dodaj kontakt") },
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
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text("Pokaż ten kod znajomemu", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(12.dp))
            if (qrImage != null) {
                Image(
                    bitmap = qrImage,
                    contentDescription = "Twój kod QR",
                    modifier = Modifier.size(260.dp).clip(RoundedCornerShape(12.dp)).background(Color.White),
                )
            }
            Spacer(Modifier.height(8.dp))
            Text(
                "Kod jest jednorazowy i odświeża się co 10 minut. " +
                    "Kontakt dodany przy spotkaniu jest od razu zweryfikowany.",
                style = MaterialTheme.typography.bodySmall,
                textAlign = TextAlign.Center,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(20.dp))
            Button(
                onClick = {
                    scanner.launch(
                        ScanOptions()
                            .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                            .setPrompt("Zeskanuj kod Prometh znajomego")
                            .setBeepEnabled(false)
                            .setOrientationLocked(false),
                    )
                },
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Skanuj kod znajomego") }
            Spacer(Modifier.height(8.dp))
            OutlinedButton(
                onClick = { nav.push(Screen.NearbyAdd) },
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Znajdź osobę obok (Bluetooth / Wi-Fi)") }

            error?.let {
                Spacer(Modifier.height(12.dp))
                Text(it, color = MaterialTheme.colorScheme.error, textAlign = TextAlign.Center)
            }

            Spacer(Modifier.height(24.dp))
            HorizontalDivider()
            Spacer(Modifier.height(24.dp))

            Text("Nie możecie się spotkać?", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(8.dp))
            Text(
                "Wyślij jednorazowy link SMS-em lub innym komunikatorem. Link jest ważny 24 godziny. " +
                    "Po dodaniu porównajcie numer bezpieczeństwa.",
                style = MaterialTheme.typography.bodySmall,
                textAlign = TextAlign.Center,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(12.dp))
            OutlinedButton(
                onClick = {
                    runCatching { core.createInvite(InviteKind.LINK, linkInviteTtlMs(), now()) }
                        .onSuccess { link ->
                            val send = Intent(Intent.ACTION_SEND).apply {
                                type = "text/plain"
                                putExtra(
                                    Intent.EXTRA_TEXT,
                                    "Dodaj mnie w Prometh — prywatnym komunikatorze bez serwera:\n$link",
                                )
                            }
                            context.startActivity(Intent.createChooser(send, "Udostępnij zaproszenie"))
                        }
                        .onFailure { error = it.userMessage() }
                },
                modifier = Modifier.fillMaxWidth(),
            ) {
                Icon(Icons.Default.Share, contentDescription = null)
                Spacer(Modifier.width(8.dp))
                Text("Udostępnij link zaproszenia")
            }

            Spacer(Modifier.height(20.dp))
            Text("Dostałeś link?", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(8.dp))
            OutlinedTextField(
                value = pasted,
                onValueChange = { pasted = it; error = null },
                label = { Text("Wklej link zaproszenia") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                TextButton(enabled = pasted.isNotBlank(), onClick = { accept(pasted) }) { Text("Dodaj") }
            }
        }
    }
}

/** Wyciąga link `prometh://dodaj#...` z wklejonego tekstu (np. całej wiadomości SMS). */
fun extractInvite(text: String): String {
    val start = text.indexOf("prometh://")
    if (start < 0) return text.trim()
    return text.substring(start).takeWhile { !it.isWhitespace() }
}

/** Zaproszenia wymagają własnego adresu .onion — czekamy, aż Tor go opublikuje. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun WaitingForOnion(nav: Navigator) {
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Dodaj kontakt") },
                navigationIcon = {
                    IconButton(onClick = { nav.back() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Wstecz")
                    }
                },
            )
        },
    ) { padding ->
        Column(
            Modifier.fillMaxSize().padding(padding).padding(32.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            androidx.compose.material3.CircularProgressIndicator()
            Spacer(Modifier.height(24.dp))
            Text(networkLabel(AppState.net), style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(8.dp))
            Text(
                "Zaproszenie zawiera Twój adres w sieci Tor. Przy pierwszym uruchomieniu " +
                    "jego przygotowanie może potrwać minutę lub dwie.",
                style = MaterialTheme.typography.bodyMedium,
                textAlign = TextAlign.Center,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
