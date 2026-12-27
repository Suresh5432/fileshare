package dev.sharely.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalView
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** The top of every screen: its name, a way back where there is one, and what it offers. */
@Composable
fun TopLine(title: String, onBack: (() -> Unit)? = null, close: Boolean = false, actions: @Composable RowScope.() -> Unit = {}) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(start = if (onBack == null) 20.dp else 6.dp, end = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (onBack != null) IconAction(if (close) Icons.Close else Icons.Back, if (close) "Close" else "Back", onBack)
        Text(
            title,
            style = if (onBack == null) MaterialTheme.typography.headlineSmall else MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.Bold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f).semantics { heading() },
        )
        actions()
    }
}

@Composable
fun IconAction(icon: ImageVector, label: String, onClick: () -> Unit, enabled: Boolean = true) =
    IconButton(onClick = onClick, enabled = enabled) { Icon(icon, contentDescription = label) }

/** A small round-ended button for the top of a screen or the end of a row. */
@Composable
fun Pill(text: String, icon: ImageVector? = null, strong: Boolean = true, enabled: Boolean = true, onClick: () -> Unit) {
    val ink = if (strong) Color.White else MaterialTheme.colorScheme.onPrimaryContainer
    Row(
        Modifier
            .alpha(if (enabled) 1f else 0.5f)
            .clip(CircleShape)
            .background(if (strong) ButtonBlue else MaterialTheme.colorScheme.primaryContainer)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .defaultMinSize(minHeight = 40.dp)
            .padding(horizontal = 15.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        icon?.let { Drawing(it, 17.dp, ink) }
        Text(text, color = ink, style = MaterialTheme.typography.labelLarge, maxLines = 1)
    }
}

/** One of the big buttons at the foot of a screen. [back] null draws an outline-like quiet one. */
@Composable
fun BigButton(text: String, icon: ImageVector, back: Brush?, modifier: Modifier = Modifier, enabled: Boolean = true, onClick: () -> Unit) {
    val ink = if (back == null) MaterialTheme.colorScheme.onPrimaryContainer else Color.White
    Row(
        modifier
            .alpha(if (enabled) 1f else 0.45f)
            .heightIn(min = 56.dp)
            .clip(RoundedCornerShape(18.dp))
            .background(back ?: SolidColor(MaterialTheme.colorScheme.primaryContainer))
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally),
    ) {
        Drawing(icon, 22.dp, ink)
        Text(text, color = ink, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, maxLines = 1)
    }
}

/** The page under a [TopLine]; it scrolls. */
@Composable
fun Page(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 6.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        content = content,
    )
}

@Composable
fun Heading(text: String, action: String? = null, onAction: () -> Unit = {}) {
    Row(Modifier.fillMaxWidth().padding(start = 6.dp, top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(text, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f).semantics { heading() })
        action?.let {
            Text(
                it,
                color = MaterialTheme.colorScheme.primary,
                style = MaterialTheme.typography.labelLarge,
                modifier = Modifier.clip(CircleShape).clickable(role = Role.Button, onClick = onAction).padding(horizontal = 10.dp, vertical = 8.dp),
            )
        }
    }
}

/** A card whose rows are parted by thin lines; [CardRow]s go in it. */
@Composable
fun <T> RowsCard(rows: List<T>, row: @Composable (T) -> Unit) {
    if (rows.isEmpty()) return
    Column(Modifier.fillMaxWidth().card()) {
        rows.forEachIndexed { at, one ->
            if (at > 0) HorizontalDivider(Modifier.padding(horizontal = 14.dp), color = MaterialTheme.colorScheme.outlineVariant)
            row(one)
        }
    }
}

@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
fun CardRow(
    title: String,
    detail: String? = null,
    onClick: (() -> Unit)? = null,
    enabled: Boolean = true,
    isError: Boolean = false,
    progress: Float? = null,
    onHold: (() -> Unit)? = null,
    start: @Composable () -> Unit,
    end: @Composable RowScope.() -> Unit = {},
) {
    Row(
        Modifier
            .fillMaxWidth()
            .then(
                when {
                    onHold != null -> Modifier.combinedClickable(enabled = enabled, onLongClick = onHold, onClick = onClick ?: {})
                    onClick != null -> Modifier.clickable(enabled = enabled, onClick = onClick)
                    else -> Modifier
                },
            )
            .heightIn(min = 64.dp)
            .padding(horizontal = 14.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        start()
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            progress?.let {
                LinearProgressIndicator(
                    progress = { it },
                    modifier = Modifier.fillMaxWidth(),
                    color = ButtonBlue,
                    trackColor = MaterialTheme.colorScheme.surfaceVariant,
                    drawStopIndicator = {},
                )
            }
            detail?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = if (isError) 4 else 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        end()
    }
}

/** A row that leads to another screen. */
@Composable
fun LinkRow(title: String, icon: ImageVector, back: Color, ink: Color, detail: String? = null, onClick: () -> Unit) =
    CardRow(title, detail, onClick, start = { Badge(icon, back, RoundedCornerShape(13.dp), tint = ink) }, end = {
        Drawing(Icons.Next, 18.dp, MaterialTheme.colorScheme.onSurfaceVariant)
    })

/** Two or more views of one screen, side by side. */
@Composable
fun Segments(choices: List<String>, chosen: Int, onChoose: (Int) -> Unit) {
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(MaterialTheme.colorScheme.surfaceVariant).padding(4.dp)) {
        choices.forEachIndexed { at, label ->
            val on = at == chosen
            Box(
                Modifier
                    .weight(1f)
                    .clip(RoundedCornerShape(11.dp))
                    .background(if (on) ButtonBlue else Color.Transparent)
                    .clickable(role = Role.Tab) { onChoose(at) }
                    .semantics { selected = on }
                    .heightIn(min = 40.dp),
                contentAlignment = Alignment.Center,
            ) { Text(label, color = if (on) Color.White else MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelLarge) }
        }
    }
}

/** Blue figures under a card's picture, for example "Speed 28 MB/s". The one at [wide] needs more room. */
@Composable
fun Figures(vararg figures: Pair<String, String>, wide: Int = -1) {
    Row(Modifier.fillMaxWidth().background(ButtonBlue).padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        figures.forEachIndexed { at, (label, value) ->
            if (at > 0) Box(Modifier.width(1.dp).height(30.dp).background(Color.White.copy(alpha = 0.35f)))
            Column(Modifier.weight(if (at == wide) 1.5f else 1f), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(label, color = Color.White, style = MaterialTheme.typography.bodySmall)
                Text(value, color = Color.White, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold, maxLines = 1)
            }
        }
    }
}

/** Quiet words in the middle of a page. */
@Composable
fun Hint(text: String, isError: Boolean = false) = Text(
    text,
    style = MaterialTheme.typography.bodyMedium,
    color = if (isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
    modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp),
    textAlign = androidx.compose.ui.text.style.TextAlign.Center,
)

/** The kind of a file, by its drawing and colour. */
enum class Kind(val label: String, val icon: ImageVector, val color: Color, val types: List<String>) {
    IMAGES("Images", Icons.Image, Color(0xFF1F7AE0), listOf("image/*")),
    VIDEOS("Videos", Icons.Video, Color(0xFFD6249F), listOf("video/*")),
    DOCS(
        "Docs", Icons.Doc, Color(0xFF17884A),
        listOf(
            "application/pdf", "text/*", "application/msword", "application/rtf", "application/epub+zip",
            "application/vnd.ms-excel", "application/vnd.ms-powerpoint",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            "application/vnd.oasis.opendocument.text", "application/vnd.oasis.opendocument.spreadsheet",
            "application/vnd.oasis.opendocument.presentation",
        ),
    ),
    MUSIC("Music", Icons.Music, Color(0xFFB86E00), listOf("audio/*")),
    FILES("Files", Icons.Folder, Color(0xFF6D5CF0), listOf("*/*"));

    companion object {
        fun of(mediaType: String): Kind = when {
            mediaType.startsWith("image/") -> IMAGES
            mediaType.startsWith("video/") -> VIDEOS
            mediaType.startsWith("audio/") -> MUSIC
            mediaType in DOCS.types || mediaType.startsWith("text/") -> DOCS
            else -> FILES
        }
    }
}

@Composable
fun KindBadge(kind: Kind, size: Dp = 48.dp) = Badge(kind.icon, kind.color, RoundedCornerShape(13.dp), size)

/** The screen stays lit while [on]: a phone that sleeps drops off the Wi-Fi. */
@Composable
fun StayLit(on: Boolean) {
    val view = LocalView.current
    DisposableEffect(view, on) {
        view.keepScreenOn = on
        onDispose { view.keepScreenOn = false }
    }
}
