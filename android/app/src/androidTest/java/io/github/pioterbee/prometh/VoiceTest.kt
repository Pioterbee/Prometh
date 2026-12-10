package io.github.pioterbee.prometh

import android.Manifest
import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.pioterbee.prometh.core.InviteKind
import io.github.pioterbee.prometh.core.PromethCore
import io.github.pioterbee.prometh.core.qrInviteTtlMs
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.sin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Wiadomości głosowe (US-3.6) na prawdziwym Androidzie. */
@RunWith(AndroidJUnit4::class)
class VoiceTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private fun freshDb(name: String): String {
        val f = File(context.cacheDir, "$name.db")
        listOf("", "-wal", "-shm").forEach { File(f.path + it).delete() }
        return f.absolutePath
    }

    /** Sekunda tonu 440 Hz jako WAV (16 bit, mono, 16 kHz). */
    private fun wav(): ByteArray {
        val rate = 16_000
        val pcm = ByteBuffer.allocate(rate * 2).order(ByteOrder.LITTLE_ENDIAN)
        repeat(rate) { i -> pcm.putShort((sin(2 * PI * 440 * i / rate) * 8000).toInt().toShort()) }
        val header = ByteBuffer.allocate(44).order(ByteOrder.LITTLE_ENDIAN).apply {
            put("RIFF".toByteArray()); putInt(36 + rate * 2); put("WAVE".toByteArray())
            put("fmt ".toByteArray()); putInt(16); putShort(1); putShort(1)
            putInt(rate); putInt(rate * 2); putShort(2); putShort(16)
            put("data".toByteArray()); putInt(rate * 2)
        }
        return ByteArrayOutputStream().apply { write(header.array()); write(pcm.array()) }.toByteArray()
    }

    @Test
    fun voiceMessageTravelsEncryptedAndKeepsItsLength() {
        val a = PromethCore.open(freshDb("va"), ByteArray(32) { 21 })
        val b = PromethCore.open(freshDb("vb"), ByteArray(32) { 22 })
        a.setProfile("Ania", "a.onion")
        b.setProfile("Bartek", "b.onion")
        val t = System.currentTimeMillis()
        fun pump(from: PromethCore, to: PromethCore) {
            repeat(50) {
                val frames = from.dueFrames(t)
                if (frames.isEmpty()) return
                frames.forEach { f -> to.receiveFrame(f.bytes, t); from.frameSent(f.outboxId, t) }
            }
        }
        val aInB = b.acceptInvite(a.createInvite(InviteKind.QR, qrInviteTtlMs(), t), t)
        repeat(3) { pump(b, a); pump(a, b) }
        val bInA = a.contacts().single().id

        val src = File(context.cacheDir, "glos.wav").apply { writeBytes(wav()) }
        val id = b.sendFile(aInB, src.path, "voice-test.wav", "audio/wav", "", null, t)
        repeat(10) { pump(b, a); pump(a, b) }

        val got = a.messages(bInA).single { it.id == id }
        assertTrue(Voice.isAudio(got.attachment!!))
        assertEquals("🎤 " + tr(R.string.voice_message), Attachments.label(got.attachment!!))
        val out = File(context.cacheDir, "glos-odebrany.wav")
        a.exportFile(id, out.path)
        val ms = Voice.durationOf(out)!!
        assertTrue("długość $ms ms", abs(ms - 1000) < 100)
        assertNull(Voice.durationOf(File(context.cacheDir, "nie-ma-takiego.ogg")))
        assertEquals("1:05", Voice.formatDuration(65_000))
        assertEquals("5:00", Voice.formatDuration(Voice.MAX_MS.toLong()))
        a.close()
        b.close()
    }

    @Test
    fun recordsFromMicrophoneWhenAvailable() {
        val pkg = context.packageName
        val ui = InstrumentationRegistry.getInstrumentation().uiAutomation
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            ui.grantRuntimePermission(pkg, Manifest.permission.RECORD_AUDIO)
        } else {
            ui.executeShellCommand("pm grant $pkg ${Manifest.permission.RECORD_AUDIO}").close()
            Thread.sleep(500)
        }
        val recorder = Voice.Recorder(context) {}
        val started = runCatching { recorder.start() }
        // Emulator w CI bywa uruchamiany bez dźwięku — wtedy nie ma czego nagrać.
        assumeTrue("mikrofon niedostępny: ${started.exceptionOrNull()}", started.isSuccess)
        Thread.sleep(1500)
        val rec = recorder.finish()
        assumeTrue("nic się nie nagrało", rec != null)
        rec!!
        assertTrue(rec.name.startsWith("voice-"))
        assertEquals(if (Build.VERSION.SDK_INT >= 29) "audio/ogg" else "audio/mp4", rec.mime)
        assertTrue("długość ${rec.durationMs}", rec.durationMs in 500..5000)
        rec.file.delete()
    }
}
