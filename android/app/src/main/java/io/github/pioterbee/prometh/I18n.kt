package io.github.pioterbee.prometh

import androidx.annotation.PluralsRes
import androidx.annotation.StringRes
import java.util.Locale

/**
 * Teksty interfejsu w języku telefonu (TS-10): angielski domyślnie
 * (`res/values`), polski w `res/values-pl`.
 *
 * Funkcje działają wszędzie — w ekranach Compose, w obsłudze kliknięć
 * i w kodzie bez ekranu (powiadomienia, usługi).
 */
fun tr(@StringRes id: Int, vararg args: Any): String = PromethApp.instance.getString(id, *args)

/** Tekst z liczbą w poprawnej formie („1 osoba”, „3 osoby”, „5 osób”). */
fun trq(@PluralsRes id: Int, count: Int, vararg args: Any): String =
    PromethApp.instance.resources.getQuantityString(id, count, *args)

/** Bieżący język interfejsu jako znacznik BCP 47 (np. `pl-PL`). */
fun currentLanguageTag(): String =
    PromethApp.instance.resources.configuration.locales.get(0)?.toLanguageTag()
        ?: Locale.getDefault().toLanguageTag()
