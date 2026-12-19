package io.github.pioterbee.prometh

import android.accessibilityservice.AccessibilityServiceInfo
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.ApplicationInfo
import android.os.PersistableBundle
import android.view.accessibility.AccessibilityManager
import androidx.core.app.NotificationManagerCompat

/**
 * Ochrona przed AI i innymi programami na telefonie (etap 19).
 *
 * Szyfrowanie end-to-end chroni wiadomość w drodze, ale na telefonie musi ona
 * zostać odszyfrowana. Agent AI z szerokimi uprawnieniami może ją wtedy
 * zobaczyć, choć nie łamie żadnego szyfrowania. Głośny przykład to Meta Muse,
 * które na Androidzie czytało Signala z podglądów powiadomień. Ten plik
 * zamyka drogi, na które aplikacja ma wpływ:
 * - treść powiadomień (domyślnie bez treści wiadomości),
 * - schowek (skopiowany tekst oznaczony jako poufny),
 * - przegląd programów z dostępem do ekranu lub powiadomień.
 *
 * Zrzuty ekranu, przechwytywanie treści przez system i uczenie się klawiatury
 * blokuje MainActivity.
 */
object AiShield {

    /** Co widać w powiadomieniu o nowej wiadomości. */
    enum class NotificationContent { FULL, SENDER, NONE }

    private const val PREF_CONTENT = "notification_content"
    private const val PREF_TRUSTED = "trusted_watchers"

    fun notificationContent(context: Context): NotificationContent =
        runCatching {
            NotificationContent.valueOf(
                Prefs.raw(context).getString(PREF_CONTENT, NotificationContent.SENDER.name)!!,
            )
        }.getOrDefault(NotificationContent.SENDER)

    fun setNotificationContent(context: Context, value: NotificationContent) {
        Prefs.raw(context).edit().putString(PREF_CONTENT, value.name).apply()
    }

    /**
     * Tytuł i tekst powiadomienia w wybranym trybie. Dla rozmowy `title` to
     * nadawca, a dla grupy nazwa grupy; `text` to treść.
     */
    fun notificationTexts(mode: NotificationContent, title: String, text: String): Pair<String, String> =
        when (mode) {
            NotificationContent.FULL -> title to text
            NotificationContent.SENDER -> title to tr(R.string.notif_new_message)
            NotificationContent.NONE -> "Prometh" to tr(R.string.notif_new_message)
        }

    /** Kopiuje tekst oznaczony jako poufny: Android 13+ nie pokaże go w podglądzie schowka. */
    fun copySensitive(context: Context, text: String, label: String = "Prometh") {
        val clip = ClipData.newPlainText(label, text)
        clip.description.extras = PersistableBundle().apply {
            // Stała ClipDescription.EXTRA_IS_SENSITIVE (API 33); na starszych nic nie zmienia.
            putBoolean("android.content.extra.IS_SENSITIVE", true)
        }
        context.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(clip)
    }

    /** Rodzaj dostępu, który pozwala innemu programowi zobaczyć wiadomości. */
    enum class Access { SCREEN, NOTIFICATIONS }

    /** Program z dostępem do ekranu (ułatwienia dostępu) albo do powiadomień. */
    data class Watcher(val packageName: String, val label: String, val access: Access, val system: Boolean) {
        val key: String get() = "${access.name}:$packageName"
    }

    /** Programy, które teraz mogą widzieć ekran albo czytać powiadomienia. */
    fun watchers(context: Context): List<Watcher> {
        val pm = context.packageManager
        val own = context.packageName
        val out = mutableListOf<Watcher>()
        val am = context.getSystemService(AccessibilityManager::class.java)
        am?.getEnabledAccessibilityServiceList(AccessibilityServiceInfo.FEEDBACK_ALL_MASK).orEmpty().forEach { info ->
            val service = info.resolveInfo?.serviceInfo ?: return@forEach
            if (service.packageName == own) return@forEach
            val label = runCatching { info.resolveInfo.loadLabel(pm).toString() }.getOrDefault(service.packageName)
            out += Watcher(service.packageName, label, Access.SCREEN, isSystem(service.applicationInfo))
        }
        NotificationManagerCompat.getEnabledListenerPackages(context).forEach { pkg ->
            if (pkg == own) return@forEach
            val app = runCatching { pm.getApplicationInfo(pkg, 0) }.getOrNull()
            val label = app?.let { runCatching { pm.getApplicationLabel(it).toString() }.getOrNull() } ?: pkg
            out += Watcher(pkg, label, Access.NOTIFICATIONS, app?.let(::isSystem) ?: false)
        }
        return out.distinctBy { it.key }.sortedWith(compareBy({ it.system }, { it.label.lowercase() }))
    }

    private fun isSystem(app: ApplicationInfo?): Boolean =
        app != null && (app.flags and (ApplicationInfo.FLAG_SYSTEM or ApplicationInfo.FLAG_UPDATED_SYSTEM_APP)) != 0

    /** Programy spoza systemu, których użytkownik jeszcze nie przejrzał. */
    fun unreviewed(context: Context): List<Watcher> {
        val trusted = trusted(context)
        return watchers(context).filter { !it.system && it.key !in trusted }
    }

    fun trusted(context: Context): Set<String> =
        Prefs.raw(context).getStringSet(PREF_TRUSTED, emptySet()).orEmpty()

    /** Użytkownik zna ten program i mu ufa — nie przypominamy o nim. */
    fun trust(context: Context, watcher: Watcher) {
        Prefs.raw(context).edit().putStringSet(PREF_TRUSTED, trusted(context) + watcher.key).apply()
    }
}
