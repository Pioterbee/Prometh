package io.github.pioterbee.prometh.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.ExperimentalFoundationApi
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
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.Notifications
import io.github.pioterbee.prometh.core.Contact
import io.github.pioterbee.prometh.core.ContactState
import io.github.pioterbee.prometh.core.Group
import io.github.pioterbee.prometh.core.GroupMember
import io.github.pioterbee.prometh.core.Message
import io.github.pioterbee.prometh.core.MessageStatus
import io.github.pioterbee.prometh.core.maxGroupMembers
import kotlinx.coroutines.launch

// ----------------------------------------------------------------------
// Lista grup na ekranie głównym
// ----------------------------------------------------------------------

@Composable
fun GroupRow(g: Group, revision: Int, onClick: () -> Unit) {
    val last = remember(g.id, revision) {
        runCatching { core.groupMessages(g.id).lastOrNull() }.getOrNull()
    }
    val subtitle = when {
        g.left -> "Nie należysz już do tej grupy"
        last == null -> "${g.memberCount} osób"
        last.system -> last.text
        last.outgoing -> "Ty: ${last.text}"
        else -> "${senderName(last.contactId)}: ${last.text}"
    }
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        GroupAvatar(g.name)
        Spacer(Modifier.width(16.dp))
        Column(Modifier.weight(1f)) {
            Text(g.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                subtitle,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            last?.let {
                Text(
                    formatTime(it.sentAt),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (g.unread > 0u) UnreadBadge(g.unread.toInt())
        }
    }
}

@Composable
fun UnreadBadge(count: Int) {
    Box(
        Modifier.clip(CircleShape).background(MaterialTheme.colorScheme.primary)
            .padding(horizontal = 8.dp, vertical = 2.dp),
    ) {
        Text(
            count.toString(),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onPrimary,
        )
    }
}

@Composable
fun GroupAvatar(name: String, size: Int = 44) {
    Box(
        Modifier.size(size.dp).clip(RoundedCornerShape((size / 3).dp))
            .background(MaterialTheme.colorScheme.tertiaryContainer),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            name.trim().take(1).uppercase(),
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onTertiaryContainer,
        )
    }
}

/** Nazwa nadawcy wiadomości grupowej — także członka, którego nie mam w kontaktach. */
fun senderName(contactId: Long): String =
    if (contactId == 0L) "Ty" else runCatching { core.contact(contactId).displayName }.getOrDefault("?")

// ----------------------------------------------------------------------
// Wybór osób (nowa grupa, dodawanie członków)
// ----------------------------------------------------------------------

@Composable
private fun PeoplePicker(
    candidates: List<Contact>,
    selected: MutableList<Long>,
    limit: Int,
    modifier: Modifier = Modifier,
) {
    if (candidates.isEmpty()) {
        Text(
            "Brak kontaktów do wybrania. Do grupy można dodać tylko osoby, które są już Twoimi kontaktami.",
            style = MaterialTheme.typography.bodyMedium,
            modifier = modifier.padding(16.dp),
        )
        return
    }
    LazyColumn(modifier) {
        items(candidates, key = { it.id }) { c ->
            val checked = c.id in selected
            Row(
                Modifier.fillMaxWidth()
                    .clickable {
                        if (checked) selected.remove(c.id) else if (selected.size < limit) selected.add(c.id)
                    }
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Checkbox(checked = checked, onCheckedChange = null)
                Spacer(Modifier.width(12.dp))
                Avatar(c.displayName, size = 36)
                Spacer(Modifier.width(12.dp))
                Text(c.displayName, Modifier.weight(1f))
                if (c.verified) {
                    Icon(
                        Icons.Default.CheckCircle,
                        contentDescription = "Zweryfikowany",
                        tint = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.size(16.dp),
                    )
                }
            }
        }
    }
}

/** Nowa grupa (US-8.1): nazwa i wybór kontaktów. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewGroupScreen(nav: Navigator) {
    val contacts = remember {
        runCatching { core.contacts().filter { it.state == ContactState.ACTIVE } }.getOrDefault(emptyList())
    }
    var name by remember { mutableStateOf("") }
    val selected = remember { mutableStateListOf<Long>() }
    var error by remember { mutableStateOf<String?>(null) }
    val limit = maxGroupMembers().toInt() - 1

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Nowa grupa") },
                navigationIcon = {
                    IconButton(onClick = { nav.back() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Wstecz")
                    }
                },
            )
        },
        bottomBar = {
            Surface(tonalElevation = 3.dp) {
                Column(Modifier.navigationBarsPadding().padding(16.dp)) {
                    error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                    Button(
                        enabled = name.isNotBlank() && selected.isNotEmpty(),
                        onClick = {
                            mutate { core.createGroup(name.trim(), selected.toList(), now()) }
                                .onSuccess { nav.replace(Screen.GroupChat(it)) }
                                .onFailure { error = it.userMessage() }
                        },
                        modifier = Modifier.fillMaxWidth(),
                    ) { Text("Utwórz grupę (${selected.size + 1} os.)") }
                }
            }
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            OutlinedTextField(
                value = name,
                onValueChange = { if (it.length <= 40) name = it; error = null },
                label = { Text("Nazwa grupy") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(16.dp),
            )
            Text(
                "Każda wiadomość jest szyfrowana osobno dla każdej osoby. Osoby, które się nie znają, " +
                    "otrzymają od Ciebie swoje klucze, żeby mogły pisać do siebie bezpośrednio.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp),
            )
            Text(
                "Wybierz osoby",
                style = MaterialTheme.typography.titleSmall,
                modifier = Modifier.padding(start = 16.dp, top = 16.dp, bottom = 4.dp),
            )
            PeoplePicker(contacts, selected, limit, Modifier.weight(1f))
        }
    }
}

// ----------------------------------------------------------------------
// Czat grupowy (US-8.3)
// ----------------------------------------------------------------------

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GroupChatScreen(nav: Navigator, groupId: String, focus: String? = null) {
    val revision = AppState.revision
    val group = remember(revision) { runCatching { core.group(groupId) }.getOrNull() }
    if (group == null) {
        LaunchedEffect(Unit) { nav.stack.removeAll { it is Screen.GroupChat || it is Screen.GroupInfo } }
        return
    }
    val messages = remember(revision) { runCatching { core.groupMessages(groupId) }.getOrDefault(emptyList()) }
    val names = remember(revision) {
        runCatching { core.groupMembers(groupId).associate { it.contactId to it.name } }.getOrDefault(emptyMap())
    }
    fun nameOf(id: Long) = names[id] ?: senderName(id)

    var draft by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var replyTo by remember { mutableStateOf<Message?>(null) }
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val context = LocalContext.current

    DisposableEffect(groupId) {
        AppState.openGroupId = groupId
        Notifications.cancelForGroup(context, groupId)
        onDispose { if (AppState.openGroupId == groupId) AppState.openGroupId = null }
    }
    LaunchedEffect(messages) {
        if (messages.any { !it.outgoing && it.status == MessageStatus.DELIVERED }) {
            mutate { core.markGroupRead(groupId) }
        }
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

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.clickable { nav.push(Screen.GroupInfo(groupId)) },
                    ) {
                        GroupAvatar(group.name, size = 36)
                        Spacer(Modifier.width(12.dp))
                        Column {
                            Text(group.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(
                                if (group.left) "Nie należysz już do tej grupy" else "${group.memberCount} osób",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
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
                    IconButton(onClick = { nav.push(Screen.GroupInfo(groupId)) }) {
                        Icon(Icons.Default.Info, contentDescription = "Informacje o grupie")
                    }
                },
            )
        },
        bottomBar = {
            if (!group.left) {
                Surface(tonalElevation = 3.dp) {
                    Column(Modifier.navigationBarsPadding().imePadding()) {
                        replyTo?.let { r ->
                            Row(
                                Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text(
                                        if (r.outgoing) "Odpowiedź na Twoją wiadomość" else "Odpowiedź: ${nameOf(r.contactId)}",
                                        style = MaterialTheme.typography.labelMedium,
                                        color = MaterialTheme.colorScheme.primary,
                                    )
                                    Text(r.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                                IconButton(onClick = { replyTo = null }) {
                                    Icon(Icons.Default.Close, contentDescription = "Anuluj odpowiedź")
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
                        Row(Modifier.fillMaxWidth().padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            OutlinedTextField(
                                value = draft,
                                onValueChange = { draft = it; error = null },
                                placeholder = { Text("Wiadomość do grupy") },
                                maxLines = 5,
                                modifier = Modifier.weight(1f),
                            )
                            IconButton(
                                enabled = draft.isNotBlank(),
                                onClick = {
                                    mutate { core.sendGroupText(groupId, draft, replyTo?.id, now()) }
                                        .onSuccess {
                                            draft = ""
                                            replyTo = null
                                        }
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
        val byId = remember(messages) { messages.withIndex().associateBy({ it.value.id }, { it }) }
        LazyColumn(
            state = listState,
            modifier = Modifier.fillMaxSize().padding(padding),
            verticalArrangement = Arrangement.spacedBy(6.dp),
            contentPadding = PaddingValues(12.dp),
        ) {
            itemsIndexed(messages, key = { _, m -> m.id }) { i, m ->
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
                val prev = messages.getOrNull(i - 1)
                val showName = !m.outgoing && (prev == null || prev.system || prev.contactId != m.contactId)
                val quoted = m.replyTo?.let { byId[it] }
                GroupBubble(
                    m = m,
                    sender = if (showName) nameOf(m.contactId) else null,
                    quotedText = quoted?.value?.let { q ->
                        (if (q.outgoing) "Ty" else nameOf(q.contactId)) + ": " + q.text
                    },
                    highlighted = m.id == highlighted,
                    canReply = !group.left,
                    onQuoteClick = { quoted?.index?.let { idx -> scope.launch { listState.animateScrollToItem(idx) } } },
                    onReply = { replyTo = m },
                    onError = { error = it },
                )
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun GroupBubble(
    m: Message,
    sender: String?,
    quotedText: String?,
    highlighted: Boolean,
    canReply: Boolean,
    onQuoteClick: () -> Unit,
    onReply: () -> Unit,
    onError: (String) -> Unit,
) {
    val mine = m.outgoing
    val context = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    var showDeliveries by remember { mutableStateOf(false) }
    var details by remember { mutableStateOf(false) }

    Box(Modifier.fillMaxWidth(), contentAlignment = if (mine) Alignment.CenterEnd else Alignment.CenterStart) {
        Column(horizontalAlignment = if (mine) Alignment.End else Alignment.Start) {
            sender?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.padding(start = 12.dp, bottom = 2.dp),
                )
            }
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
                                mine && m.status == MessageStatus.FAILED ->
                                    mutate { core.retryFailed(m.id, now()) }.onFailure { onError(it.userMessage()) }
                                mine -> showDeliveries = true
                            }
                        },
                        onLongClick = { menu = true },
                    )
                    .padding(horizontal = 12.dp, vertical = 8.dp),
            ) {
                if (quotedText != null) {
                    Text(
                        quotedText,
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
                Text(m.text, style = MaterialTheme.typography.bodyLarge)
                Row(Modifier.align(Alignment.End), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        formatTime(m.sentAt) + if (mine) "" else routeBadge(m.route),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (mine) {
                        Spacer(Modifier.width(4.dp))
                        val delivered = m.deliveredTo?.toInt() ?: 0
                        val total = m.recipients?.toInt() ?: 0
                        Text(
                            when {
                                m.status == MessageStatus.FAILED -> "nie wysłano — dotknij, aby ponowić"
                                total == 0 -> "✓"
                                delivered == 0 -> "🕓"
                                // „dostarczono do 2 z 3” (US-8.3)
                                else -> "✓ $delivered/$total"
                            },
                            style = MaterialTheme.typography.labelSmall,
                            color = if (m.status == MessageStatus.FAILED) MaterialTheme.colorScheme.error
                            else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }

            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                if (canReply) {
                    DropdownMenuItem(text = { Text("Odpowiedz") }, onClick = { menu = false; onReply() })
                }
                DropdownMenuItem(text = { Text("Kopiuj tekst") }, onClick = {
                    menu = false
                    context.getSystemService(ClipboardManager::class.java)
                        ?.setPrimaryClip(ClipData.newPlainText("Prometh", m.text))
                })
                if (mine) {
                    DropdownMenuItem(text = { Text("Do kogo dotarła") }, onClick = {
                        menu = false
                        showDeliveries = true
                    })
                }
                if (!mine) {
                    DropdownMenuItem(text = { Text("Szczegóły") }, onClick = {
                        menu = false
                        details = true
                    })
                }
                DropdownMenuItem(text = { Text("Usuń u mnie") }, onClick = {
                    menu = false
                    mutate { core.deleteMessage(m.id) }.onFailure { onError(it.userMessage()) }
                })
            }
        }
    }

    if (details) MessageDetailsDialog(m) { details = false }
    if (showDeliveries) {
        val list = remember(AppState.revision) {
            runCatching { core.groupMessageDeliveries(m.id) }.getOrDefault(emptyList())
        }
        AlertDialog(
            onDismissRequest = { showDeliveries = false },
            title = { Text("Dostarczenie") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (list.isEmpty()) Text("Nikogo poza Tobą nie było w grupie.")
                    list.forEach { d ->
                        Text((if (d.delivered) "✓ " else "🕓 ") + d.name)
                    }
                    if (list.any { !it.delivered }) {
                        Text(
                            "🕓 = jeszcze nie dotarła; wyślemy, gdy ta osoba będzie online.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            },
            confirmButton = { TextButton(onClick = { showDeliveries = false }) { Text("OK") } },
        )
    }
}

// ----------------------------------------------------------------------
// Informacje o grupie (US-8.2)
// ----------------------------------------------------------------------

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GroupInfoScreen(nav: Navigator, groupId: String) {
    val revision = AppState.revision
    val group = remember(revision) { runCatching { core.group(groupId) }.getOrNull() }
    if (group == null) {
        LaunchedEffect(Unit) { nav.stack.removeAll { it is Screen.GroupChat || it is Screen.GroupInfo } }
        return
    }
    val members = remember(revision) { runCatching { core.groupMembers(groupId) }.getOrDefault(emptyList()) }
    var name by remember(groupId) { mutableStateOf(group.name) }
    var error by remember { mutableStateOf<String?>(null) }
    var adding by remember { mutableStateOf(false) }
    var confirmLeave by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    val admin = group.iAmAdmin && !group.left

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Grupa") },
                navigationIcon = {
                    IconButton(onClick = { nav.back() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Wstecz")
                    }
                },
            )
        },
    ) { padding ->
        LazyColumn(Modifier.fillMaxSize().padding(padding), contentPadding = PaddingValues(vertical = 16.dp)) {
            item {
                Row(Modifier.padding(horizontal = 24.dp), verticalAlignment = Alignment.CenterVertically) {
                    GroupAvatar(group.name, size = 56)
                    Column(Modifier.padding(start = 16.dp)) {
                        Text(group.name, style = MaterialTheme.typography.titleLarge)
                        Text(
                            when {
                                group.left -> "Nie należysz już do tej grupy"
                                group.iAmAdmin -> "${group.memberCount} osób · jesteś administratorem"
                                else -> "${group.memberCount} osób"
                            },
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
            if (admin) {
                item {
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        OutlinedTextField(
                            value = name,
                            onValueChange = { if (it.length <= 40) name = it },
                            label = { Text("Nazwa grupy") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        TextButton(
                            enabled = name.isNotBlank() && name.trim() != group.name,
                            onClick = {
                                mutate { core.renameGroup(groupId, name.trim(), now()) }
                                    .onFailure { error = it.userMessage() }
                            },
                        ) { Text("Zapisz") }
                    }
                }
            }
            item {
                Text(
                    "Członkowie",
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.padding(start = 24.dp, top = 16.dp, bottom = 4.dp),
                )
                if (!group.left) {
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Avatar(core.profile().name, size = 36)
                        Spacer(Modifier.width(12.dp))
                        Text("Ty" + if (group.iAmAdmin) " · administrator" else "")
                    }
                }
            }
            items(members, key = { it.contactId }) { m ->
                MemberRow(
                    m = m,
                    canManage = admin,
                    onOpen = { nav.push(if (m.isContact) Screen.Chat(m.contactId) else Screen.ContactInfo(m.contactId)) },
                    onToggleAdmin = {
                        mutate { core.setGroupAdmin(groupId, m.contactId, !m.admin, now()) }
                            .onFailure { error = it.userMessage() }
                    },
                    onRemove = {
                        mutate { core.removeGroupMember(groupId, m.contactId, now()) }
                            .onFailure { error = it.userMessage() }
                    },
                )
            }
            item {
                Column(
                    Modifier.padding(horizontal = 24.dp, vertical = 16.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                    if (admin) {
                        OutlinedButton(onClick = { adding = true }, modifier = Modifier.fillMaxWidth()) {
                            Text("Dodaj osoby")
                        }
                    }
                    Text(
                        "Osoby oznaczone „tylko w grupie” nie są Twoimi kontaktami — przedstawił je " +
                            "administrator. Dotknij osoby, żeby porównać numer bezpieczeństwa.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    HorizontalDivider()
                    if (!group.left) {
                        OutlinedButton(onClick = { confirmLeave = true }, modifier = Modifier.fillMaxWidth()) {
                            Text("Opuść grupę", color = MaterialTheme.colorScheme.error)
                        }
                    }
                    OutlinedButton(onClick = { confirmDelete = true }, modifier = Modifier.fillMaxWidth()) {
                        Text("Usuń grupę z telefonu", color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }
    }

    if (adding) {
        val current = members.map { it.contactId }.toSet()
        val candidates = remember {
            runCatching {
                core.contacts().filter { it.state == ContactState.ACTIVE && it.id !in current }
            }.getOrDefault(emptyList())
        }
        val selected = remember { mutableStateListOf<Long>() }
        val limit = maxGroupMembers().toInt() - group.memberCount.toInt()
        AlertDialog(
            onDismissRequest = { adding = false },
            title = { Text("Dodaj osoby") },
            text = { PeoplePicker(candidates, selected, limit, Modifier.heightIn(max = 400.dp)) },
            confirmButton = {
                TextButton(enabled = selected.isNotEmpty(), onClick = {
                    adding = false
                    mutate { core.addGroupMembers(groupId, selected.toList(), now()) }
                        .onFailure { error = it.userMessage() }
                }) { Text("Dodaj") }
            },
            dismissButton = { TextButton(onClick = { adding = false }) { Text("Anuluj") } },
        )
    }
    if (confirmLeave) {
        AlertDialog(
            onDismissRequest = { confirmLeave = false },
            title = { Text("Opuścić „${group.name}”?") },
            text = { Text("Pozostali członkowie zobaczą, że wychodzisz. Historia zostanie na tym telefonie.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmLeave = false
                    mutate { core.leaveGroup(groupId, now()) }.onFailure { error = it.userMessage() }
                }) { Text("Opuść") }
            },
            dismissButton = { TextButton(onClick = { confirmLeave = false }) { Text("Anuluj") } },
        )
    }
    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Usunąć „${group.name}”?") },
            text = {
                Text(
                    (if (group.left) "" else "Najpierw opuścisz grupę. ") +
                        "Cała historia tej grupy zniknie z tego telefonu.",
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    mutate { core.deleteGroup(groupId, now()) }
                        .onSuccess { nav.stack.removeAll { it is Screen.GroupChat || it is Screen.GroupInfo } }
                        .onFailure { error = it.userMessage() }
                }) { Text("Usuń") }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Anuluj") } },
        )
    }
}

@Composable
private fun MemberRow(
    m: GroupMember,
    canManage: Boolean,
    onOpen: () -> Unit,
    onToggleAdmin: () -> Unit,
    onRemove: () -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onOpen).padding(horizontal = 24.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Avatar(m.name, size = 36)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(m.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (m.verified) {
                    Spacer(Modifier.width(4.dp))
                    Icon(
                        Icons.Default.CheckCircle,
                        contentDescription = "Zweryfikowany",
                        tint = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.size(14.dp),
                    )
                }
            }
            Text(
                listOfNotNull(
                    "administrator".takeIf { m.admin },
                    "tylko w grupie".takeIf { !m.isContact },
                    "łączenie…".takeIf { !m.connected },
                    nearbyLabel(m.contactId),
                ).joinToString(" · ").ifEmpty { "członek" },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (canManage) {
            Box {
                IconButton(onClick = { menu = true }) {
                    Icon(Icons.Default.MoreVert, contentDescription = "Opcje: ${m.name}")
                }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    DropdownMenuItem(
                        text = { Text(if (m.admin) "Odbierz uprawnienia administratora" else "Uczyń administratorem") },
                        onClick = { menu = false; onToggleAdmin() },
                    )
                    DropdownMenuItem(
                        text = { Text("Usuń z grupy", color = MaterialTheme.colorScheme.error) },
                        onClick = { menu = false; onRemove() },
                    )
                }
            }
        }
    }
}
