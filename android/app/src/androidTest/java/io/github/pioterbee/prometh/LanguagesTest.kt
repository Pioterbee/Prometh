package io.github.pioterbee.prometh

import android.content.Context
import android.content.res.Configuration
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Wersje językowe interfejsu (TS-10): każdy tekst istnieje po angielsku
 * i po polsku, z tymi samymi argumentami, i daje się sformatować.
 */
@RunWith(AndroidJUnit4::class)
class LanguagesTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private fun localized(tag: String): Context {
        val config = Configuration(context.resources.configuration)
        config.setLocale(Locale.forLanguageTag(tag))
        return context.createConfigurationContext(config)
    }

    private val placeholder = Regex("""%(\d+)\$([sd])""")

    private fun args(text: String): Array<Any> {
        val found = placeholder.findAll(text).associate { it.groupValues[1].toInt() to it.groupValues[2] }
        return Array(found.keys.maxOrNull() ?: 0) { i -> if (found[i + 1] == "d") 7 else "x" }
    }

    @Test
    fun everyStringHasBothLanguagesWithTheSameArguments() {
        val en = localized("en")
        val pl = localized("pl")
        val ids = R.string::class.java.fields.map { it.name to it.getInt(null) }
        assertTrue("za mało tekstów: ${ids.size}", ids.size > 300)
        val missing = mutableListOf<String>()
        for ((name, id) in ids) {
            if (name == "app_name") continue
            val e = en.resources.getText(id).toString()
            val p = pl.resources.getText(id).toString()
            if (e == p && placeholder.replace(e, "").any { it.isLetter() } && e.length > 3) missing += name
            assertEquals("argumenty: $name", placeholder.findAll(e).map { it.value }.toSet(),
                placeholder.findAll(p).map { it.value }.toSet())
            // Formatowanie nie może rzucić wyjątku w żadnym języku.
            en.getString(id, *args(e))
            pl.getString(id, *args(p))
        }
        // Teksty identyczne w obu językach (np. „Status: ”) są dopuszczalne,
        // ale nie może ich być dużo — to znak braku tłumaczenia.
        assertTrue("nieprzetłumaczone: $missing", missing.size < 12)
    }

    @Test
    fun polishPluralsForGroupSize() {
        val pl = localized("pl").resources
        assertEquals("1 osoba", pl.getQuantityString(R.plurals.members_count, 1, 1))
        assertEquals("3 osoby", pl.getQuantityString(R.plurals.members_count, 3, 3))
        assertEquals("5 osób", pl.getQuantityString(R.plurals.members_count, 5, 5))
        assertEquals("22 osoby", pl.getQuantityString(R.plurals.members_count, 22, 22))
        val en = localized("en").resources
        assertEquals("1 person", en.getQuantityString(R.plurals.members_count, 1, 1))
        assertEquals("5 people", en.getQuantityString(R.plurals.members_count, 5, 5))
    }

    @Test
    fun englishIsTheDefault() {
        // Język bez tłumaczenia (np. niemiecki) → angielski.
        val de = localized("de")
        assertEquals("Settings", de.getString(R.string.settings))
        assertEquals("Ustawienia", localized("pl").getString(R.string.settings))
    }
}
