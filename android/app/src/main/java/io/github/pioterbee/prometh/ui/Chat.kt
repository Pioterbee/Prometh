package io.github.pioterbee.prometh.ui

import io.github.pioterbee.prometh.Voice
import androidx.compose.material.icons.filled.Delete
import androidx.core.content.ContextCompat
import android.content.pm.PackageManager
import android.Manifest
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
import android.content.ClipData
import android.content.ClipboardManager
import android.graphics.Bitmap
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Info
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.Attachments
import io.github.pioterbee.prometh.Notifications
import io.github.pioterbee.prometh.core.Contact
import io.github.pioterbee.prometh.core.ContactState
import io.github.pioterbee.prometh.core.Message
import io.github.pioterbee.prometh.core.MessageStatus
import io.github.pioterbee.prometh.core.allowedReactions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** Rozmowa z kontaktem (US-3.1–3.5). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatScreen(nav: Navigator, contactId: Long, focus: String? = null) {
    val revision = AppState.revision
    val contact = remember(revision) { runCatching { core.contact(contactId) }.getOrNull() }
    if (contact == null) {
        LaunchedEffect(Unit) { nav.back() }
        return
    }
    val messages = remember(revision) { runCatching { core.messages(contactId) }.getOrDefault(emptyList()) }
    var draft by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var replyTo by remember { mutableStateOf<Message?>(null) }
    var sending by remember { mutableStateOf(false) }
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val context = LocalContext.current

    DisposableEffect(contactId) {
        AppState.openChatId = contactId
        Notifications.cancelForContact(context, contactId)
        onDispose { if (AppState.openChatId == contactId) AppState.openChatId = null }
    }

    // Otwarta rozmowa = przeczytane wiadomości (pliki — dopiero gdy dotarły w całości).
    LaunchedEffect(messages) {
        val unread = messages.filter {
            !it.outgoing && it.status == MessageStatus.DELIVERED && (it.attachment?.complete ?: true)
        }.map { it.id }
        if (unread.isNotEmpty()) mutate { core.markRead(contactId, unread, now()) }
    }
    var highlighted by remember { mutableStateOf(focus) }
    LaunchedEffect(messages.size) {
        if (messages.isEmpty()) return@LaunchedEffect
        val target = highlighted?.let { id -> messages.indexOfFirst { it.id == id } }?.takeIf { it >= 0 }
        listState.animateScrollToItem(target ?: messages.lastIndex)
    }
    LaunchedEffect(highlighted) {
        if (highlighted != null) {
            kotlinx.coroutines.delay(2500)
            highlighted = null
        }
    }

    // Znikające wiadomości: sprzątanie co kilka sekund, gdy coś ma czas wygaśnięcia.
    val hasExpiring = messages.any { it.expiresAt != null }
    LaunchedEffect(hasExpiring) {
        while (hasExpiring) {
            kotlinx.coroutines.delay(5000)
            val removed = withContext(Dispatchers.IO) { runCatching { core.purgeExpired(now()) }.getOrDefault(0u) }
            if (removed > 0u) AppState.changed()
        }
    }

    // Wiadomość głosowa (US-3.6).
    var recorder by remember { mutableStateOf<Voice.Recorder?>(null) }
    var recordedMs by remember { mutableStateOf(0L) }
    var recordingFull by remember { mutableStateOf(false) }
    LaunchedEffect(recorder) {
        while (recorder != null) {
            recordedMs = recorder?.elapsedMs ?: 0L
            kotlinx.coroutines.delay(200)
        }
    }
    DisposableEffect(Unit) {
        onDispose {
            recorder?.cancel()
            Voice.Player.stop()
        }
    }
    fun startRecording() {
        Voice.Player.stop()
        val r = Voice.Recorder(context) { recordingFull = true }
        runCatching { r.start() }
            .onSuccess {
                recordingFull = false
                recordedMs = 0
                recorder = r
                error = null
            }
            .onFailure { error = tr(R.string.voice_mic_unavailable) }
    }
    fun sendRecording() {
        val r = recorder ?: return
        recorder = null
        val reply = replyTo?.id
        sending = true
        scope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    val rec = r.finish() ?: return@runCatching false
                    try {
                        core.sendFile(contactId, rec.file.absolutePath, rec.name, rec.mime, "", reply, now())
                    } finally {
                        rec.file.delete() // nagranie jest już w zaszyfrowanej bazie
                    }
                    true
                }
            }
            sending = false
            result.onSuccess { sent ->
                if (sent) {
                    replyTo = null
                    AppState.changed()
                    io.github.pioterbee.prometh.PromethApp.instance.flush()
                } else {
                    error = tr(R.string.voice_too_short)
                }
            }.onFailure { error = it.userMessage() }
        }
    }
    val askMic = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) startRecording() else error = tr(R.string.voice_mic_permission)
    }

    // Wybór pliku lub zdjęcia (US-3.4).
    val pickFile = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        sending = true
        error = null
        val caption = draft.trim()
        val reply = replyTo?.id
        scope.launch {
            val r = withContext(Dispatchers.IO) {
                runCatching {
                    val p = Attachments.prepare(context, uri)
                    try {
                        core.sendFile(contactId, p.file.absolutePath, p.name, p.mime, caption, reply, now())
                    } finally {
                        p.file.delete() // treść jest już w zaszyfrowanej bazie
                    }
                }
            }
            sending = false
            r.onSuccess {
                draft = ""
                replyTo = null
                AppState.changed()
                io.github.pioterbee.prometh.PromethApp.instance.flush()
            }.onFailure { error = if (it is Attachments.TooLarge) it.message else it.userMessage() }
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.clickable(onClickLabel = tr(R.string.contact_info)) { nav.push(Screen.ContactInfo(contactId)) },
                    ) {
                        Avatar(contact.displayName, size = 36)
                        Spacer(Modifier.width(12.dp))
                        Column {
                            Text(
                                contact.displayName +
                                    if (contact.disappearSecs > 0u) " ⏱" else "",
                            )
                            (nearbyLabel(contactId) ?: availability(contact))?.let {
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
                                contentDescription = tr(R.string.verified),
                                tint = MaterialTheme.colorScheme.primary,
                                modifier = Modifier.size(16.dp),
                            )
                        }
                    }
                },
                navigationIcon = {
                    IconButton(onClick = { nav.back() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr(R.string.back))
                    }
                },
                actions = {
                    IconButton(onClick = { nav.push(Screen.ContactInfo(contactId)) }) {
                        Icon(Icons.Default.Info, contentDescription = tr(R.string.contact_info))
                    }
                },
            )
        },
        bottomBar = {
            if (contact.state == ContactState.ACTIVE || contact.state == ContactState.AWAITING_ACCEPTANCE) {
                Surface(tonalElevation = 3.dp) {
                    Column(Modifier.navigationBarsPadding().imePadding()) {
                        replyTo?.let { r ->
                            Row(
                                Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text(
                                        if (r.outgoing) tr(R.string.reply_to_you) else tr(R.string.reply_to_name, contact.displayName),
                                        style = MaterialTheme.typography.labelMedium,
                                        color = MaterialTheme.colorScheme.primary,
                                    )
                                    Text(snippet(r), maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                                IconButton(onClick = { replyTo = null }) {
                                    Icon(Icons.Default.Close, contentDescription = tr(R.string.cancel_reply))
                                }
                            }
                        }
                        error?.let {
                            Text(
                                it,
                                color = MaterialTheme.colorScheme.error,
                                style = MaterialTheme.typography.bodySmall,
                                modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                            )
                        }
                        if (sending) LinearProgressIndicator(Modifier.fillMaxWidth())
                        if (recorder != null) Row(
                            Modifier.fillMaxWidth().padding(8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            IconButton(onClick = { recorder?.cancel(); recorder = null }) {
                                Icon(Icons.Default.Delete, contentDescription = tr(R.string.voice_cancel))
                            }
                            Text(
                                (if (recordingFull) "■ " else "● ") + Voice.formatDuration(recordedMs) +
                                    " / " + Voice.formatDuration(Voice.MAX_MS.toLong()),
                                color = MaterialTheme.colorScheme.error,
                                modifier = Modifier.weight(1f).padding(start = 8.dp).semantics {
                                    contentDescription = tr(R.string.voice_recording, Voice.formatDuration(recordedMs))
                                },
                            )
                            IconButton(onClick = { sendRecording() }) {
                                Icon(Icons.AutoMirrored.Filled.Send, contentDescription = tr(R.string.voice_send))
                            }
                        } else Row(
                            Modifier.fillMaxWidth().padding(8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            IconButton(enabled = !sending, onClick = { pickFile.launch("*/*") }) {
                                Icon(Icons.Default.Add, contentDescription = tr(R.string.attach))
                            }
                            OutlinedTextField(
                                value = draft,
                                onValueChange = { draft = it; error = null },
                                placeholder = { Text(tr(R.string.message_hint)) },
                                maxLines = 5,
                                modifier = Modifier.weight(1f),
                            )
                            if (draft.isBlank() && contact.state == ContactState.ACTIVE) {
                                IconButton(enabled = !sending, onClick = {
                                    val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) ==
                                        PackageManager.PERMISSION_GRANTED
                                    if (granted) startRecording() else askMic.launch(Manifest.permission.RECORD_AUDIO)
                                }) {
                                    Icon(ExtraIcons.Mic, contentDescription = tr(R.string.voice_record))
                                }
                            } else IconButton(
                                enabled = draft.isNotBlank() && !sending,
                                onClick = {
                                    mutate { core.sendText(contactId, draft, replyTo?.id, now()) }
                                        .onSuccess {
                                            draft = ""
                                            replyTo = null
                                        }
                                        .onFailure { error = it.userMessage() }
                                },
                            ) {
                                Icon(Icons.AutoMirrored.Filled.Send, contentDescription = tr(R.string.send))
                            }
                        }
                    }
                }
            }
        },
    ) { padding ->
        val byId = remember(messages) { messages.withIndex().associateBy({ it.value.id }, { it }) }
        Column(Modifier.fillMaxSize().padding(padding)) {
            StateBanner(contact)
            LazyColumn(
                state = listState,
                modifier = Modifier.weight(1f).fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(6.dp),
                contentPadding = PaddingValues(12.dp),
            ) {
                itemsIndexed(messages, key = { _, m -> m.id }) { _, m ->
                    if (m.system) {
                        Text(
                            m.text,
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
                        )
                        return@itemsIndexed
                    }
                    val quoted = m.replyTo?.let { byId[it] }
                    Bubble(
                        m = m,
                        contact = contact,
                        highlighted = m.id == highlighted,
                        quoted = quoted?.value,
                        onQuoteClick = { quoted?.index?.let { i -> scope.launch { listState.animateScrollToItem(i) } } },
                        onReply = { replyTo = m },
                        onError = { error = it },
                    )
                }
            }
        }
    }
}

private fun snippet(m: Message): String {
    val att = m.attachment
    return when {
        att != null && m.text.isNotBlank() -> Attachments.label(att) + ": " + m.text
        att != null -> Attachments.label(att)
        else -> m.text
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
                    tr(R.string.contact_request_banner, contact.name),
                    style = MaterialTheme.typography.titleSmall,
                )
                Text(
                    tr(R.string.accept_hint),
                    style = MaterialTheme.typography.bodySmall,
                )
                Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = { mutate { core.approveContact(contact.id, now()) } }) { Text(tr(R.string.accept)) }
                    OutlinedButton(onClick = { mutate { core.rejectContact(contact.id) } }) { Text(tr(R.string.decline)) }
                }
            }
        }
        ContactState.AWAITING_ACCEPTANCE -> InfoBanner(
            tr(R.string.chat_connecting, contact.name),
        )
        ContactState.BLOCKED -> InfoBanner(tr(R.string.contact_blocked))
        ContactState.GROUP_ONLY -> InfoBanner(
            tr(R.string.chat_group_member_only, contact.name),
        )
        ContactState.ACTIVE -> if (contact.renewingSession) {
            InfoBanner(
                tr(R.string.chat_renewing, contact.name),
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

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Bubble(
    m: Message,
    contact: Contact,
    highlighted: Boolean,
    quoted: Message?,
    onQuoteClick: () -> Unit,
    onReply: () -> Unit,
    onError: (String) -> Unit,
) {
    val mine = m.outgoing
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var menu by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    var details by remember { mutableStateOf(false) }
    var pendingSave by remember { mutableStateOf<File?>(null) }
    val att = m.attachment
    val canOpen = att != null && (mine || att.complete)
    val isImage = att != null && att.mime.startsWith("image/")

    val saveFile = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument(att?.mime ?: "application/octet-stream"),
    ) { dest: Uri? ->
        val f = pendingSave
        pendingSave = null
        if (dest != null && f != null) {
            scope.launch(Dispatchers.IO) { runCatching { Attachments.saveTo(context, f, dest) } }
        }
    }

    fun withFile(action: (File) -> Unit) {
        scope.launch {
            val f = withContext(Dispatchers.IO) {
                runCatching { Attachments.exportForViewing(context, core, m) }
            }
            f.onSuccess(action).onFailure { onError(it.userMessage()) }
        }
    }

    Box(Modifier.fillMaxWidth(), contentAlignment = if (mine) Alignment.CenterEnd else Alignment.CenterStart) {
        Column(horizontalAlignment = if (mine) Alignment.End else Alignment.Start) {
            Column(
                Modifier.widthIn(max = 300.dp)
                    .clip(RoundedCornerShape(16.dp))
                    .background(
                        when {
                            highlighted -> MaterialTheme.colorScheme.tertiaryContainer
                            mine -> MaterialTheme.colorScheme.primaryContainer
                            else -> MaterialTheme.colorScheme.surfaceVariant
                        },
                    )
                    .combinedClickable(
                        onClick = {
                            when {
                                mine && m.status == MessageStatus.FAILED -> mutate { core.retryFailed(m.id, now()) }
                                canOpen && Voice.isAudio(att!!) -> withFile { f ->
                                    runCatching { Voice.Player.toggle(m.id, f) }.onFailure { onError(it.userMessage()) }
                                }
                                canOpen -> withFile { f ->
                                    if (!Attachments.open(context, f, att!!.mime)) {
                                        onError(tr(R.string.no_app_for_file))
                                    }
                                }
                            }
                        },
                        onLongClick = { menu = true },
                        onLongClickLabel = tr(R.string.a11y_message_options),
                    )
                    .padding(horizontal = 12.dp, vertical = 8.dp),
            ) {
                if (quoted != null) {
                    Text(
                        snippet(quoted),
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.6f))
                            .clickable(onClick = onQuoteClick)
                            .padding(8.dp),
                    )
                    Spacer(Modifier.size(6.dp))
                }
                if (att != null) {
                    if (isImage && canOpen) {
                        val thumb by produceState<Bitmap?>(null, m.id, att.complete) {
                            value = withContext(Dispatchers.IO) {
                                runCatching { Attachments.thumbnail(context, core, m) }.getOrNull()
                            }
                        }
                        thumb?.let {
                            Image(
                                it.asImageBitmap(),
                                contentDescription = att.name,
                                contentScale = ContentScale.Crop,
                                modifier = Modifier.fillMaxWidth().heightIn(max = 280.dp)
                                    .clip(RoundedCornerShape(10.dp)),
                            )
                        } ?: Text("🖼 ${att.name}")
                    } else if (Voice.isAudio(att)) {
                        VoiceMessage(m, canOpen) { play ->
                            withFile { f -> runCatching { play(f) }.onFailure { onError(it.userMessage()) } }
                        }
                    } else {
                        Text("📎 ${att.name}", style = MaterialTheme.typography.titleSmall)
                        Text(
                            Attachments.formatSize(att.size.toLong()),
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    val inProgress = (mine && m.status == MessageStatus.PENDING) || (!mine && !att.complete)
                    if (inProgress && att.chunkCount.toInt() > 0) {
                        val fraction = att.chunksDone.toFloat() / att.chunkCount.toFloat()
                        LinearProgressIndicator(
                            progress = { fraction },
                            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
                        )
                        Text(
                            (if (mine) tr(R.string.sending_prefix) else tr(R.string.receiving_prefix)) + "${(fraction * 100).toInt()}%",
                            style = MaterialTheme.typography.labelSmall,
                        )
                    }
                    if (m.text.isNotBlank()) Spacer(Modifier.size(4.dp))
                }
                if (m.text.isNotBlank()) Text(m.text, style = MaterialTheme.typography.bodyLarge)
                Row(Modifier.align(Alignment.End), verticalAlignment = Alignment.CenterVertically) {
                    m.expiresAt?.let { exp ->
                        Text(
                            "⏱ " + remaining(exp) + " ",
                            modifier = Modifier.semantics {
                                contentDescription = tr(R.string.a11y_disappears_in, remaining(exp))
                            },
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Text(
                        formatTime(m.sentAt) + routeBadge(m.route),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (mine) {
                        Spacer(Modifier.width(4.dp))
                        Text(
                            when (m.status) {
                                MessageStatus.PENDING ->
                                    if (isReachable(contact) || AppState.nearby.containsKey(contact.id)) "🕓"
                                    else tr(R.string.arrives_when_online, contact.displayName)
                                MessageStatus.DELIVERED -> "✓"
                                MessageStatus.READ -> "✓✓"
                                MessageStatus.FAILED -> tr(R.string.not_sent_retry)
                            },
                            modifier = Modifier.semantics {
                                contentDescription = when (m.status) {
                                    MessageStatus.PENDING -> tr(R.string.status_pending)
                                    MessageStatus.DELIVERED -> tr(R.string.status_delivered)
                                    MessageStatus.READ -> tr(R.string.status_read)
                                    MessageStatus.FAILED -> tr(R.string.not_sent_retry)
                                }
                            },
                            style = MaterialTheme.typography.labelSmall,
                            color = if (m.status == MessageStatus.FAILED) MaterialTheme.colorScheme.error
                            else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
            if (m.reactions.isNotEmpty()) {
                Text(
                    m.reactions.joinToString(" ") { it.emoji },
                    modifier = Modifier.padding(horizontal = 8.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(MaterialTheme.colorScheme.surfaceVariant)
                        .padding(horizontal = 6.dp, vertical = 2.dp),
                )
            }

            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                if (contact.state == ContactState.ACTIVE) {
                    val mineReaction = m.reactions.firstOrNull { it.fromMe }?.emoji
                    Row(Modifier.padding(horizontal = 8.dp)) {
                        allowedReactions().forEach { e ->
                            TextButton(onClick = {
                                menu = false
                                // Ta sama reakcja drugi raz = usunięcie.
                                mutate { core.react(contact.id, m.id, if (e == mineReaction) "" else e, now()) }
                                    .onFailure { onError(it.userMessage()) }
                            }) { Text(e, style = MaterialTheme.typography.titleLarge) }
                        }
                    }
                    DropdownMenuItem(text = { Text(tr(R.string.reply)) }, onClick = { menu = false; onReply() })
                }
                if (m.text.isNotBlank()) {
                    DropdownMenuItem(text = { Text(tr(R.string.copy_text)) }, onClick = {
                        menu = false
                        context.getSystemService(ClipboardManager::class.java)
                            ?.setPrimaryClip(ClipData.newPlainText("Prometh", m.text))
                    })
                }
                DropdownMenuItem(text = { Text(tr(R.string.details)) }, onClick = {
                    menu = false
                    details = true
                })
                DropdownMenuItem(text = { Text(tr(R.string.delete_for_me)) }, onClick = {
                    menu = false
                    confirmDelete = true
                })
                if (canOpen) {
                    DropdownMenuItem(text = { Text(tr(R.string.save_to_phone)) }, onClick = {
                        menu = false
                        withFile { f ->
                            pendingSave = f
                            saveFile.launch(att!!.name)
                        }
                    })
                }
            }
        }
    }

    if (details) MessageDetailsDialog(m) { details = false }
    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text(tr(R.string.delete_message_q)) },
            text = {
                Text(
                    tr(
                        if (att != null) R.string.delete_message_file_info else R.string.delete_message_info,
                        contact.displayName,
                    ),
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    mutate { core.deleteMessage(m.id) }.onFailure { onError(it.userMessage()) }
                }) { Text(tr(R.string.delete)) }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text(tr(R.string.cancel)) } },
        )
    }
}

/** Czas do zniknięcia wiadomości, np. „4 min”, „23 godz.”. */
private fun remaining(expiresAt: Long): String {
    val s = ((expiresAt - now()) / 1000).coerceAtLeast(0)
    return when {
        s < 60 -> tr(R.string.remaining_s, s)
        s < 3600 -> tr(R.string.remaining_min, s / 60)
        s < 86_400 -> tr(R.string.remaining_h, s / 3600)
        else -> tr(R.string.remaining_d, s / 86_400)
    }
}
