package io.github.pioterbee.prometh

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Testy logiki blokady (JVM, bez urządzenia). */
class AppLockTest {

    private class MemStore : AppLock.Store {
        val m = HashMap<String, Any>()
        override fun getString(key: String) = m[key] as String?
        override fun getLong(key: String, default: Long) = m[key] as Long? ?: default
        override fun getInt(key: String, default: Int) = m[key] as Int? ?: default
        override fun getBoolean(key: String, default: Boolean) = m[key] as Boolean? ?: default
        override fun edit(block: AppLock.Editor.() -> Unit) {
            object : AppLock.Editor {
                override fun putString(key: String, value: String?) { if (value == null) m.remove(key) else m[key] = value }
                override fun putLong(key: String, value: Long) { m[key] = value }
                override fun putInt(key: String, value: Int) { m[key] = value }
                override fun putBoolean(key: String, value: Boolean) { m[key] = value }
            }.block()
        }
    }

    private var now = 1_000_000L
    private val store = MemStore()
    private val lock = AppLock(store) { now }

    @Test
    fun pinIsCheckedAndNeverStoredInPlainText() {
        assertFalse(lock.enabled)
        lock.setPin("482915")
        assertTrue(lock.enabled)
        assertTrue(store.m.values.none { it.toString().contains("482915") })
        assertEquals(AppLock.Result.Ok, lock.check("482915"))
        assertTrue(lock.check("000000") is AppLock.Result.Wrong)
    }

    @Test
    fun pinFormat() {
        assertFalse(AppLock.isValidPin("12345"))
        assertFalse(AppLock.isValidPin("12345a"))
        assertTrue(AppLock.isValidPin("123456"))
        assertFalse(AppLock.isValidPin("1234567890123"))
    }

    @Test
    fun escalatingDelayAfterTenWrongAttempts() {
        lock.setPin("482915")
        repeat(9) { assertTrue(lock.check("111111") is AppLock.Result.Wrong) }
        val r = lock.check("111111")
        assertEquals(AppLock.Result.Wrong(0), r)
        // 11. pomyłka → 30 s przerwy, nawet poprawny PIN nie przechodzi.
        val out = lock.check("111111") as AppLock.Result.LockedOut
        assertEquals(now + 30_000, out.untilMs)
        assertTrue(lock.check("482915") is AppLock.Result.LockedOut)
        now += 30_000
        // Kolejna pomyłka → 1 min.
        val out2 = lock.check("222222") as AppLock.Result.LockedOut
        assertEquals(now + 60_000, out2.untilMs)
        now += 60_000
        assertEquals(AppLock.Result.Ok, lock.check("482915"))
        // Po poprawnym PIN-ie licznik się zeruje.
        assertTrue(lock.check("111111") is AppLock.Result.Wrong)
    }

    @Test
    fun lockAfterTimeoutInBackground() {
        assertFalse(lock.shouldLock(null))
        lock.setPin("482915")
        assertTrue("zimny start", lock.shouldLock(null))
        lock.timeoutMs = 60_000
        assertFalse(lock.shouldLock(now - 59_000))
        assertTrue(lock.shouldLock(now - 60_000))
        lock.disable()
        assertFalse(lock.enabled)
        assertFalse(lock.shouldLock(null))
    }
}
