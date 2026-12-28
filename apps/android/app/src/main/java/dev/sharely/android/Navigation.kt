package dev.sharely.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.lifecycle.ViewModel

/** The four places along the bottom. */
enum class Tab(val label: String, val icon: ImageVector) {
    HOME("Home", Icons.Home),
    CHATS("Chats", Icons.Chat),
    PEOPLE("People", Icons.People),
    ME("Me", Icons.Me),
}

/** Screens that open over them and go back. */
enum class Screen { SELECT, SEND_TO, SENDING, INVITE, RECEIVE, HISTORY, LINKS, FOLDERS, NOTES, DEVICES, ACCOUNT, SETTINGS, CONTACTS, NOTICES, CONNECTION }

/** Where the user is; it outlives a turn of the phone. */
class Navigation : ViewModel() {
    var tab by mutableStateOf(Tab.HOME)
        private set

    /** The chat on the Chats tab. */
    var chat by mutableStateOf<String?>(null)

    /** Which files the Select files screen opens with. */
    var kind by mutableStateOf(Kind.IMAGES)

    /** Whom the chosen files go to at once, when the user started from a person. */
    var sendTo by mutableStateOf<Receiver?>(null)

    /** A Sharely link that was scanned, for the Links screen. */
    var scannedLink by mutableStateOf<String?>(null)

    /** Someone's code that was scanned, for the contacts screen. */
    var scannedCode by mutableStateOf<String?>(null)

    /** When the Receive screen was opened, in milliseconds; coming back to it is not opening it. */
    var receivingSince = 0L
        private set

    private val over = mutableStateListOf<Screen>()
    val screen: Screen? get() = over.lastOrNull()

    fun show(tab: Tab) {
        over.clear()
        this.tab = tab
    }

    fun open(screen: Screen) {
        if (screen == Screen.RECEIVE) receivingSince = System.currentTimeMillis()
        over.remove(screen)
        over.add(screen)
    }

    /** Open [screen] and forget the ones passed on the way, so that back leads to the tab. */
    fun replaceAll(screen: Screen) {
        over.clear()
        over.add(screen)
    }

    fun back() {
        over.removeLastOrNull()
    }

    fun openChat(key: String) {
        chat = key
        show(Tab.CHATS)
    }

    fun select(kind: Kind, to: Receiver? = null) {
        sendTo = to
        this.kind = kind
        open(Screen.SELECT)
    }
}
