package io.github.pioterbee.prometh.ui

import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.core.SearchHit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** Wyszukiwanie w rozmowach (US-6.2) — lokalnie, w zaszyfrowanym indeksie. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SearchScreen(nav: Navigator) {
    var query by remember { mutableStateOf("") }
    var hits by remember { mutableStateOf<List<SearchHit>>(emptyList()) }
    val names = remember(AppState.revision) {
        runCatching { core.contacts().associate { it.id to it.displayName } }.getOrDefault(emptyMap())
    }
    val groupNames = remember(AppState.revision) {
        runCatching { core.groups().associate { it.id to it.name } }.getOrDefault(emptyMap())
    }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }

    // Szukamy chwilę po ostatnim naciśnięciu klawisza.
    LaunchedEffect(query, AppState.revision) {
        delay(250)
        hits = if (query.isBlank()) {
            emptyList()
        } else {
            withContext(Dispatchers.IO) { runCatching { core.search(query, 100u) }.getOrDefault(emptyList()) }
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    TextField(
                        value = query,
                        onValueChange = { query = it },
                        placeholder = { Text(tr(R.string.search_chats)) },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth().focusRequester(focus),
                    )
                },
                navigationIcon = {
                    IconButton(onClick = { nav.back() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr(R.string.back))
                    }
                },
            )
        },
    ) { padding ->
        if (query.isNotBlank() && hits.isEmpty()) {
            Box(Modifier.fillMaxSize().padding(padding).padding(32.dp), contentAlignment = Alignment.Center) {
                Text(tr(R.string.nothing_found), textAlign = TextAlign.Center)
            }
            return@Scaffold
        }
        LazyColumn(Modifier.fillMaxSize().padding(padding)) {
            items(hits, key = { it.messageId }) { h ->
                Column(
                    Modifier.fillMaxWidth()
                        .clickable {
                            val g = h.groupId
                            nav.push(
                                if (g != null) Screen.GroupChat(g, focus = h.messageId)
                                else Screen.Chat(h.contactId, focus = h.messageId),
                            )
                        }
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            h.groupId?.let { g ->
                                (groupNames[g] ?: tr(R.string.group)) + " · " + (if (h.outgoing) tr(R.string.you) else senderName(h.contactId))
                            } ?: ((if (h.outgoing) tr(R.string.you_to) else "") + (names[h.contactId] ?: "?")),
                            style = MaterialTheme.typography.titleSmall,
                            modifier = Modifier.weight(1f),
                        )
                        Text(
                            formatTime(h.sentAt),
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Text(h.snippet, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
                HorizontalDivider()
            }
        }
    }
}
