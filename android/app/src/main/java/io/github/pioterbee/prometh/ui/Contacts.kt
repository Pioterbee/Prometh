package io.github.pioterbee.prometh.ui

import io.github.pioterbee.prometh.Attachments
import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.core.Contact
import io.github.pioterbee.prometh.core.ContactState
import io.github.pioterbee.prometh.core.MessageStatus

/** Lista kontaktów — ekran główny. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ContactsScreen(nav: Navigator) {
    val revision = AppState.revision
    val contacts = remember(revision) { runCatching { core.contacts() }.getOrDefault(emptyList()) }
    val groups = remember(revision) { runCatching { core.groups() }.getOrDefault(emptyList()) }
    // Przypomnienie o kopii, gdy ostatnia ma ponad 30 dni (US-6.3).
    val needsBackup = remember(revision) {
        contacts.isNotEmpty() && runCatching { core.lastBackupAt() }.getOrNull()
            .let { it == null || now() - it > 30L * 24 * 60 * 60 * 1000 }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Text("Prometh")
                        Text(
                            networkLabel(AppState.net),
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                },
                actions = {
                    IconButton(onClick = { nav.push(Screen.Search) }) {
                        Icon(Icons.Default.Search, contentDescription = tr(R.string.search))
                    }
                    IconButton(onClick = { nav.push(Screen.Settings) }) {
                        Icon(Icons.Default.Settings, contentDescription = tr(R.string.settings))
                    }
                },
            )
        },
        floatingActionButton = {
            Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                if (contacts.any { it.state == ContactState.ACTIVE }) {
                    SmallFloatingActionButton(onClick = { nav.push(Screen.NewGroup) }) {
                        Text(tr(R.string.new_group), Modifier.padding(horizontal = 12.dp))
                    }
                }
                ExtendedFloatingActionButton(
                    onClick = { nav.push(Screen.AddContact) },
                    icon = { Icon(Icons.Default.Add, contentDescription = null) },
                    text = { Text(tr(R.string.add_contact)) },
                )
            }
        },
    ) { padding ->
        if (contacts.isEmpty() && groups.isEmpty()) {
            Box(Modifier.fillMaxSize().padding(padding).padding(32.dp), contentAlignment = Alignment.Center) {
                Text(
                    tr(R.string.no_contacts),
                    textAlign = TextAlign.Center,
                    style = MaterialTheme.typography.bodyLarge,
                )
            }
        } else {
            LazyColumn(Modifier.fillMaxSize().padding(padding)) {
                item { WatchersBanner(onReview = { nav.push(Screen.Settings) }) }
                if (needsBackup) {
                    item {
                        Text(
                            tr(R.string.no_backup_warning),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSecondaryContainer,
                            modifier = Modifier.fillMaxWidth()
                                .background(MaterialTheme.colorScheme.secondaryContainer)
                                .clickable { nav.push(Screen.Backup) }
                                .padding(16.dp),
                        )
                    }
                }
                if (groups.isNotEmpty()) {
                    item { SectionLabel(tr(R.string.groups)) }
                    items(groups, key = { "g" + it.id }) { g ->
                        GroupRow(g, revision) { nav.push(Screen.GroupChat(g.id)) }
                        HorizontalDivider()
                    }
                    if (contacts.isNotEmpty()) item { SectionLabel(tr(R.string.contacts)) }
                }
                items(contacts, key = { it.id }) { c ->
                    ContactRow(c, revision) { nav.push(Screen.Chat(c.id)) }
                    HorizontalDivider()
                }
            }
        }
    }
}

@Composable
private fun ContactRow(c: Contact, revision: Int, onClick: () -> Unit) {
    val last = remember(c.id, revision) {
        runCatching { core.messages(c.id).lastOrNull() }.getOrNull()
    }
    val unread = remember(c.id, revision) {
        runCatching {
            core.messages(c.id).count { !it.outgoing && it.status == MessageStatus.DELIVERED }
        }.getOrDefault(0)
    }
    val subtitle = when (c.state) {
        ContactState.PENDING_APPROVAL -> tr(R.string.contact_request_tap)
        ContactState.AWAITING_ACCEPTANCE -> tr(R.string.waiting_connection)
        ContactState.BLOCKED -> tr(R.string.blocked)
        ContactState.GROUP_ONLY -> tr(R.string.group_member)
        ContactState.ACTIVE -> when {
            c.renewingSession -> tr(R.string.renewing)
            else -> last?.let {
                (if (it.outgoing) tr(R.string.you_prefix) else "") + (it.attachment?.let { a -> Attachments.label(a) } ?: it.text)
            } ?: tr(R.string.no_messages)
        }
    }

    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Avatar(c.displayName)
        Spacer(Modifier.width(16.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    c.displayName,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (c.verified) {
                    Spacer(Modifier.width(4.dp))
                    Icon(
                        Icons.Default.CheckCircle,
                        contentDescription = tr(R.string.verified),
                        tint = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.size(16.dp),
                    )
                }
            }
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
            if (unread > 0) {
                Box(
                    Modifier.clip(CircleShape).background(MaterialTheme.colorScheme.primary)
                        .padding(horizontal = 8.dp, vertical = 2.dp),
                ) {
                    Text(
                        unread.toString(),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onPrimary,
                    )
                }
            }
        }
    }
}

@Composable
private fun SectionLabel(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = 16.dp, top = 12.dp, bottom = 4.dp),
    )
}

@Composable
fun Avatar(name: String, size: Int = 44) {
    Box(
        Modifier.size(size.dp).clip(CircleShape).background(MaterialTheme.colorScheme.primaryContainer),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            name.trim().take(1).uppercase(),
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onPrimaryContainer,
        )
    }
}
