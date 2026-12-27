package dev.sharely.android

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
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ScrollableTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRowDefaults.tabIndicatorOffset
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.getValue
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.core.content.IntentCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private var sharedFile by mutableStateOf<Uri?>(null)
    private var selectedTab by mutableIntStateOf(0)
    private var showWelcome by mutableStateOf(false)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // The ribbon runs under the system bars; the screens keep clear of them.
        enableEdgeToEdge()
        val currentHandler = Thread.getDefaultUncaughtExceptionHandler()
        if (currentHandler !is CrashHandler) {
            Thread.setDefaultUncaughtExceptionHandler(CrashHandler(applicationContext, currentHandler))
        }
        val sharely = Sharely.get(this)
        if (sharely.backgroundDocumentSyncEnabled) DocumentSyncWorker.enable(this)
        val openError = sharely.openError
        sharedFile = sharedFileUri(intent)
        selectedTab = if (intent?.getBooleanExtra(EXTRA_OPEN_INBOX, false) == true) INBOX_TAB else 0
        showWelcome = !getSharedPreferences("sharely", MODE_PRIVATE).getBoolean("welcome_complete", false)
        if (openError == null) {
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
                    Column {
                        // The selected tab sits in a pill that glides to the next one.
                        ScrollableTabRow(
                            selectedTabIndex = selectedTab,
                            modifier = Modifier
                                .padding(horizontal = 12.dp, vertical = 8.dp)
                                .glass(RoundedCornerShape(50)),
                            containerColor = Color.Transparent,
                            contentColor = MaterialTheme.colorScheme.onSurface,
                            edgePadding = 6.dp,
                            indicator = { positions ->
                                Box(
                                    Modifier
                                        .tabIndicatorOffset(positions[selectedTab])
                                        .fillMaxHeight()
                                        .padding(horizontal = 4.dp, vertical = 6.dp)
                                        .clip(RoundedCornerShape(50))
                                        .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.18f)),
                                )
                            },
                            divider = {},
                        ) {
                            TABS.forEachIndexed { index, title ->
                                Tab(selected = selectedTab == index, onClick = { selectedTab = index }, text = { Text(title) })
                            }
                        }
                        val requests by IncomingFiles.requests.collectAsState()
                        requests.firstOrNull()?.takeIf { selectedTab != INBOX_TAB }?.let { request ->
                            Row(
                                Modifier.padding(horizontal = 20.dp, vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text("${request.senderName} wants to send you a file", modifier = Modifier.weight(1f))
                                TextButton(onClick = { selectedTab = INBOX_TAB }) { Text("Open") }
                            }
                        }
                        when (selectedTab) {
                            0 -> NearbyScreen(sharely, sharedFile)
                            1 -> InboxScreen(sharely)
                            2 -> PeopleScreen(sharely)
                            3 -> LinksScreen(sharely)
                            4 -> ClipboardScreen(sharely)
                            5 -> NotesScreen(sharely)
                            6 -> FoldersScreen(sharely)
                            7 -> HistoryScreen(sharely)
                            8 -> SettingsScreen(sharely)
                            else -> AccountScreen(sharely)
                        }
                    }
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        sharedFile = sharedFileUri(intent)
        if (sharedFile != null) selectedTab = 0
        else if (intent.getBooleanExtra(EXTRA_OPEN_INBOX, false)) selectedTab = INBOX_TAB
    }

    override fun onStart() {
        super.onStart()
        IncomingFiles.appVisible = true
    }

    override fun onStop() {
        IncomingFiles.appVisible = false
        super.onStop()
    }

    private fun sharedFileUri(intent: Intent?): Uri? = when {
        intent?.action != Intent.ACTION_SEND -> null
        intent.type == null -> null
        else -> IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
            ?: intent.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri
    }

    companion object {
        /** Set on the intent of a notification about an incoming file. */
        const val EXTRA_OPEN_INBOX = "open_inbox"
        private const val INBOX_TAB = 1
        private const val REQUEST_POLL_MILLIS = 5_000L
        private val TABS = listOf("Nearby", "Inbox", "People", "Links", "Clipboard", "Notes", "Folders", "History", "Settings", "Account")
    }
}
