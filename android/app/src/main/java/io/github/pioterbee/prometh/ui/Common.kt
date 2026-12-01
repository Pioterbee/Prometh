package io.github.pioterbee.prometh.ui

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
    null, NetworkPhase.STARTING -> "Uruchamianie…"
    NetworkPhase.BOOTSTRAPPING -> "Łączenie z siecią Tor ${status.bootstrapPercent.toInt()}%"
    NetworkPhase.PUBLISHING -> "Publikowanie adresu…"
    NetworkPhase.ONLINE -> "Połączono przez Tor"
    NetworkPhase.OFFLINE -> "Brak połączenia — ponawiam"
    NetworkPhase.STOPPED -> "Zatrzymano"
}

/** Dostępność kontaktu do wyświetlenia (US-4.2) albo null, jeśli nic nie wiemy. */
fun availability(c: Contact): String? {
    val seen = c.lastSeen ?: return null
    return if (now() - seen <= reachableWindowMs()) "osiągalny" else "ostatnio osiągalny: ${formatTime(seen)}"
}

fun isReachable(c: Contact): Boolean = c.lastSeen?.let { now() - it <= reachableWindowMs() } ?: false

/** Czy mamy już własny adres `.onion` (potrzebny do zaproszeń). */
fun hasOnion(): Boolean = core.profile().onion.let { it.isNotEmpty() && it != PENDING_ONION }

/** Komunikat błędu po polsku. */
fun Throwable.userMessage(): String = when (this) {
    is CoreException.WrongDatabaseKey -> "Nie można odczytać bazy danych."
    is CoreException.InvalidInvite -> "To nie jest prawidłowe zaproszenie Prometh."
    is CoreException.InviteExpired -> "To zaproszenie wygasło. Poproś o nowe."
    is CoreException.OwnInvite -> "To Twoje własne zaproszenie."
    is CoreException.ContactExists -> "Ten kontakt jest już na Twojej liście."
    is CoreException.NotFound -> "Nie znaleziono."
    is CoreException.WrongBackupPassword -> "Złe hasło albo uszkodzony plik kopii."
    is CoreException.InvalidBackup -> "Kopia zapasowa: $reason"
    is CoreException.InvalidInput -> reason.substringAfter(": ").replaceFirstChar { it.uppercase() }
    is CoreException.Internal -> "Błąd wewnętrzny: $reason"
    else -> message ?: toString()
}

private val timeFormat = SimpleDateFormat("HH:mm", Locale("pl", "PL"))
private val dateTimeFormat = SimpleDateFormat("d MMM, HH:mm", Locale("pl", "PL"))

/** Godzina dla dzisiejszych wiadomości, data i godzina dla starszych. */
fun formatTime(ms: Long): String {
    val then = Calendar.getInstance().apply { timeInMillis = ms }
    val today = Calendar.getInstance()
    val sameDay = then.get(Calendar.YEAR) == today.get(Calendar.YEAR) &&
        then.get(Calendar.DAY_OF_YEAR) == today.get(Calendar.DAY_OF_YEAR)
    return (if (sameDay) timeFormat else dateTimeFormat).format(Date(ms))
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
