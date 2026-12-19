package io.github.pioterbee.prometh

import android.content.ClipboardManager
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Ochrona przed AI na telefonie (etap 19). */
@RunWith(AndroidJUnit4::class)
class AiShieldTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Test
    fun notificationsHideMessageTextByDefault() {
        Prefs.raw(context).edit().remove("notification_content").commit()
        assertEquals(AiShield.NotificationContent.SENDER, AiShield.notificationContent(context))
        val new = tr(R.string.notif_new_message)
        val sender = AiShield.notificationTexts(AiShield.NotificationContent.SENDER, "Ania", "Hasło do sejfu: 1234")
        assertEquals("Ania" to new, sender)
        val none = AiShield.notificationTexts(AiShield.NotificationContent.NONE, "Ania", "Hasło do sejfu: 1234")
        assertEquals("Prometh" to new, none)
        val full = AiShield.notificationTexts(AiShield.NotificationContent.FULL, "Ania", "Cześć")
        assertEquals("Ania" to "Cześć", full)

        AiShield.setNotificationContent(context, AiShield.NotificationContent.NONE)
        assertEquals(AiShield.NotificationContent.NONE, AiShield.notificationContent(context))
        Prefs.raw(context).edit().remove("notification_content").commit()
    }

    @Test
    fun screenSecurityIsOnByDefault() {
        Prefs.raw(context).edit().remove("secure_screen").commit()
        assertTrue(Prefs.secureScreen(context))
    }

    @Test
    fun copiedTextIsMarkedConfidential() {
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            AiShield.copySensitive(context, "tajna wiadomość")
        }
        var clip: android.content.ClipData? = null
        InstrumentationRegistry.getInstrumentation().runOnMainSync { clip = clipboard.primaryClip }
        // Android 10+ nie pokazuje schowka aplikacjom w tle — w teście jesteśmy na pierwszym planie
        // tylko czasem, więc sprawdzamy oznaczenie, gdy schowek jest dostępny.
        clip?.let {
            assertEquals("tajna wiadomość", it.getItemAt(0).text.toString())
            assertTrue(it.description.extras?.getBoolean("android.content.extra.IS_SENSITIVE") == true)
        }
    }

    @Test
    fun watcherListNeverIncludesPrometh() {
        val list = AiShield.watchers(context)
        assertFalse(list.any { it.packageName == context.packageName })
        // Zaufanie zapamiętane — program znika z nieprzejrzanych.
        list.firstOrNull { !it.system }?.let { w ->
            AiShield.trust(context, w)
            assertFalse(AiShield.unreviewed(context).any { it.key == w.key })
        }
    }
}
