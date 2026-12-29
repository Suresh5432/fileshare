package dev.sharely.android

import androidx.activity.compose.BackHandler
import androidx.activity.viewModels
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.Composable
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import androidx.core.content.IntentCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.ChatList
import uniffi.sharely_ffi.PersonState

class MainActivity : ComponentActivity() {
    private var showWelcome by mutableStateOf(false)
    private val navigation: Navigation by viewModels()
    private val selection: Selection by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // The page's colour runs under the system bars; the screens keep clear of them.
        enableEdgeToEdge()
        val currentHandler = Thread.getDefaultUncaughtExceptionHandler()
        if (currentHandler !is CrashHandler) {
            Thread.setDefaultUncaughtExceptionHandler(CrashHandler(applicationContext, currentHandler))
        }
        val sharely = Sharely.get(this)
        if (sharely.backgroundDocumentSyncEnabled) DocumentSyncWorker.enable(this)
        val openError = sharely.openError
        // Not again when the activity is made anew, for example as the phone turns.
        if (savedInstanceState == null) follow(intent)
        showWelcome = !getSharedPreferences("sharely", MODE_PRIVATE).getBoolean("welcome_complete", false)
        if (openError == null) {
            ChatWorker.enable(this)
            // Another device may ask to send while the app is open, push or no push.
            lifecycleScope.launch {
                repeatOnLifecycle(Lifecycle.State.STARTED) {
                    while (true) {
                        runCatching { io { IncomingFiles.checkRequests(applicationContext) } }
                        delay(REQUEST_POLL_MILLIS)
                    }
                }
            }
        }
        setContent {
            LaunchedEffect(sharely) {
                runCatching { io { sharely.client.resumeBackgroundSends() } }
                runCatching { io { sharely.flushCrashReports() } }
                runCatching { io { sharely.registerPush() } }
                runCatching { io { Updates.look(applicationContext) } }
            }
            SharelyTheme {
                Box(modifier = Modifier.fillMaxSize().safeDrawingPadding()) {
                    if (openError != null) {
                        StartupProblem(openError) {
                            sharely.eraseThisDevice()
                            recreate()
                        }
                        return@Box
                    }
                    if (showWelcome) {
                        WelcomeScreen {
                            getSharedPreferences("sharely", MODE_PRIVATE)
                                .edit().putBoolean("welcome_complete", true).apply()
                            showWelcome = false
                        }
                        return@Box
                    }
                    LaunchedEffect(Unit) { Myself.refresh(this@MainActivity) }
                    val chats by Chats.list.collectAsState()
                    if (chats != null) AskForNotices()
                    Column {
                        Notices()
                        Box(Modifier.weight(1f)) { Where(sharely) }
                        if (navigation.screen == null && (navigation.tab != Tab.CHATS || navigation.chat == null)) BottomBar()
                    }
                }
            }
        }
    }

    /** The screen the user is on. */
    @Composable
    private fun Where(sharely: Sharely) {
        val back = navigation::back
        val scan = rememberQrScanner(::scanned)
        BackHandler(navigation.screen != null || navigation.tab != Tab.HOME) {
            if (navigation.screen != null) back() else navigation.show(Tab.HOME)
        }
        when (navigation.screen) {
            Screen.SELECT -> SelectScreen(selection, navigation.kind, { navigation.kind = it }, back) {
                val to = navigation.sendTo
                if (to != null && Outgoing.start(this, selection.files.toList(), to)) {
                    selection.files.clear()
                    navigation.sendTo = null
                    navigation.replaceAll(Screen.SENDING)
                } else {
                    navigation.open(Screen.SEND_TO)
                }
            }
            Screen.SEND_TO -> SendToScreen(
                sharely, selection, back,
                onSending = { navigation.replaceAll(Screen.SENDING) },
                onLink = { navigation.open(Screen.LINKS) },
                onScan = scan,
                onSignIn = { navigation.open(Screen.ACCOUNT) },
            )
            Screen.INVITE -> SendToScreen(
                sharely, selection, back,
                onSending = back,
                onLink = {
                    Outgoing.sending.value?.files?.firstOrNull()?.let {
                        selection.files.clear()
                        selection.files.add(it.file)
                    }
                    navigation.open(Screen.LINKS)
                },
                onScan = scan,
                onSignIn = { navigation.open(Screen.ACCOUNT) },
                invite = true,
            )
            Screen.SENDING -> SendingScreen(back, navigation::openChat, { navigation.open(Screen.INVITE) }) { navigation.open(Screen.HISTORY) }
            Screen.RECEIVE -> ReceiveScreen(sharely, navigation.receivingSince, back, onConnected = { navigation.open(Screen.CONNECTION) }, onAll = { navigation.open(Screen.HISTORY) }) { files ->
                selection.files.clear()
                selection.files.addAll(files)
                navigation.open(Screen.SEND_TO)
            }
            Screen.HISTORY -> HistoryScreen(sharely, back)
            Screen.LINKS -> LinksScreen(sharely, selection.files.firstOrNull(), navigation.scannedLink, { navigation.scannedLink = null }, back)
            Screen.FOLDERS -> FoldersScreen(sharely, back)
            Screen.NOTES -> NotesScreen(sharely, back)
            Screen.DEVICES -> AccountScreen(sharely, devicesOnly = true, onBack = back)
            Screen.ACCOUNT -> AccountScreen(sharely, devicesOnly = false, onBack = back)
            Screen.SETTINGS -> AccountScreen(sharely, devicesOnly = false, onBack = back, startsAtSettings = true)
            Screen.NOTICES -> NoticesScreen(sharely, back, { navigation.open(Screen.SETTINGS) }) { one ->
                when {
                    one.chat != null -> navigation.openChat(one.chat!!)
                    one.kind == uniffi.sharely_ffi.NoticeKind.PEOPLE -> navigation.show(Tab.PEOPLE)
                    else -> navigation.open(Screen.HISTORY)
                }
            }
            Screen.CONNECTION -> ConnectionScreen(sharely, back, scan)
            Screen.CONTACTS -> ContactsScreen(sharely, navigation.scannedCode, { navigation.scannedCode = null }, back)
            null -> when (navigation.tab) {
                Tab.HOME -> HomeScreen(sharely, { navigation.select(it) }, navigation::open, scan, navigation::openChat) { navigation.select(Kind.IMAGES, it) }
                Tab.CHATS -> ChatsScreen(navigation.chat, { navigation.open(Screen.ACCOUNT) }) { navigation.chat = it }
                Tab.PEOPLE -> PeopleScreen(navigation::openChat, { navigation.open(Screen.CONTACTS) }, scan) { navigation.open(Screen.ACCOUNT) }
                Tab.ME -> MeScreen(navigation::open)
            }
        }
    }

    /** A QR code: a Sharely link, a web page of Sharely, or someone's code. */
    private fun scanned(text: String) {
        val server = Sharely.get(this).serverUrl?.let { Uri.parse(it).host }
        val address = Uri.parse(text)
        when {
            address.scheme == "https" && address.host == server && address.path?.startsWith("/l/nearby") == true -> follow(uniffi.sharely_ffi.readNearbyCode(text))
            address.scheme == "https" && Regex("/l/[0-9a-f]{32}").matches(address.path.orEmpty()) -> {
                navigation.scannedLink = text
                navigation.open(Screen.LINKS)
            }
            Regex("[0-9a-fA-F]{64}|[0-9a-fA-F]{128}").matches(text) -> {
                navigation.scannedCode = text
                navigation.open(Screen.CONTACTS)
            }
            else -> toast("That is not a Sharely code.")
        }
    }

    /** Go to whoever shows this code: to send to them, or to join their connection. */
    private fun follow(code: uniffi.sharely_ffi.NearbyCode?) {
        when (code) {
            is uniffi.sharely_ffi.NearbyCode.Room -> {
                Rooms.seek(code.code)
                if (navigation.screen == Screen.SEND_TO) return
                navigation.open(if (selection.files.isEmpty()) Screen.SELECT else Screen.SEND_TO)
            }
            is uniffi.sharely_ffi.NearbyCode.Connection -> {
                navigation.open(Screen.CONNECTION)
                lifecycleScope.launch {
                    Rooms.enter(this@MainActivity, code, receiving = false)
                    runCatching { io { Rooms.join(code.id) } }.onFailure { toast(it.userMessage()) }
                    Rooms.leave(code)
                }
            }
            null -> toast("That is not a Sharely code.")
        }
    }

    /** What just happened, on top of any screen: a sender who waits, a message, a request. */
    @Composable
    private fun Notices() {
        val requests by IncomingFiles.requests.collectAsState()
        requests.firstOrNull()?.takeIf { navigation.screen != Screen.RECEIVE }?.let { request ->
            Column(Modifier.padding(horizontal = 12.dp, vertical = 6.dp).card()) {
                CardRow("${request.senderName} wants to send you a file", start = { Badge(Icons.Receive, Tint.green, MaterialTheme.shapes.extraSmall, tint = Tint.greenInk) }) {
                    Pill("Open") { navigation.open(Screen.RECEIVE) }
                }
            }
        }
        val question by Asking.question.collectAsState()
        question?.takeIf { navigation.screen != Screen.RECEIVE }?.let {
            Column(Modifier.padding(horizontal = 12.dp, vertical = 6.dp)) { AskAboutFile() }
        }
        if (navigation.screen != Screen.RECEIVE) Column(Modifier.padding(horizontal = 12.dp)) { RoomQuestions { navigation.open(Screen.CONNECTION) } }
        val room by Rooms.state.collectAsState()
        room?.connection?.takeIf { navigation.screen != Screen.CONNECTION }?.let {
            val names = room?.peers.orEmpty().filter { it.link == uniffi.sharely_ffi.NearbyLink.CONNECTED }.map { it.name }
            Column(Modifier.padding(horizontal = 12.dp, vertical = 6.dp).card()) {
                CardRow("Connected", namesOf(names), { navigation.open(Screen.CONNECTION) }, start = { Badge(Icons.People, Tint.green, MaterialTheme.shapes.extraSmall, tint = Tint.greenInk) }) { Drawing(Icons.Next, 18.dp) }
            }
        }
        val update by Updates.notice.collectAsState()
        update?.takeIf { navigation.screen == null && navigation.tab == Tab.HOME }?.let { version ->
            Column(Modifier.padding(horizontal = 12.dp, vertical = 6.dp).card()) {
                CardRow("Sharely $version is out", "Download it from the website and install it. Your files stay.", { Updates.open(this@MainActivity) }, start = { Badge(Icons.Receive, Tint.blue, MaterialTheme.shapes.extraSmall, tint = Tint.blueInk) }) {
                    IconAction(Icons.Close, "Not now", { Updates.putAway(this@MainActivity) })
                }
            }
        }
        val news by Chats.notice.collectAsState()
        news?.let { notice ->
            LaunchedEffect(notice) {
                delay(NOTICE_MILLIS)
                Chats.notice.value = null
            }
            Column(Modifier.padding(horizontal = 12.dp, vertical = 6.dp).card()) {
                CardRow(notice.title, notice.text, {
                    Chats.notice.value = null
                    notice.chat?.let(navigation::openChat) ?: navigation.show(Tab.PEOPLE)
                }, start = { Face(null, notice.title, 40.dp) }) {
                    IconAction(Icons.Close, "Dismiss", { Chats.notice.value = null })
                }
            }
        }
    }

    @Composable
    private fun BottomBar() {
        val chats by Chats.list.collectAsState()
        Row(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surface).padding(vertical = 6.dp)) {
            Tab.entries.forEach { tab ->
                val on = navigation.tab == tab
                val ink = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
                Box(
                    Modifier
                        .weight(1f)
                        .clip(MaterialTheme.shapes.small)
                        .clickable(role = Role.Tab) { navigation.show(tab) }
                        .semantics { selected = on }
                        .padding(vertical = 6.dp),
                    contentAlignment = Alignment.TopCenter,
                ) {
                    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Drawing(tab.icon, 24.dp, ink)
                        Text(tab.label, color = ink, style = MaterialTheme.typography.labelMedium)
                    }
                    Unread(chats?.let { waitingOn(tab, it) } ?: 0u, Modifier.offset(x = 16.dp, y = (-4).dp))
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        follow(intent)
    }

    /** Go where a notification, or files shared with the app, lead. */
    private fun follow(intent: Intent?) {
        val shared = sharedFiles(intent)
        val chat = intent?.getStringExtra(EXTRA_OPEN_CHAT)
        when {
            shared.isNotEmpty() -> {
                selection.files.clear()
                selection.add(shared.mapNotNull { runCatching { pickedFile(it) }.getOrNull() })
                navigation.show(Tab.HOME)
                navigation.open(Screen.SEND_TO)
            }
            chat != null -> navigation.openChat(chat)
            intent?.getBooleanExtra(EXTRA_OPEN_PEOPLE, false) == true -> navigation.show(Tab.PEOPLE)
            intent?.getBooleanExtra(EXTRA_OPEN_INBOX, false) == true -> navigation.open(Screen.RECEIVE)
        }
    }

    override fun onStart() {
        super.onStart()
        IncomingFiles.appVisible = true
        Chats.show(this)
    }

    override fun onStop() {
        IncomingFiles.appVisible = false
        Chats.hide()
        super.onStop()
    }

    /** Unread messages for the Chats tab; requests and invitations for the People tab. */
    private fun waitingOn(tab: Tab, chats: ChatList): UInt = when (tab) {
        Tab.CHATS -> chats.chats.filterNot { it.muted }.sumOf { it.unread }
        Tab.PEOPLE -> (chats.people.people.count { it.state == PersonState.ASKS } + chats.people.groups.count { !it.accepted }).toUInt()
        else -> 0u
    }

    /**
     * Files another app shares. Only what that app may read itself: with a path or an
     * address of Sharely's own it could have the user send Sharely's private files.
     */
    private fun sharedFiles(intent: Intent?): List<Uri> = sharedAddresses(intent).filter {
        it.scheme == ContentResolver.SCHEME_CONTENT && it.authority?.substringAfterLast('@') != "$packageName.files"
    }

    private fun sharedAddresses(intent: Intent?): List<Uri> = when (intent?.action) {
        Intent.ACTION_SEND -> listOfNotNull(
            IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
                ?: intent.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri,
        )
        Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
        else -> emptyList()
    }

    companion object {
        /** Set on the intent of a notification about an incoming file. */
        const val EXTRA_OPEN_INBOX = "open_inbox"
        /** The key of the chat a notification is about. */
        const val EXTRA_OPEN_CHAT = "open_chat"
        const val EXTRA_OPEN_PEOPLE = "open_people"
        private const val NOTICE_MILLIS = 8_000L
        private const val REQUEST_POLL_MILLIS = 5_000L
    }
}
