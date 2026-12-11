package io.github.pioterbee.prometh.ui

import io.github.pioterbee.prometh.R
import io.github.pioterbee.prometh.tr
import android.graphics.Bitmap
import android.graphics.Color as AndroidColor
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.PENDING_ONION
import io.github.pioterbee.prometh.core.NetworkPhase
import io.github.pioterbee.prometh.core.NetworkStatus
import io.github.pioterbee.prometh.PromethApp
import io.github.pioterbee.prometh.core.Contact
import io.github.pioterbee.prometh.core.CoreException
import io.github.pioterbee.prometh.core.reachableWindowMs
import io.github.pioterbee.prometh.core.PromethCore
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale

fun now(): Long = System.currentTimeMillis()

/** Rdzeń aplikacji — dostępny po poprawnym starcie (sprawdza to PromethRoot). */
val core: PromethCore
    get() = PromethApp.instance.core ?: error("Rdzeń nie został otwarty")

/**
 * Wykonuje operację na rdzeniu, a po sukcesie odświeża ekrany.
 * Zwraca komunikat błędu dla użytkownika albo null.
 */
inline fun <T> mutate(block: () -> T): Result<T> {
    val r = runCatching(block)
    if (r.isSuccess) {
        AppState.changed()
        // Coś mogło trafić do kolejki — wyślij od razu.
        PromethApp.instance.flush()
    }
    return r
}

/** Opis stanu połączenia z siecią Tor do paska aplikacji. */
fun networkLabel(status: NetworkStatus?): String = when (status?.phase) {
    null, NetworkPhase.STARTING -> tr(R.string.net_starting)
    NetworkPhase.BOOTSTRAPPING -> tr(R.string.net_bootstrapping, status.bootstrapPercent.toInt())
    NetworkPhase.PUBLISHING -> tr(R.string.net_publishing)
    NetworkPhase.ONLINE -> tr(R.string.net_online)
    NetworkPhase.OFFLINE -> tr(R.string.net_offline)
    NetworkPhase.STOPPED -> tr(R.string.net_stopped)
}

/** Dostępność kontaktu do wyświetlenia (US-4.2) albo null, jeśli nic nie wiemy. */
fun availability(c: Contact): String? {
    val seen = c.lastSeen ?: return null
    return if (now() - seen <= reachableWindowMs()) tr(R.string.reachable) else tr(R.string.last_reachable, formatTime(seen))
}

fun isReachable(c: Contact): Boolean = c.lastSeen?.let { now() - it <= reachableWindowMs() } ?: false

/** Czy mamy już własny adres `.onion` (potrzebny do zaproszeń). */
fun hasOnion(): Boolean = core.profile().onion.let { it.isNotEmpty() && it != PENDING_ONION }

/** Komunikat błędu w języku telefonu. */
fun Throwable.userMessage(): String = when (this) {
    is CoreException.WrongDatabaseKey -> tr(R.string.error_db)
    is CoreException.InvalidInvite -> tr(R.string.error_invalid_invite)
    is CoreException.InviteExpired -> tr(R.string.error_invite_expired)
    is CoreException.OwnInvite -> tr(R.string.error_own_invite)
    is CoreException.ContactExists -> tr(R.string.error_contact_exists)
    is CoreException.NotFound -> tr(R.string.error_not_found)
    is CoreException.WrongBackupPassword -> tr(R.string.error_backup_password)
    is CoreException.InvalidBackup -> coreReason(reason)?.let { tr(it) } ?: tr(R.string.error_backup, reason)
    is CoreException.InvalidInput -> reason.substringAfter(": ").let { detail ->
        coreReason(detail)?.let { tr(it) } ?: detail.replaceFirstChar { it.uppercase() }
    }
    is CoreException.Internal -> tr(R.string.error_internal, reason)
    else -> message ?: toString()
}

/**
 * Znane powody błędów rdzenia (stałe teksty z Rusta) → komunikaty w języku
 * telefonu. Nieznany powód pokazujemy bez zmian.
 */
private val coreReasons: Map<String, Int> = mapOf(
    "nazwa musi mieć od 1 do 40 znaków" to R.string.err_name_length,
    "pusta wiadomość" to R.string.err_empty_message,
    "wiadomość jest za długa" to R.string.err_message_too_long,
    "to członek grupy, nie kontakt" to R.string.err_group_member_only,
    "kontakt nie czeka na akceptację" to R.string.err_not_pending,
    "kontakt jest zablokowany" to R.string.err_contact_blocked,
    "kontakt nie jest aktywny" to R.string.err_contact_inactive,
    "najpierw zaakceptuj kontakt" to R.string.err_accept_first,
    "najpierw ustaw profil" to R.string.err_profile_first,
    "brak sesji z tym kontaktem" to R.string.err_no_session,
    "podpis jest za długi" to R.string.err_caption_too_long,
    "nie można wysłać pliku do tej osoby" to R.string.err_cannot_send_file,
    "nie można odczytać pliku" to R.string.err_cannot_read_file,
    "nie można zapisać pliku" to R.string.err_cannot_write_file,
    "plik jest pusty" to R.string.err_file_empty,
    "plik jest większy niż 100 MB" to R.string.file_too_large,
    "plik zmienił się podczas odczytu" to R.string.err_file_changed,
    "plik nie został jeszcze odebrany w całości" to R.string.err_file_incomplete,
    "nie należysz już do tej grupy" to R.string.not_in_group,
    "tylko administrator może zmieniać grupę" to R.string.err_admin_only,
    "do grupy można dodać tylko aktywne kontakty" to R.string.err_active_contacts_only,
    "wybierz co najmniej jedną osobę" to R.string.err_pick_someone,
    "grupa może mieć najwyżej 500 osób" to R.string.err_group_full,
    "tej osoby nie ma w grupie" to R.string.err_not_member,
    "hasło musi mieć co najmniej 12 znaków" to R.string.err_password_short,
    "w tym miejscu jest już konto Prometh" to R.string.err_account_exists,
    "to nie jest kopia zapasowa Prometh" to R.string.err_not_backup,
    "nieobsługiwana wersja kopii" to R.string.err_backup_version,
    "uszkodzona tożsamość" to R.string.err_backup_damaged,
)

private fun coreReason(detail: String): Int? = coreReasons[detail]

private fun localFormat(skeleton: String): SimpleDateFormat {
    val locale = Locale.getDefault()
    return SimpleDateFormat(android.text.format.DateFormat.getBestDateTimePattern(locale, skeleton), locale)
}

/** Godzina dla dzisiejszych wiadomości, data i godzina dla starszych. */
fun formatTime(ms: Long): String {
    val then = Calendar.getInstance().apply { timeInMillis = ms }
    val today = Calendar.getInstance()
    val sameDay = then.get(Calendar.YEAR) == today.get(Calendar.YEAR) &&
        then.get(Calendar.DAY_OF_YEAR) == today.get(Calendar.DAY_OF_YEAR)
    return localFormat(if (sameDay) "Hm" else "d MMM Hm").format(Date(ms))
}

/** Generuje kod QR jako bitmapę. */
fun qrBitmap(text: String, size: Int = 768): Bitmap {
    val hints = mapOf(
        EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M,
        EncodeHintType.MARGIN to 1,
    )
    val matrix = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, size, size, hints)
    val pixels = IntArray(size * size) { i ->
        if (matrix.get(i % size, i / size)) AndroidColor.BLACK else AndroidColor.WHITE
    }
    return Bitmap.createBitmap(pixels, size, size, Bitmap.Config.ARGB_8888)
}

/** Numer bezpieczeństwa w trzech wierszach po cztery grupy. */
fun formatSafetyNumber(number: String): String =
    number.split(" ").chunked(4).joinToString("\n") { it.joinToString("  ") }
