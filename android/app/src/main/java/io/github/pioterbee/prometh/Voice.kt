package io.github.pioterbee.prometh

import android.content.Context
import android.media.MediaMetadataRetriever
import android.media.MediaPlayer
import android.media.MediaRecorder
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.pioterbee.prometh.core.Attachment
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Wiadomości głosowe (US-3.6): nagranie do 5 minut wysyłane jak plik —
 * tym samym szyfrowaniem end-to-end, w częściach, z ponawianiem.
 *
 * Kodek: Opus w kontenerze Ogg (Android 10+), na starszych AAC w MP4.
 * Nagranie powstaje w katalogu podręcznym i jest usuwane zaraz po zapisaniu
 * w zaszyfrowanej bazie albo po anulowaniu.
 */
object Voice {
    const val MAX_MS = 5 * 60_000
    private const val PREFIX = "voice-"
    private const val DIR = "nagrania"

    /** Czy załącznik jest nagraniem dźwiękowym (odtwarzany w rozmowie). */
    fun isAudio(att: Attachment): Boolean = att.mime.startsWith("audio/")

    /** „1:05” */
    fun formatDuration(ms: Long): String {
        val s = (ms / 1000).coerceAtLeast(0)
        return "%d:%02d".format(s / 60, s % 60)
    }

    data class Recording(val file: File, val name: String, val mime: String, val durationMs: Long)

    /** Nagrywanie mikrofonem. Jeden obiekt — jedno nagranie. */
    class Recorder(private val context: Context, private val onMaxReached: () -> Unit) {
        private val opus = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q
        private val mime = if (opus) "audio/ogg" else "audio/mp4"
        private val ext = if (opus) ".ogg" else ".m4a"
        private val file: File
        private var recorder: MediaRecorder? = null
        private var startedAt = 0L
        private var stoppedAt = 0L

        init {
            val dir = File(context.cacheDir, DIR).apply { mkdirs() }
            file = File.createTempFile("nagranie", ext, dir)
        }

        /** Rzuca wyjątek, jeśli mikrofon jest niedostępny. */
        fun start() {
            @Suppress("DEPRECATION")
            val r = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) MediaRecorder(context) else MediaRecorder()
            try {
                r.setAudioSource(MediaRecorder.AudioSource.MIC)
                if (opus) {
                    r.setOutputFormat(MediaRecorder.OutputFormat.OGG)
                    r.setAudioEncoder(MediaRecorder.AudioEncoder.OPUS)
                    r.setAudioSamplingRate(48_000)
                } else {
                    r.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4)
                    r.setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
                    r.setAudioSamplingRate(44_100)
                }
                r.setAudioChannels(1)
                r.setAudioEncodingBitRate(32_000)
                r.setMaxDuration(MAX_MS)
                r.setOutputFile(file.absolutePath)
                r.setOnInfoListener { _, what, _ ->
                    if (what == MediaRecorder.MEDIA_RECORDER_INFO_MAX_DURATION_REACHED) {
                        stopRecorder()
                        onMaxReached()
                    }
                }
                r.prepare()
                r.start()
            } catch (t: Throwable) {
                r.release()
                file.delete()
                throw t
            }
            recorder = r
            startedAt = System.currentTimeMillis()
        }

        val elapsedMs: Long
            get() = ((if (stoppedAt > 0) stoppedAt else System.currentTimeMillis()) - startedAt)
                .coerceIn(0, MAX_MS.toLong())

        private fun stopRecorder(): Boolean {
            val r = recorder ?: return true
            recorder = null
            stoppedAt = System.currentTimeMillis()
            val ok = runCatching { r.stop() }.isSuccess // zbyt krótkie nagranie → wyjątek
            r.release()
            return ok
        }

        /** Kończy nagranie; null, gdy nic się nie nagrało. */
        fun finish(): Recording? {
            val ok = stopRecorder()
            if (!ok || file.length() == 0L) {
                file.delete()
                return null
            }
            val stamp = SimpleDateFormat("yyyyMMdd-HHmmss", Locale.ROOT).format(Date(startedAt))
            val duration = durationOf(file) ?: elapsedMs
            return Recording(file, "$PREFIX$stamp$ext", mime, duration)
        }

        fun cancel() {
            stopRecorder()
            file.delete()
        }
    }

    /** Długość nagrania z pliku (ms). */
    fun durationOf(file: File): Long? {
        val r = MediaMetadataRetriever()
        return try {
            r.setDataSource(file.absolutePath)
            r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull()
        } catch (_: Exception) {
            null
        } finally {
            runCatching { r.release() }
        }
    }

    /** Odtwarzanie: najwyżej jedno nagranie naraz w całej aplikacji. */
    object Player {
        var playingId by mutableStateOf<String?>(null)
            private set
        var positionMs by mutableLongStateOf(0L)
            private set
        private var player: MediaPlayer? = null

        fun toggle(messageId: String, file: File) {
            if (playingId == messageId) {
                stop()
                return
            }
            stop()
            val p = MediaPlayer()
            try {
                p.setDataSource(file.absolutePath)
                p.setOnCompletionListener { stop() }
                p.prepare()
                p.start()
            } catch (t: Throwable) {
                p.release()
                throw t
            }
            player = p
            playingId = messageId
            positionMs = 0
        }

        /** Wywoływane co chwilę przez ekran, żeby przesuwać pasek postępu. */
        fun tick() {
            player?.let { p -> runCatching { positionMs = p.currentPosition.toLong() } }
        }

        fun stop() {
            player?.let { runCatching { it.stop() }; it.release() }
            player = null
            playingId = null
            positionMs = 0
        }
    }

    /** Usuwa niedokończone nagrania (np. po zamknięciu aplikacji w trakcie). */
    fun clearCache(context: Context) {
        File(context.cacheDir, DIR).deleteRecursively()
    }
}
