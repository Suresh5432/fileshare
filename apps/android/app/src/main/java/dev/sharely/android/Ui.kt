package dev.sharely.android

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** Whether a screen is busy, and the last outcome to show. */
@Stable
class ActionState {
    var busy by mutableStateOf(false)
    var message by mutableStateOf<String?>(null)
    var isError by mutableStateOf(false)

    /** The message is the result of a finished action, not a hint. */
    var isSuccess by mutableStateOf(false)

    /** Counts outcomes, so the same message twice still replays its mark. */
    var outcome by mutableIntStateOf(0)

    /** How far the running work is, from 0 to 1, when it is known. */
    var progress by mutableStateOf<Float?>(null)

    fun show(text: String?, error: Boolean = false, success: Boolean = false) {
        message = text
        isError = error
        isSuccess = success && text != null
        if (error || isSuccess) outcome += 1
    }
}

@Composable
fun rememberActionState(): ActionState = remember { ActionState() }

/**
 * Run [block] unless the screen is already busy. Its result, if any, becomes the
 * status line; a failure is shown as an error.
 */
fun CoroutineScope.perform(state: ActionState, working: String, block: suspend () -> String?) {
    if (state.busy) return
    state.busy = true
    state.show(working)
    launch {
        try {
            state.show(block(), success = true)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            state.show(error.userMessage(), error = true)
        } finally {
            state.busy = false
        }
    }
}

@Composable
fun ScreenColumn(content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        content = content,
    )
}

@Composable
fun StatusLine(state: ActionState) {
    if (state.busy) {
        val fraction = state.progress
        if (fraction != null) {
            LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth())
        } else {
            LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
        }
    }
    state.message?.let { text ->
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (!state.busy && (state.isSuccess || state.isError)) {
                OutcomeMark(error = state.isError, replay = state.outcome)
            }
            Text(
                text,
                color = if (state.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}

private val SuccessGreen = Color(0xFF2E7D32)

/**
 * Colour only for the answer. Done: the circle closes and the tick draws itself.
 * Failed: a red disc with a "!" that stands up.
 */
@Composable
fun OutcomeMark(error: Boolean, replay: Int) {
    val drawn = remember(replay, error) { Animatable(0f) }
    LaunchedEffect(replay, error) {
        drawn.animateTo(1f, tween(durationMillis = if (error) 350 else 650, easing = LinearEasing))
    }
    val color = if (error) MaterialTheme.colorScheme.error else SuccessGreen
    val onColor = MaterialTheme.colorScheme.onError
    Canvas(modifier = Modifier.size(20.dp)) {
        val t = drawn.value
        val stroke = 2.dp.toPx()
        val w = size.width
        val h = size.height
        if (!error) {
            val ring = (t / 0.55f).coerceAtMost(1f)
            drawArc(
                color = color,
                startAngle = -90f,
                sweepAngle = 360f * ring,
                useCenter = false,
                topLeft = Offset(stroke / 2, stroke / 2),
                size = Size(w - stroke, h - stroke),
                style = Stroke(width = stroke, cap = StrokeCap.Round),
            )
            val tick = ((t - 0.55f) / 0.45f).coerceIn(0f, 1f)
            val a = Offset(w * 0.28f, h * 0.52f)
            val b = Offset(w * 0.44f, h * 0.68f)
            val c = Offset(w * 0.74f, h * 0.36f)
            if (tick > 0f) {
                drawLine(color, a, lerp(a, b, (tick / 0.35f).coerceAtMost(1f)), stroke, StrokeCap.Round)
            }
            if (tick > 0.35f) {
                drawLine(color, b, lerp(b, c, (tick - 0.35f) / 0.65f), stroke, StrokeCap.Round)
            }
        } else {
            drawCircle(color, radius = w / 2 * (0.6f + 0.4f * t))
            val stand = ((t - 0.3f) / 0.7f).coerceIn(0f, 1f)
            val base = Offset(w / 2, h * 0.58f)
            if (stand > 0f) {
                drawLine(onColor, base, Offset(w / 2, base.y - h * 0.32f * stand), stroke, StrokeCap.Round)
                drawCircle(onColor, radius = stroke * 0.65f * stand, center = Offset(w / 2, h * 0.74f))
            }
        }
    }
}

@Composable
fun SectionTitle(text: String) {
    Text(text, style = MaterialTheme.typography.titleMedium)
}

@Composable
fun InfoCard(content: @Composable ColumnScope.() -> Unit) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
            content = content,
        )
    }
}

/**
 * A full-width button. Given the screen's [state], the button that started the
 * screen's work shrinks into a spinning pill until the work finishes.
 */
@Composable
fun WideButton(
    text: String,
    enabled: Boolean = true,
    state: ActionState? = null,
    onClick: () -> Unit,
) {
    var started by remember { mutableStateOf(false) }
    val working = started && state?.busy == true
    LaunchedEffect(state?.busy) { if (state?.busy != true) started = false }
    BoxWithConstraints(modifier = Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        val width by animateDpAsState(
            targetValue = if (working) 56.dp else maxWidth,
            animationSpec = spring(dampingRatio = 0.75f, stiffness = Spring.StiffnessMediumLow),
            label = "button width",
        )
        Button(
            onClick = {
                onClick()
                // Only a click that started the screen's work turns into progress.
                started = state?.busy == true
            },
            enabled = enabled && !working,
            modifier = Modifier.width(width).height(48.dp),
            contentPadding = if (working) PaddingValues(0.dp) else ButtonDefaults.ContentPadding,
        ) {
            if (working) {
                CircularProgressIndicator(
                    modifier = Modifier.size(20.dp),
                    strokeWidth = 2.dp,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                Text(text, maxLines = 1)
            }
        }
    }
}

/**
 * Press and hold for [holdMillis] to confirm: the button fills while held and
 * empties if let go early. Screen readers activate it with a normal tap.
 */
@Composable
fun HoldToConfirmButton(text: String, holdMillis: Int = 1200, onConfirm: () -> Unit) {
    val progress = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    val color = MaterialTheme.colorScheme.error
    val shape = RoundedCornerShape(50)
    Row(
        modifier = Modifier
            .clip(shape)
            .border(1.dp, color, shape)
            .drawBehind {
                drawRect(color.copy(alpha = 0.22f), size = Size(size.width * progress.value, size.height))
            }
            .pointerInput(holdMillis) {
                detectTapGestures(onPress = {
                    val hold: Job = scope.launch {
                        val remaining = ((1f - progress.value) * holdMillis).toInt().coerceAtLeast(1)
                        progress.animateTo(1f, tween(remaining, easing = LinearEasing))
                        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        onConfirm()
                    }
                    tryAwaitRelease()
                    if (!hold.isCompleted) {
                        hold.cancel()
                        scope.launch { progress.animateTo(0f, spring(stiffness = Spring.StiffnessMedium)) }
                    }
                })
            }
            .semantics {
                role = Role.Button
                onClick(label = text) {
                    onConfirm()
                    true
                }
            }
            .animateContentSize()
            .padding(horizontal = 16.dp, vertical = 10.dp),
    ) {
        Text("Hold to ${text.lowercase()}", color = color, style = MaterialTheme.typography.labelLarge)
    }
}

/** Ask before an action that cannot be undone; the user holds to confirm. */
@Composable
fun ConfirmDialog(
    title: String,
    text: String,
    confirm: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { Text(text) },
        confirmButton = {
            HoldToConfirmButton(confirm) {
                onDismiss()
                onConfirm()
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/**
 * Swipe the row left to delete: it slides away and a red "Delete" stretches in
 * behind it. The row springs back; [onDelete] decides, usually by asking first.
 */
@Composable
fun SwipeToDelete(enabled: Boolean, onDelete: () -> Unit, content: @Composable () -> Unit) {
    val swipe = rememberSwipeToDismissBoxState(
        confirmValueChange = { value ->
            if (value == SwipeToDismissBoxValue.EndToStart) onDelete()
            false
        },
        positionalThreshold = { distance -> distance * 0.4f },
    )
    SwipeToDismissBox(
        state = swipe,
        enableDismissFromStartToEnd = false,
        gesturesEnabled = enabled,
        backgroundContent = {
            if (swipe.dismissDirection == SwipeToDismissBoxValue.EndToStart) {
                val pulled = swipe.progress.coerceIn(0f, 1f)
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .clip(RoundedCornerShape(12.dp))
                        .background(MaterialTheme.colorScheme.error.copy(alpha = 0.35f + 0.65f * pulled))
                        .padding(horizontal = 24.dp),
                    contentAlignment = Alignment.CenterEnd,
                ) {
                    Text(
                        "Delete",
                        color = MaterialTheme.colorScheme.onError,
                        style = MaterialTheme.typography.labelLarge,
                        modifier = Modifier.scale(0.8f + 0.3f * pulled),
                    )
                }
            }
        },
    ) {
        content()
    }
}
