package io.github.pioterbee.prometh

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Reguła wyboru trybu pracy (US-4.4), bez urządzenia. */
class PowerModeTest {
    @Test
    fun manualSaverAlwaysWins() {
        assertTrue(PowerMode.saverActive(manual = true, followSystem = false, systemSaver = false))
        assertTrue(PowerMode.saverActive(manual = true, followSystem = true, systemSaver = true))
    }

    @Test
    fun followsSystemOnlyWhenAllowed() {
        assertTrue(PowerMode.saverActive(manual = false, followSystem = true, systemSaver = true))
        assertFalse(PowerMode.saverActive(manual = false, followSystem = false, systemSaver = true))
        assertFalse(PowerMode.saverActive(manual = false, followSystem = true, systemSaver = false))
    }
}
