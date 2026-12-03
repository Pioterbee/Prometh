package io.github.pioterbee.prometh.ui

import android.Manifest
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.pioterbee.prometh.AppState
import io.github.pioterbee.prometh.CrashLog
import io.github.pioterbee.prometh.Prefs
import io.github.pioterbee.prometh.PromethApp
import io.github.pioterbee.prometh.core.InviteKind
import io.github.pioterbee.prometh.core.invitePreview

/** Ekrany aplikacji. */
sealed interface Screen {
    data object Contacts : Screen
    data object AddContact : Screen
    data object Settings : Screen
    data object Backup : Screen
    data class Chat(val contactId: Long, val focus: String? = null) : Screen
    data object Search : Screen
    data class ContactInfo(val contactId: Long) : Screen
    data object NewGroup : Screen
    data object NearbyAdd : Screen
    data class GroupChat(val groupId: String, val focus: String? = null) : Screen
    data class GroupInfo(val groupId: String) : Screen
}

/** Prosty stos ekranów — bez dodatkowych bibliotek nawigacji. */
class Navigator {
    val stack = mutableStateListOf<Screen>(Screen.Contacts)
    val current: Screen get() = stack.last()
    fun push(s: Screen) { stack.add(s) }
    fun replace(s: Screen) { stack[stack.lastIndex] = s }
    fun back(): Boolean = if (stack.size > 1) { stack.removeAt(stack.lastIndex); true } else false
}

@Composable
fun PromethRoot(pendingInvite: String?, onInviteHandled: () -> Unit) {
    val app = PromethApp.instance
    val context = LocalContext.current

    // Poprzednie uruchomienie zakończyło się awarią — pokazujemy przyczynę do skopiowania.
    var crash by remember { mutableStateOf(CrashLog.pending(context)) }
    crash?.let { report ->
        CrashReportDialog(report) {
            CrashLog.dismiss(context)
            crash = null
        }
    }

    app.startupError?.let {
        StartupErrorScreen(it)
        return
    }

    if (AppState.locked) {
        LockScreen()
        return
    }

    var onboardingDone by remember { mutableStateOf(Prefs.onboardingDone(context)) }
    // Odczyt licznika zmian — po ustawieniu profilu ekran się przełączy.
    val revision = AppState.revision
    val hasProfile = remember(revision) { core.profile().name.isNotEmpty() }

    if (!onboardingDone) {
        OnboardingScreen(onFinish = {
            Prefs.setOnboardingDone(context, true)
            onboardingDone = true
        })
        return
    }
    if (!hasProfile) {
        var restoring by remember { mutableStateOf(false) }
        if (restoring) RestoreScreen(onCancel = { restoring = false })
        else ProfileSetupScreen(onRestore = { restoring = true })
        return
    }

    val nav = remember { Navigator() }
    BackHandler(enabled = nav.stack.size > 1) { nav.back() }

    // Dotknięte powiadomienie o wiadomości → otwórz rozmowę.
    val pendingChat = AppState.pendingChatId
    LaunchedEffect(pendingChat) {
        if (pendingChat != null) {
            AppState.pendingChatId = null
            nav.stack.removeAll { it !is Screen.Contacts }
            nav.push(Screen.Chat(pendingChat))
        }
    }

    val pendingGroup = AppState.pendingGroupId
    LaunchedEffect(pendingGroup) {
        if (pendingGroup != null) {
            AppState.pendingGroupId = null
            nav.stack.removeAll { it !is Screen.Contacts }
            nav.push(Screen.GroupChat(pendingGroup))
        }
    }

    // Zgoda na powiadomienia (Android 13+) — pytamy raz, po założeniu profilu.
    val notifPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    LaunchedEffect(Unit) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !Prefs.askedNotifications(context)) {
            Prefs.setAskedNotifications(context)
            notifPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    when (val s = nav.current) {
        Screen.Contacts -> ContactsScreen(nav)
        Screen.AddContact -> AddContactScreen(nav)
        Screen.Backup -> BackupScreen(nav)
        Screen.Settings -> SettingsScreen(nav, onShowOnboarding = {
            Prefs.setOnboardingDone(context, false)
            onboardingDone = false
        })
        is Screen.Chat -> ChatScreen(nav, s.contactId, s.focus)
        Screen.Search -> SearchScreen(nav)
        is Screen.ContactInfo -> ContactInfoScreen(nav, s.contactId)
        Screen.NewGroup -> NewGroupScreen(nav)
        Screen.NearbyAdd -> NearbyAddScreen(nav)
        is Screen.GroupChat -> GroupChatScreen(nav, s.groupId, s.focus)
        is Screen.GroupInfo -> GroupInfoScreen(nav, s.groupId)
    }

    if (pendingInvite != null) {
        InviteLinkDialog(pendingInvite, nav, onDone = onInviteHandled)
    }
}

/** Potwierdzenie dodania kontaktu z klikniętego linku. */
@Composable
private fun InviteLinkDialog(link: String, nav: Navigator, onDone: () -> Unit) {
    val preview = remember(link) { runCatching { invitePreview(link) } }
    var error by remember(link) { mutableStateOf<String?>(null) }

    val p = preview.getOrNull()
    AlertDialog(
        onDismissRequest = onDone,
        title = { Text(if (p != null) "Dodać ${p.name}?" else "Nieprawidłowe zaproszenie") },
        text = {
            Text(
                error ?: when {
                    p == null -> preview.exceptionOrNull()?.userMessage() ?: ""
                    p.kind == InviteKind.LINK ->
                        "${p.name} zobaczy Twoją prośbę i musi ją zaakceptować. " +
                            "Po dodaniu porównajcie numer bezpieczeństwa, żeby mieć pewność, " +
                            "że nikt się nie podszywa."
                    else -> "Kontakt zostanie dodany."
                },
            )
        },
        confirmButton = {
            if (p != null && error == null) {
                TextButton(onClick = {
                    mutate { core.acceptInvite(link, now()) }
                        .onSuccess { id ->
                            onDone()
                            nav.push(Screen.Chat(id))
                        }
                        .onFailure { error = it.userMessage() }
                }) { Text("Dodaj") }
            } else {
                TextButton(onClick = onDone) { Text("OK") }
            }
        },
        dismissButton = {
            if (p != null && error == null) TextButton(onClick = onDone) { Text("Anuluj") }
        },
    )
}

@Composable
private fun StartupErrorScreen(t: Throwable) {
    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.padding(32.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text("Nie udało się uruchomić Prometh", style = MaterialTheme.typography.titleLarge)
            Text(
                "Bazy rozmów nie da się odczytać na tym urządzeniu. " +
                    "Może to się zdarzyć po przywróceniu telefonu z kopii albo zmianie blokady ekranu.\n\n" +
                    "Szczegóły: ${t.userMessage()}",
                modifier = Modifier.padding(top = 16.dp),
            )
        }
    }
}

/** Raport awarii poprzedniego uruchomienia — do skopiowania i przekazania. */
@Composable
private fun CrashReportDialog(report: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Prometh zamknął się z powodu błędu") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Raport jest tylko na tym telefonie i nie zawiera treści wiadomości. " +
                        "Skopiuj go i przekaż osobie, która rozwija aplikację.",
                    style = MaterialTheme.typography.bodySmall,
                )
                Text(
                    report.take(4000),
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier
                        .heightIn(max = 300.dp)
                        .verticalScroll(rememberScrollState()),
                )
            }
        },
        confirmButton = {
            TextButton(onClick = {
                context.getSystemService(android.content.ClipboardManager::class.java)
                    ?.setPrimaryClip(android.content.ClipData.newPlainText("Prometh — raport awarii", report))
                onDismiss()
            }) { Text("Kopiuj i zamknij") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Zamknij") } },
    )
}

