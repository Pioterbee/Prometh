package io.github.pioterbee.prometh

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import java.io.File

/**
 * Zapis przyczyny awarii — tylko na tym telefonie. Przy następnym uruchomieniu
 * aplikacja pokazuje go i pozwala skopiować, żeby można go było przekazać
 * dalej. Nic nie jest wysyłane automatycznie (TS-8).
 *
 * - Błędy Kotlina/Javy: zapisywane w chwili awarii.
 * - Awarie natywne (np. biblioteka rdzenia) i zamknięcia przez system:
 *   od Androida 11 z historii zakończeń procesu.
 */
object CrashLog {
    private const val PREFS = "prometh_bledy"
    private const val KEY_SEEN = "ostatnie_zakonczenie"

    private fun file(context: Context) = File(context.noBackupFilesDir, "ostatni-blad.txt")
    private fun stepFile(context: Context) = File(context.noBackupFilesDir, "etap-startu.txt")

    /**
     * Etap startu (np. „uruchamianie sieci Tor”). Jeśli proces zginie w pierwszej
     * minucie bez błędu Kotlina — np. awaria w bibliotece natywnej na Androidzie
     * starszym niż 11 — przy następnym starcie wiadomo przynajmniej, na czym.
     */
    fun step(context: Context, name: String) {
        if (survived) return
        runCatching { stepFile(context).writeText(name) }
    }

    @Volatile private var survived = false

    /** Pierwsza minuta minęła bez awarii — znacznik etapu niepotrzebny. */
    fun startupSurvived(context: Context) {
        survived = true
        stepFile(context).delete()
    }

    /** Etap, na którym zginął poprzedni start (odczytany przy instalacji). */
    @Volatile private var lastStep: String? = null

    fun install(context: Context) {
        val app = context.applicationContext
        lastStep = stepFile(app).takeIf { it.exists() }?.let { runCatching { it.readText() }.getOrNull() }
        stepFile(app).delete()
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            runCatching {
                file(app).writeText(header(app) + "Wątek: ${thread.name}\n\n" + error.stackTraceToString())
            }
            previous?.uncaughtException(thread, error)
        }
    }

    private fun header(context: Context): String {
        val version = runCatching {
            context.packageManager.getPackageInfo(context.packageName, 0).versionName
        }.getOrNull() ?: "?"
        return "Prometh $version · Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT}) · " +
            "${Build.MANUFACTURER} ${Build.MODEL} · ${Build.SUPPORTED_ABIS.joinToString()}\n"
    }

    /** Raport z poprzedniego uruchomienia albo null. */
    fun pending(context: Context): String? {
        file(context).takeIf { it.exists() }?.let { f ->
            return runCatching { f.readText() }.getOrNull()
        }
        // Odczytany raz przy starcie procesu, zanim nowy start go nadpisze.
        lastStep?.let { return header(context) + "Aplikacja zamknęła się w pierwszej minucie, podczas: $it\n" }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return null
        val seen = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getLong(KEY_SEEN, 0)
        val am = context.getSystemService(ActivityManager::class.java) ?: return null
        val exit = runCatching { am.getHistoricalProcessExitReasons(context.packageName, 0, 5) }
            .getOrNull()
            ?.firstOrNull { it.timestamp > seen && it.reason in CRASH_REASONS }
            ?: return null
        return header(context) +
            "Zakończenie procesu: ${reasonName(exit.reason)} (status ${exit.status})\n" +
            (exit.description ?: "")
    }

    /** Raport obejrzany — nie pokazujemy go ponownie. */
    fun dismiss(context: Context) {
        file(context).delete()
        lastStep = null
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val am = context.getSystemService(ActivityManager::class.java)
            val last = runCatching {
                am?.getHistoricalProcessExitReasons(context.packageName, 0, 1)?.firstOrNull()?.timestamp
            }.getOrNull() ?: System.currentTimeMillis()
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putLong(KEY_SEEN, last).apply()
        }
    }

    private val CRASH_REASONS = setOf(
        ApplicationExitInfo.REASON_CRASH,
        ApplicationExitInfo.REASON_CRASH_NATIVE,
        ApplicationExitInfo.REASON_ANR,
        ApplicationExitInfo.REASON_INITIALIZATION_FAILURE,
        ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE,
    )

    private fun reasonName(r: Int) = when (r) {
        ApplicationExitInfo.REASON_CRASH -> "błąd aplikacji"
        ApplicationExitInfo.REASON_CRASH_NATIVE -> "błąd natywny (rdzeń)"
        ApplicationExitInfo.REASON_ANR -> "brak odpowiedzi"
        ApplicationExitInfo.REASON_INITIALIZATION_FAILURE -> "błąd startu"
        ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> "nadmierne zużycie zasobów"
        else -> "kod $r"
    }
}
