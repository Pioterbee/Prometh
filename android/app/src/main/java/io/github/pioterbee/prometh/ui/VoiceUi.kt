package io.github.pioterbee.prometh.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.Attachments
import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.Voice
import io.github.pioterbee.prometh.core.Message
import io.github.pioterbee.prometh.tr
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** Odtwarzacz wiadomości głosowej w dymku (US-3.6). */
@Composable
fun VoiceMessage(m: Message, canPlay: Boolean, onPlay: ((File) -> Unit) -> Unit) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val playing = Voice.Player.playingId == m.id
    val duration by produceState<Long?>(null, m.id, canPlay) {
        if (canPlay) {
            value = withContext(Dispatchers.IO) {
                runCatching { Voice.durationOf(Attachments.exportForViewing(context, core, m)) }.getOrNull()
            }
        }
    }
    LaunchedEffect(playing) {
        while (playing) {
            Voice.Player.tick()
            delay(200)
        }
    }
    val total = duration ?: 0L
    val position = if (playing) Voice.Player.positionMs else 0L
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.widthIn(min = 200.dp)) {
        IconButton(enabled = canPlay, onClick = { onPlay { f -> Voice.Player.toggle(m.id, f) } }) {
            Icon(
                if (playing) ExtraIcons.Pause else Icons.Default.PlayArrow,
                contentDescription = tr(
                    if (playing) R.string.voice_pause else R.string.voice_play,
                    Voice.formatDuration(total),
                ),
            )
        }
        Column(Modifier.weight(1f).padding(end = 4.dp)) {
            LinearProgressIndicator(
                progress = { if (total > 0) (position.toFloat() / total).coerceIn(0f, 1f) else 0f },
                modifier = Modifier.fillMaxWidth(),
            )
            Text(
                "🎤 " + if (playing) Voice.formatDuration(position) + " / " + Voice.formatDuration(total)
                else if (duration != null) Voice.formatDuration(total) else tr(R.string.voice_message),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
    }
}
