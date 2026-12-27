package dev.sharely.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel

/** The files chosen so far; it outlives a visit to another screen. */
class Selection : ViewModel() {
    val files = mutableStateListOf<PickedFile>()
    val size: Long get() = files.sumOf { it.size }

    operator fun contains(file: PickedFile) = files.any { it.uri == file.uri }

    fun toggle(file: PickedFile) {
        if (!files.removeAll { it.uri == file.uri }) files.add(file)
    }

    fun add(more: List<PickedFile>) = more.forEach { if (it !in this) files.add(it) }
}

/** Pick files from the phone: pictures by day or folder, the rest with Android's own list. */
@Composable
fun SelectScreen(selection: Selection, kind: Kind, onKind: (Kind) -> Unit, onBack: () -> Unit, onSend: () -> Unit) {
    val context = LocalContext.current
    var byFolder by remember { mutableIntStateOf(0) }
    var search by remember { mutableStateOf<String?>(null) }
    var asked by remember { mutableIntStateOf(0) }
    var items by remember(kind) { mutableStateOf<List<LibraryItem>?>(null) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { asked += 1 }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        selection.add(uris.map(context::pickedFile))
    }
    val listed = libraryPermissions(kind) != null
    val allowed = remember(kind, asked) { context.mayList(kind) }
    LaunchedEffect(kind, asked) {
        if (allowed) items = runCatching { io { context.library(kind) } }.getOrDefault(emptyList())
    }

    Column(Modifier.fillMaxSize()) {
        TopLine("Select files", onBack) {
            if (listed && allowed) IconAction(if (search == null) Icons.Search else Icons.Close, if (search == null) "Search" else "Close search", { search = if (search == null) "" else null })
        }
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp)) {
            Kind.entries.forEach { one ->
                val on = one == kind
                Column(
                    Modifier.clickable(role = Role.Tab) { onKind(one) }.semantics { selected = on }.padding(horizontal = 12.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(
                        one.label,
                        color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.titleSmall,
                        modifier = Modifier.padding(vertical = 12.dp),
                    )
                    Box(Modifier.size(28.dp, 3.dp).clip(CircleShape).background(if (on) MaterialTheme.colorScheme.primary else Color.Transparent))
                }
            }
        }
        Box(Modifier.weight(1f)) {
            when {
                !listed -> Chosen(selection, kind) { picker.launch(kind.types.toTypedArray()) }
                !allowed -> Page {
                    Hint("To list your ${kind.label.lowercase()} here, Sharely needs your OK to see them. Only what you send leaves your phone.")
                    WideButton("Allow") { permission.launch(libraryPermissions(kind)!!) }
                    // After two refusals Android does not ask again; this way always works.
                    BigButton("Choose from the phone's own list", kind.icon, null, Modifier.fillMaxWidth()) { picker.launch(kind.types.toTypedArray()) }
                    if (selection.files.isNotEmpty()) ChosenRows(selection)
                }
                else -> Grid(
                    selection, kind, items, byFolder, { byFolder = it }, search, { search = it },
                    onMore = if (context.listsSome(kind)) ({ permission.launch(libraryPermissions(kind)!!) }) else null,
                )
            }
        }
        Row(
            Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surface).padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val count = selection.files.size
            Column(Modifier.weight(1f)) {
                Text(if (count == 0) "Nothing selected" else "$count selected", style = MaterialTheme.typography.titleMedium)
                if (count > 0) Text(formatBytes(selection.size.toULong()), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            BigButton("Send", Icons.Send, SendBlue, Modifier.weight(1.2f), enabled = count > 0, onClick = onSend)
        }
    }
}

@Composable
private fun Chosen(selection: Selection, kind: Kind, onPick: () -> Unit) = Page {
    Hint(if (kind == Kind.DOCS) "Choose documents from your phone." else "Choose any files from your phone.")
    BigButton("Choose ${kind.label.lowercase()}", kind.icon, null, Modifier.fillMaxWidth(), onClick = onPick)
    ChosenRows(selection)
}

@Composable
private fun ChosenRows(selection: Selection) = RowsCard(selection.files.toList()) { file ->
    CardRow(file.name, formatBytes(file.size.toULong()), start = { FilePicture(file) }) {
        IconAction(Icons.Close, "Take out ${file.name}", { selection.toggle(file) })
    }
}

@Composable
private fun Grid(
    selection: Selection,
    kind: Kind,
    items: List<LibraryItem>?,
    byFolder: Int,
    onByFolder: (Int) -> Unit,
    search: String?,
    onSearch: (String) -> Unit,
    onMore: (() -> Unit)?,
) {
    val shown = remember(items, search, byFolder) {
        items.orEmpty()
            .filter { search.isNullOrBlank() || it.file.name.contains(search.trim(), ignoreCase = true) }
            .groupBy { if (byFolder == 1) it.folder else dayName(it.addedAt) }
    }
    val columns = if (kind == Kind.MUSIC) 1 else 4
    LazyVerticalGrid(
        GridCells.Fixed(columns),
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        horizontalArrangement = Arrangement.spacedBy(7.dp),
        verticalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        val whole: androidx.compose.foundation.lazy.grid.LazyGridItemSpanScope.() -> GridItemSpan = { GridItemSpan(maxLineSpan) }
        item(span = whole) {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (search != null) {
                    OutlinedTextField(search, onSearch, placeholder = { Text("Search by name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                }
                Segments(listOf("Recent", "Folders"), byFolder, onByFolder)
                onMore?.let { Pill("You allowed only some. Allow more", strong = false, onClick = it) }
                if (items == null) Hint("Looking…")
                else if (shown.isEmpty()) Hint(if (search.isNullOrBlank()) "No ${kind.label.lowercase()} on this phone." else "Nothing has that name.")
            }
        }
        shown.forEach { (title, group) ->
            item(key = "title $title", span = whole) {
                val all = group.all { it.file in selection }
                Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
                    Text(
                        "  ${group.size} ${if (group.size == 1) "item" else "items"}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        if (all) "None" else "All",
                        color = MaterialTheme.colorScheme.primary,
                        style = MaterialTheme.typography.labelLarge,
                        modifier = Modifier
                            .clip(CircleShape)
                            .clickable(role = Role.Button, onClickLabel = "Select ${if (all) "none" else "all"} of $title") {
                                group.forEach { if ((it.file in selection) == all) selection.toggle(it.file) }
                            }
                            .padding(horizontal = 12.dp, vertical = 8.dp),
                    )
                }
            }
            items(group, key = { it.file.uri.toString() }) { item ->
                val on = item.file in selection
                if (kind == Kind.MUSIC) {
                    Column(Modifier.fillMaxWidth().card(MaterialTheme.shapes.small)) {
                        CardRow(item.file.name, formatBytes(item.file.size.toULong()), onClick = { selection.toggle(item.file) }, start = { KindBadge(kind) }) { Tick(on) }
                    }
                } else {
                    Box(
                        Modifier
                            .aspectRatio(1f)
                            .clip(RoundedCornerShape(15.dp))
                            .background(MaterialTheme.colorScheme.surfaceVariant)
                            .clickable(role = Role.Checkbox) { selection.toggle(item.file) }
                            .semantics {
                                contentDescription = item.file.name
                                selected = on
                            },
                    ) {
                        Thumbnail(item.file)
                        if (kind == Kind.VIDEOS) Box(Modifier.align(Alignment.Center).size(30.dp).clip(CircleShape).background(Color(0x88000000)), contentAlignment = Alignment.Center) { Drawing(Icons.Video, 17.dp, Color.White) }
                        Box(Modifier.align(Alignment.TopEnd).padding(6.dp)) { Tick(on) }
                    }
                }
            }
        }
        item(span = whole) { Box(Modifier.height(4.dp)) }
    }
}

@Composable
private fun Tick(on: Boolean) {
    Box(
        Modifier
            .size(22.dp)
            .clip(CircleShape)
            .background(if (on) ButtonBlue else Color(0x55000000))
            .border(1.5.dp, Color.White, CircleShape),
        contentAlignment = Alignment.Center,
    ) { if (on) Drawing(Icons.Done, 13.dp, Color.White) }
}

/** The small picture of a file, once it is there; nothing before. */
@Composable
private fun Thumbnail(file: PickedFile, onNone: @Composable () -> Unit = {}) {
    val context = LocalContext.current
    var image by remember(file.uri) { mutableStateOf(Thumbnails.known(file)) }
    LaunchedEffect(file.uri) { if (image == null) image = io { Thumbnails.load(context, file) } }
    val known = image
    if (known != null) Image(known, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
    else onNone()
}

/** A file in a list: its small picture, or a drawing of its kind. */
@Composable
fun FilePicture(file: PickedFile, size: Dp = 48.dp) {
    val kind = Kind.of(file.type)
    if (kind != Kind.IMAGES && kind != Kind.VIDEOS) return KindBadge(kind, size)
    Box(Modifier.size(size).clip(RoundedCornerShape(13.dp))) { Thumbnail(file) { KindBadge(kind, size) } }
}
