package io.github.pioterbee.prometh

import android.content.Context
import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.PBEKeySpec

/**
 * Blokada aplikacji PIN-em lub biometrią (US-1.3).
 *
 * To blokada interfejsu — chroni przed osobą, która weźmie odblokowany telefon.
 * Baza rozmów jest szyfrowana niezależnie kluczem z Android Keystore.
 * PIN jest przechowywany wyłącznie jako skrót PBKDF2-HMAC-SHA256 z solą.
 */
class AppLock(private val store: Store, private val clock: () -> Long = System::currentTimeMillis) {

    /** Miejsce przechowywania ustawień blokady (SharedPreferences albo pamięć w testach). */
    interface Store {
        fun getString(key: String): String?
        fun getLong(key: String, default: Long): Long
        fun getInt(key: String, default: Int): Int
        fun getBoolean(key: String, default: Boolean): Boolean
        fun edit(block: Editor.() -> Unit)
    }

    interface Editor {
        fun putString(key: String, value: String?)
        fun putLong(key: String, value: Long)
        fun putInt(key: String, value: Int)
        fun putBoolean(key: String, value: Boolean)
    }

    sealed interface Result {
        data object Ok : Result
        data class Wrong(val attemptsLeftBeforeDelay: Int) : Result
        data class LockedOut(val untilMs: Long) : Result
    }

    val enabled: Boolean get() = store.getString(K_HASH) != null

    var biometricEnabled: Boolean
        get() = enabled && store.getBoolean(K_BIOMETRIC, false)
        set(v) = store.edit { putBoolean(K_BIOMETRIC, v) }

    /** Po ilu ms w tle aplikacja się blokuje (0 = od razu). */
    var timeoutMs: Long
        get() = store.getLong(K_TIMEOUT, 0)
        set(v) = store.edit { putLong(K_TIMEOUT, v) }

    /** Ustawia (albo zmienia) PIN. */
    fun setPin(pin: String) {
        require(isValidPin(pin)) { tr(R.string.pin_length_error, MIN_PIN, MAX_PIN) }
        val salt = ByteArray(16).also { SecureRandom().nextBytes(it) }
        store.edit {
            putString(K_SALT, salt.toHex())
            putString(K_HASH, hash(pin, salt).toHex())
            putInt(K_FAILED, 0)
            putLong(K_LOCKED_UNTIL, 0)
        }
    }

    fun disable() {
        store.edit {
            putString(K_HASH, null)
            putString(K_SALT, null)
            putBoolean(K_BIOMETRIC, false)
            putInt(K_FAILED, 0)
            putLong(K_LOCKED_UNTIL, 0)
        }
    }

    /** Do kiedy wpisywanie PIN-u jest wstrzymane po błędnych próbach (0 = nie jest). */
    fun lockedOutUntil(): Long = store.getLong(K_LOCKED_UNTIL, 0).takeIf { it > clock() } ?: 0

    /**
     * Sprawdza PIN. Po [FREE_ATTEMPTS] błędnych próbach każda kolejna pomyłka
     * wstrzymuje wpisywanie na coraz dłużej: 30 s, 1 min, 5 min, 15 min, 1 h.
     */
    fun check(pin: String): Result {
        val now = clock()
        val until = store.getLong(K_LOCKED_UNTIL, 0)
        if (until > now) return Result.LockedOut(until)

        val salt = store.getString(K_SALT)?.fromHex() ?: return Result.Ok
        val expected = store.getString(K_HASH)?.fromHex() ?: return Result.Ok
        if (MessageDigest.isEqual(hash(pin, salt), expected)) {
            store.edit {
                putInt(K_FAILED, 0)
                putLong(K_LOCKED_UNTIL, 0)
            }
            return Result.Ok
        }

        val failed = store.getInt(K_FAILED, 0) + 1
        val over = failed - FREE_ATTEMPTS
        return if (over > 0) {
            val delay = DELAYS_MS[(over - 1).coerceAtMost(DELAYS_MS.lastIndex)]
            val lockedUntil = now + delay
            store.edit {
                putInt(K_FAILED, failed)
                putLong(K_LOCKED_UNTIL, lockedUntil)
            }
            Result.LockedOut(lockedUntil)
        } else {
            store.edit { putInt(K_FAILED, failed) }
            Result.Wrong(FREE_ATTEMPTS - failed)
        }
    }

    /** Czy po powrocie z tła trzeba pokazać ekran blokady. */
    fun shouldLock(backgroundSinceMs: Long?): Boolean {
        if (!enabled) return false
        if (backgroundSinceMs == null) return true // zimny start
        return clock() - backgroundSinceMs >= timeoutMs
    }

    private fun hash(pin: String, salt: ByteArray): ByteArray {
        val spec = PBEKeySpec(pin.toCharArray(), salt, ITERATIONS, 256)
        return try {
            SecretKeyFactory.getInstance("PBKDF2WithHmacSHA256").generateSecret(spec).encoded
        } finally {
            spec.clearPassword()
        }
    }

    companion object {
        const val MIN_PIN = 6
        const val MAX_PIN = 12
        const val FREE_ATTEMPTS = 10
        const val ITERATIONS = 120_000
        val DELAYS_MS = longArrayOf(30_000, 60_000, 300_000, 900_000, 3_600_000)
        val TIMEOUTS_MS = longArrayOf(0, 60_000, 300_000, 1_800_000)

        private const val K_HASH = "lock_hash"
        private const val K_SALT = "lock_salt"
        private const val K_BIOMETRIC = "lock_biometric"
        private const val K_TIMEOUT = "lock_timeout"
        private const val K_FAILED = "lock_failed"
        private const val K_LOCKED_UNTIL = "lock_until"

        fun isValidPin(pin: String) = pin.length in MIN_PIN..MAX_PIN && pin.all { it in '0'..'9' }

        fun of(context: Context): AppLock {
            val prefs = context.getSharedPreferences("prometh_lock", Context.MODE_PRIVATE)
            return AppLock(object : Store {
                override fun getString(key: String) = prefs.getString(key, null)
                override fun getLong(key: String, default: Long) = prefs.getLong(key, default)
                override fun getInt(key: String, default: Int) = prefs.getInt(key, default)
                override fun getBoolean(key: String, default: Boolean) = prefs.getBoolean(key, default)
                override fun edit(block: Editor.() -> Unit) {
                    val e = prefs.edit()
                    object : Editor {
                        override fun putString(key: String, value: String?) {
                            if (value == null) e.remove(key) else e.putString(key, value)
                        }
                        override fun putLong(key: String, value: Long) { e.putLong(key, value) }
                        override fun putInt(key: String, value: Int) { e.putInt(key, value) }
                        override fun putBoolean(key: String, value: Boolean) { e.putBoolean(key, value) }
                    }.block()
                    e.commit()
                }
            })
        }

        fun clear(context: Context) {
            context.getSharedPreferences("prometh_lock", Context.MODE_PRIVATE).edit().clear().commit()
        }
    }
}

private fun ByteArray.toHex(): String = joinToString("") { "%02x".format(it) }

private fun String.fromHex(): ByteArray = ByteArray(length / 2) { i ->
    substring(2 * i, 2 * i + 2).toInt(16).toByte()
}
