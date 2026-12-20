package dev.sharely.android

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ScrollableTabRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val sharely = Sharely.get(this)
        val openError = sharely.openError
        setContent {
            MaterialTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    if (openError != null) {
                        StartupProblem(openError) {
                            sharely.eraseThisDevice()
                            recreate()
                        }
                        return@Surface
                    }
                    var tab by rememberSaveable { mutableIntStateOf(0) }
                    Column {
                        ScrollableTabRow(selectedTabIndex = tab) {
                            TABS.forEachIndexed { index, title ->
                                Tab(selected = tab == index, onClick = { tab = index }, text = { Text(title) })
                            }
                        }
                        when (tab) {
                            0 -> NearbyScreen(sharely)
                            1 -> InboxScreen(sharely)
                            2 -> PeopleScreen(sharely)
                            3 -> LinksScreen(sharely)
                            4 -> ClipboardScreen(sharely)
                            5 -> NotesScreen(sharely)
                            6 -> FoldersScreen(sharely)
                            7 -> HistoryScreen(sharely)
                            else -> AccountScreen(sharely)
                        }
                    }
                }
            }
        }
    }

    private companion object {
        val TABS = listOf("Nearby", "Inbox", "People", "Links", "Clipboard", "Notes", "Folders", "History", "Account")
    }
}
