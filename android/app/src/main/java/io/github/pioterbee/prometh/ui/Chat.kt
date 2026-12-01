package io.github.pioterbee.prometh.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Info
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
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
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.platform.LocalContext
import io.github.pioterbee.prometh.Notifications
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.core.Contact
import io.github.pioterbee.prometh.core.ContactState
import io.github.pioterbee.prometh.core.Message
import io.github.pioterbee.prometh.core.MessageStatus

/** Rozmowa z kontaktem (US-3.1–3.3). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatScreen(nav: Navigator, contactId: Long) {
    val revision = AppState.revision
    val contact = remember(revision) { runCatching { core.contact(contactId) }.getOrNull() }
    if (contact == null) {
        LaunchedEffect(Unit) { nav.back() }
        return
    }
    val messages = remember(revision) { runCatching { core.messages(contactId) }.getOrDefault(emptyList()) }
    var draft by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    val listState = rememberLazyListState()

    val context = LocalContext.current
    DisposableEffect(contactId) {
        AppState.openChatId = contactId
        Notifications.cancelForContact(context, contactId)
        onDispose { if (AppState.openChatId == contactId) AppState.openChatId = null }
    }

    // Otwarta rozmowa = przeczytane wiadomości.
    LaunchedEffect(messages) {
        val unread = messages.filter { !it.outgoing && it.status == MessageStatus.DELIVERED }.map { it.id }
        if (unread.isNotEmpty()) mutate { core.markRead(contactId, unread, now()) }
        if (messages.isNotEmpty()) listState.animateScrollToItem(messages.lastIndex)
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.clickable { nav.push(Screen.ContactInfo(contactId)) },
                    ) {
                        Avatar(contact.displayName, size = 36)
                        Spacer(Modifier.width(12.dp))
                        Column {
                            Text(contact.displayName)
                            availability(contact)?.let {
                                Text(
                                    it,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                        if (contact.verified) {
                            Spacer(Modifier.width(4.dp))
                            Icon(
                                Icons.Default.CheckCircle,
                                contentDescription = "Zweryfikowany",
                                tint = MaterialTheme.colorScheme.primary,
                                modifier = Modifier.size(16.dp),
                            )
                        }
                    }
                },
                navigationIcon = {
                    IconButton(onClick = { nav.back() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Wstecz")
                    }
                },
                actions = {
                    IconButton(onClick = { nav.push(Screen.ContactInfo(contactId)) }) {
                        Icon(Icons.Default.Info, contentDescription = "Informacje o kontakcie")
                    }
                },
            )
        },
        bottomBar = {
            if (contact.state == ContactState.ACTIVE || contact.state == ContactState.AWAITING_ACCEPTANCE) {
                Surface(tonalElevation = 3.dp) {
                    Column(Modifier.navigationBarsPadding().imePadding()) {
                        error?.let {
                            Text(
                                it,
                                color = MaterialTheme.colorScheme.error,
                                style = MaterialTheme.typography.bodySmall,
                                modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                            )
                        }
                        Row(
                            Modifier.fillMaxWidth().padding(8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            OutlinedTextField(
                                value = draft,
                                onValueChange = { draft = it; error = null },
                                placeholder = { Text("Wiadomość") },
                                maxLines = 5,
                                modifier = Modifier.weight(1f),
                            )
                            IconButton(
                                enabled = draft.isNotBlank(),
                                onClick = {
                                    mutate { core.sendText(contactId, draft, null, now()) }
                                        .onSuccess { draft = "" }
                                        .onFailure { error = it.userMessage() }
                                },
                            ) {
                                Icon(Icons.AutoMirrored.Filled.Send, contentDescription = "Wyślij")
                            }
                        }
                    }
                }
            }
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            StateBanner(contact)
            LazyColumn(
                state = listState,
                modifier = Modifier.weight(1f).fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(6.dp),
                contentPadding = androidx.compose.foundation.layout.PaddingValues(12.dp),
            ) {
                items(messages, key = { it.id }) { m -> Bubble(m, contact) }
            }
        }
    }
}

@Composable
private fun StateBanner(contact: Contact) {
    when (contact.state) {
        ContactState.PENDING_APPROVAL -> Card(
            Modifier.fillMaxWidth().padding(12.dp),
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.secondaryContainer),
        ) {
            Column(Modifier.padding(16.dp)) {
                Text(
                    "${contact.name} chce dodać Cię do kontaktów.",
                    style = MaterialTheme.typography.titleSmall,
                )
                Text(
                    "Zaakceptuj tylko, jeśli znasz tę osobę. Po akceptacji porównajcie numer bezpieczeństwa.",
                    style = MaterialTheme.typography.bodySmall,
                )
                Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = { mutate { core.approveContact(contact.id, now()) } }) { Text("Akceptuj") }
                    OutlinedButton(onClick = { mutate { core.rejectContact(contact.id) } }) { Text("Odrzuć") }
                }
            }
        }
        ContactState.AWAITING_ACCEPTANCE -> InfoBanner(
            "Łączenie z ${contact.name}… Wiadomości zostaną wysłane, gdy kontakt " +
                "będzie online i potwierdzi znajomość.",
        )
        ContactState.BLOCKED -> InfoBanner("Ten kontakt jest zablokowany.")
        ContactState.ACTIVE -> if (contact.renewingSession) {
            InfoBanner(
                "Odnawianie szyfrowania z ${contact.name} po przeniesieniu konta. " +
                    "Wiadomości wyślą się automatycznie, gdy kontakt będzie online.",
            )
        }
    }
}

@Composable
private fun InfoBanner(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.fillMaxWidth()
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .padding(horizontal = 16.dp, vertical = 8.dp),
    )
}

@Composable
private fun Bubble(m: Message, contact: Contact) {
    val mine = m.outgoing
    Box(Modifier.fillMaxWidth(), contentAlignment = if (mine) Alignment.CenterEnd else Alignment.CenterStart) {
        Column(
            Modifier.widthIn(max = 300.dp)
                .clip(RoundedCornerShape(16.dp))
                .background(
                    if (mine) MaterialTheme.colorScheme.primaryContainer
                    else MaterialTheme.colorScheme.surfaceVariant,
                )
                .clickable(enabled = mine && m.status == MessageStatus.FAILED) {
                    mutate { core.retryFailed(m.id, now()) }
                }
                .padding(horizontal = 12.dp, vertical = 8.dp),
        ) {
            Text(m.text, style = MaterialTheme.typography.bodyLarge)
            Row(Modifier.align(Alignment.End), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    formatTime(m.sentAt),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (mine) {
                    Spacer(Modifier.width(4.dp))
                    Text(
                        when (m.status) {
                            MessageStatus.PENDING ->
                                if (isReachable(contact)) "🕓" else "🕓 dotrze, gdy ${contact.displayName} będzie online"
                            MessageStatus.DELIVERED -> "✓"
                            MessageStatus.READ -> "✓✓"
                            MessageStatus.FAILED -> "nie wysłano — dotknij, aby ponowić"
                        },
                        style = MaterialTheme.typography.labelSmall,
                        color = if (m.status == MessageStatus.FAILED) MaterialTheme.colorScheme.error
                        else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}
