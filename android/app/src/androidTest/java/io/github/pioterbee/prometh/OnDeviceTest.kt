package io.github.pioterbee.prometh

import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.pioterbee.prometh.core.ContactState
import io.github.pioterbee.prometh.core.CoreException
import io.github.pioterbee.prometh.core.Event
import io.github.pioterbee.prometh.core.InviteKind
import io.github.pioterbee.prometh.core.MessageStatus
import io.github.pioterbee.prometh.core.NetListener
import io.github.pioterbee.prometh.core.Network
import io.github.pioterbee.prometh.core.NetworkPhase
import io.github.pioterbee.prometh.core.NetworkStatus
import io.github.pioterbee.prometh.core.PromethCore
import io.github.pioterbee.prometh.core.qrInviteTtlMs
import io.github.pioterbee.prometh.core.setLanguage
import java.io.File
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Testy na prawdziwym Androidzie (emulator w CI): ładowanie biblioteki Rust
 * przez JNA, SQLCipher, Android Keystore i start aplikacji.
 */
@RunWith(AndroidJUnit4::class)
class OnDeviceTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private fun freshDb(name: String): String {
        val f = File(context.cacheDir, "$name.db")
        f.delete()
        File(f.path + "-wal").delete()
        File(f.path + "-shm").delete()
        return f.absolutePath
    }

    @Test
    fun twoCoresPairAndTalkOnDevice() {
        val a = PromethCore.open(freshDb("a"), ByteArray(32) { 1 })
        val b = PromethCore.open(freshDb("b"), ByteArray(32) { 2 })
        a.setProfile("Ania", "a.onion")
        b.setProfile("Bartek", "b.onion")

        val t = System.currentTimeMillis()
        val qr = a.createInvite(InviteKind.QR, qrInviteTtlMs(), t)
        val aInB = b.acceptInvite(qr, t)
        b.dueFrames(t).forEach { f ->
            assertTrue(a.receiveFrame(f.bytes, t) is Event.ContactAdded)
            b.frameSent(f.outboxId, t)
        }
        // Poza akceptacją może przyjść cichy klucz mesh (Duplicate).
        val accepted = a.dueFrames(t).map { f ->
            b.receiveFrame(f.bytes, t).also { a.frameSent(f.outboxId, t) }
        }
        assertTrue(accepted.any { it is Event.ContactAccepted })
        assertTrue(accepted.all { it is Event.ContactAccepted || it is Event.Duplicate })
        assertEquals(ContactState.ACTIVE, b.contact(aInB).state)

        val id = b.sendText(aInB, "Cześć z telefonu", null, t + 1)
        val received = b.dueFrames(t + 1).map { f ->
            a.receiveFrame(f.bytes, t + 1).also { b.frameSent(f.outboxId, t + 1) }
        }
        assertTrue(received.any { it is Event.MessageReceived })
        assertTrue(received.all { it is Event.MessageReceived || it is Event.Duplicate })
        val bInA = a.contacts().single().id
        assertEquals("Cześć z telefonu", a.messages(bInA).single().text)
        a.dueFrames(t + 2).forEach { f -> b.receiveFrame(f.bytes, t + 2); a.frameSent(f.outboxId, t + 2) }
        assertEquals(MessageStatus.DELIVERED, b.messages(aInB).single { it.id == id }.status)
        assertEquals(a.safetyNumber(bInA), b.safetyNumber(aInB))

        a.close()
        b.close()
    }

    /** Wymienia ramki między rdzeniami (po adresie onion), aż nic nie zostanie. */
    private fun pump(cores: Map<String, PromethCore>, start: Long): Long {
        var t = start
        repeat(4) {
            do {
                var sent = 0
                for (from in cores.values) {
                    for (f in from.dueFrames(t)) {
                        cores.getValue(f.onion).receiveFrame(f.bytes, t)
                        from.frameSent(f.outboxId, t)
                        sent++
                    }
                }
                t += 1
            } while (sent > 0)
            t += 2 * 60 * 1000 + 1 // ponowienie próśb o sesję
        }
        return t
    }

    @Test
    fun groupOfStrangersOnDevice() {
        val a = PromethCore.open(freshDb("ga"), ByteArray(32) { 11 })
        val b = PromethCore.open(freshDb("gb"), ByteArray(32) { 12 })
        val c = PromethCore.open(freshDb("gc"), ByteArray(32) { 13 })
        a.setProfile("Ania", "a.onion")
        b.setProfile("Bartek", "b.onion")
        c.setProfile("Celina", "c.onion")
        val net = mapOf("a.onion" to a, "b.onion" to b, "c.onion" to c)
        var t = System.currentTimeMillis()
        b.acceptInvite(a.createInvite(InviteKind.QR, qrInviteTtlMs(), t), t)
        c.acceptInvite(a.createInvite(InviteKind.QR, qrInviteTtlMs(), t), t)
        t = pump(net, t)
        val ids = a.contacts().map { it.id }
        assertEquals(2, ids.size)

        val g = a.createGroup("Wycieczka", ids, t)
        t = pump(net, t)
        assertEquals("Wycieczka", b.groups().single().name)
        assertTrue(b.groupMembers(g).single { it.name == "Celina" }.let { !it.isContact && it.connected })

        val id = b.sendGroupText(g, "Cześć wszystkim", null, t)
        t = pump(net, t)
        assertEquals("Cześć wszystkim", c.groupMessages(g).last().text)
        val mine = b.groupMessages(g).single { it.id == id }
        assertEquals(2u, mine.deliveredTo)
        assertEquals(2u, mine.recipients)
        assertEquals(1u, a.group(g).unread)
        assertEquals(1, b.contacts().size) // Celina tylko w grupie

        // Komunikaty systemowe w języku telefonu (TS-10).
        try {
            setLanguage("en-US")
            assertEquals("Ania added you to the group", b.groupMessages(g).first { it.system }.text)
            setLanguage("pl-PL")
            assertEquals("Ania dodaje cię do grupy", b.groupMessages(g).first { it.system }.text)
        } finally {
            setLanguage(currentLanguageTag())
        }

        a.close()
        b.close()
        c.close()
    }

    @Test
    fun backupAndRestoreOnDevice() {
        val a = PromethCore.open(freshDb("bak-a"), ByteArray(32) { 4 })
        a.setProfile("Ania", "a.onion")
        val tor = File(context.cacheDir, "bak-tor").apply { deleteRecursively() }
        File(tor, "keystore/hss/prometh").mkdirs()
        File(tor, "keystore/hss/prometh/klucz").writeBytes(byteArrayOf(1, 2, 3))
        val t = System.currentTimeMillis()
        val started = System.nanoTime()
        val backup = a.exportBackup("haslo-testowe-123", tor.path, t)
        val kdfMs = (System.nanoTime() - started) / 1_000_000
        assertTrue("Argon2 na urządzeniu trwał $kdfMs ms", kdfMs < 30_000)

        val tor2 = File(context.cacheDir, "bak-tor2").apply { deleteRecursively() }
        val b = PromethCore.restore(freshDb("bak-b"), ByteArray(32) { 5 }, backup, "haslo-testowe-123", tor2.path, t)
        assertEquals("Ania", b.profile().name)
        assertEquals(a.profile().ed25519, b.profile().ed25519)
        assertArrayEquals(byteArrayOf(1, 2, 3), File(tor2, "keystore/hss/prometh/klucz").readBytes())
        try {
            PromethCore.restore(freshDb("bak-c"), ByteArray(32) { 6 }, backup, "zle-haslo-xxxxxx", tor2.path, t)
            fail("Oczekiwano WrongBackupPassword")
        } catch (e: CoreException.WrongBackupPassword) {
            // OK
        }
        a.close()
        b.close()
    }

    @Test
    fun fileAndReactionOnDevice() {
        val a = PromethCore.open(freshDb("fa"), ByteArray(32) { 7 })
        val b = PromethCore.open(freshDb("fb"), ByteArray(32) { 8 })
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

        val bytes = ByteArray(200_000) { (it % 251).toByte() }
        val src = File(context.cacheDir, "wysylany.bin").apply { writeBytes(bytes) }
        val id = b.sendFile(aInB, src.path, "raport.pdf", "application/pdf", "Do podpisu", null, t)
        repeat(10) { pump(b, a); pump(a, b) }

        val got = a.messages(bInA).single { it.id == id }
        assertEquals("raport.pdf", got.attachment!!.name)
        assertTrue(got.attachment!!.complete)
        val out = File(context.cacheDir, "odebrany.bin")
        a.exportFile(id, out.path)
        assertArrayEquals(bytes, out.readBytes())
        assertEquals(MessageStatus.DELIVERED, b.messages(aInB).single { it.id == id }.status)

        a.react(bInA, id, "👍", t)
        pump(a, b)
        assertEquals("👍", b.messages(aInB).single { it.id == id }.reactions.single().emoji)
        a.close()
        b.close()
    }

    @Test
    fun searchAndDisappearingOnDevice() {
        val a = PromethCore.open(freshDb("sa"), ByteArray(32) { 9 })
        val b = PromethCore.open(freshDb("sb"), ByteArray(32) { 10 })
        a.setProfile("Ania", "a.onion")
        b.setProfile("Bartek", "b.onion")
        val t = System.currentTimeMillis()
        fun pump(from: PromethCore, to: PromethCore) {
            from.dueFrames(t).forEach { f -> to.receiveFrame(f.bytes, t); from.frameSent(f.outboxId, t) }
        }
        val aInB = b.acceptInvite(a.createInvite(InviteKind.QR, qrInviteTtlMs(), t), t)
        repeat(3) { pump(b, a); pump(a, b) }
        val bInA = a.contacts().single().id

        b.sendText(aInB, "Widzimy się w Łodzi o 18:00", null, t)
        pump(b, a)
        val hits = a.search("lodzi", 10u)
        assertEquals(1, hits.size)
        assertTrue(hits[0].snippet.contains("Łodzi"))

        a.setDisappearing(bInA, 300u, t)
        pump(a, b)
        assertEquals(300u, b.contact(aInB).disappearSecs)
        val id = b.sendText(aInB, "znikam", null, t)
        pump(b, a)
        a.markRead(bInA, listOf(id), t)
        assertEquals(1u, a.purgeExpired(t + 300_000))
        assertTrue(a.messages(bInA).none { it.id == id })
        a.close()
        b.close()
    }

    @Test
    fun wrongDatabaseKeyIsDetected() {
        val path = freshDb("k")
        PromethCore.open(path, ByteArray(32) { 5 }).close()
        try {
            PromethCore.open(path, ByteArray(32) { 6 })
            fail("Oczekiwano WrongDatabaseKey")
        } catch (e: CoreException.WrongDatabaseKey) {
            // OK
        }
    }

    @Test
    fun keystoreReturnsTheSameDatabaseKey() {
        val first = DbKeyStore.getOrCreate(context)
        val second = DbKeyStore.getOrCreate(context)
        assertEquals(32, first.size)
        assertArrayEquals(first, second)
    }

    /** Tryb oszczędzania baterii planuje okresowe połączenie, tryb stały je odwołuje (US-4.4). */
    @Test
    fun saverModeSchedulesPeriodicSync() {
        val app = context.applicationContext as PromethApp
        val wm = androidx.work.WorkManager.getInstance(app)
        fun state() = wm.getWorkInfosForUniqueWork(PowerMode.WORK_NAME).get().lastOrNull()?.state
        try {
            Prefs.setBatterySaver(app, true)
            androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().runOnMainSync {
                PowerMode.apply(app)
            }
            assertEquals(androidx.work.WorkInfo.State.ENQUEUED, state())
            Prefs.setBatterySaver(app, false)
            Prefs.setFollowSystemSaver(app, false)
            androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().runOnMainSync {
                PowerMode.apply(app)
            }
            assertEquals(androidx.work.WorkInfo.State.CANCELLED, state())
        } finally {
            Prefs.setBatterySaver(app, false)
            Prefs.setFollowSystemSaver(app, true)
        }
    }

    /** „Jestem w sieci” trafia tylko do kontaktów z niedawnych rozmów (US-4.4). */
    @Test
    fun announceAwakeOnDevice() {
        val a = PromethCore.open(freshDb("wa"), ByteArray(32) { 31 })
        val b = PromethCore.open(freshDb("wb"), ByteArray(32) { 32 })
        a.setProfile("Ania", "a.onion")
        b.setProfile("Bartek", "b.onion")
        val t = System.currentTimeMillis()
        val aInB = b.acceptInvite(a.createInvite(InviteKind.QR, qrInviteTtlMs(), t), t)
        b.dueFrames(t).forEach { a.receiveFrame(it.bytes, t); b.frameSent(it.outboxId, t) }
        a.dueFrames(t).forEach { b.receiveFrame(it.bytes, t); a.frameSent(it.outboxId, t) }
        assertEquals(0u, a.outboxPending())
        assertEquals(1u, a.announceAwake(t))
        assertEquals(1u, a.outboxPending())
        val e = b.receiveFrame(a.dueFrames(t).single().bytes, t)
        assertEquals(Event.ContactAwake(aInB), e)
        a.close()
        b.close()
    }

    /** Gniazdo TCP → łącze lokalne rdzenia, jak w [LocalTransport]. */
    private class TestLink(val socket: java.net.Socket) : io.github.pioterbee.prometh.core.LinkIo {
        override fun write(data: ByteArray): Boolean = try {
            socket.getOutputStream().write(data)
            socket.getOutputStream().flush()
            true
        } catch (_: Exception) {
            false
        }
        override fun shutdown() { runCatching { socket.close() } }
        override fun onCard(card: String) {}
    }

    private fun bridge(net: Network, socket: java.net.Socket, mode: io.github.pioterbee.prometh.core.LinkMode) {
        val link = net.openLink(io.github.pioterbee.prometh.core.Route.WIFI, mode, TestLink(socket))
        Thread {
            val buf = ByteArray(16 * 1024)
            try {
                while (true) {
                    val n = socket.getInputStream().read(buf)
                    if (n < 0) break
                    link.received(buf.copyOf(n))
                }
            } catch (_: Exception) {
            } finally {
                link.closed()
            }
        }.start()
    }

    /** Parowanie i wiadomość przez łącze lokalne (gniazdo TCP w telefonie), bez Tora. */
    @Test
    fun localLinkPairsAndDeliversOnDevice() {
        val a = PromethCore.open(freshDb("la"), ByteArray(32) { 21 })
        val b = PromethCore.open(freshDb("lb"), ByteArray(32) { 22 })
        a.setProfile("Ania", "a.onion")
        b.setProfile("Bartek", "b.onion")
        val quiet = object : NetListener {
            override fun onEvent(event: Event) {}
            override fun onStatus(status: NetworkStatus) {}
            override fun onNearby(peers: List<io.github.pioterbee.prometh.core.NearbyPeer>) {}
            override fun onMailbox() {}
        }
        val dir = File(context.cacheDir, "local-test").apply { deleteRecursively(); mkdirs() }
        val na = Network.start(a, File(dir, "a-state").path, File(dir, "a-cache").path, quiet)
        val nb = Network.start(b, File(dir, "b-state").path, File(dir, "b-cache").path, quiet)

        val t = System.currentTimeMillis()
        val aInB = b.acceptInvite(a.createInvite(InviteKind.QR, qrInviteTtlMs(), t), t)
        assertEquals(aInB, b.matchNearbyToken(a.nearbyToken(t), t))

        val server = java.net.ServerSocket(0)
        Thread { bridge(na, server.accept(), io.github.pioterbee.prometh.core.LinkMode.ACCEPT) }.start()
        bridge(nb, java.net.Socket("127.0.0.1", server.localPort), io.github.pioterbee.prometh.core.LinkMode.CONTACT)

        fun waitFor(what: String, f: () -> Boolean) {
            val deadline = System.currentTimeMillis() + 20_000
            while (!f()) {
                if (System.currentTimeMillis() > deadline) fail("Nie doczekano się: $what")
                Thread.sleep(100)
            }
        }
        waitFor("parowanie") { b.contact(aInB).state == ContactState.ACTIVE }
        val id = b.sendText(aInB, "Bez internetu", null, System.currentTimeMillis())
        nb.flush()
        waitFor("dostarczenie") { b.messages(aInB).any { it.id == id && it.status == MessageStatus.DELIVERED } }
        val got = a.messages(a.contacts().single().id).single()
        assertEquals("Bez internetu", got.text)
        assertEquals(io.github.pioterbee.prometh.core.Route.WIFI, got.route)
        assertEquals(1, nb.nearby().size)

        server.close()
        na.stop(); nb.stop(); na.close(); nb.close()
        a.close(); b.close()
    }

    @Test
    fun torNetworkStartsAndReportsProgress() {
        val core = PromethCore.open(freshDb("net"), ByteArray(32) { 3 })
        val statuses = java.util.Collections.synchronizedList(mutableListOf<NetworkStatus>())
        val listener = object : NetListener {
            override fun onEvent(event: Event) {}
            override fun onStatus(status: NetworkStatus) { statuses.add(status) }
            override fun onNearby(peers: List<io.github.pioterbee.prometh.core.NearbyPeer>) {}
            override fun onMailbox() {}
        }
        val dir = File(context.cacheDir, "tor-test").apply { deleteRecursively(); mkdirs() }
        val net = Network.start(core, File(dir, "state").path, File(dir, "cache").path, listener)
        val deadline = System.currentTimeMillis() + 30_000
        while (System.currentTimeMillis() < deadline &&
            statuses.none { it.phase != NetworkPhase.STARTING }
        ) {
            Thread.sleep(250)
        }
        assertTrue("Tor powinien zacząć się łączyć: $statuses", statuses.any { it.phase != NetworkPhase.STARTING })
        net.stop()
        net.close()
        core.close()
    }

    @Test
    fun appStartsWithoutCrashing() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            assertEquals(Lifecycle.State.RESUMED, scenario.state)
            assertTrue("Rdzeń powinien się otworzyć", PromethApp.instance.core != null)
        }
    }
}
