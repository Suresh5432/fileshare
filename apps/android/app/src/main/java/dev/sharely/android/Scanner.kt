package dev.sharely.android

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.camera.view.PreviewView
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch

/**
 * A function that opens Sharely's own QR scanner over the screen and passes what
 * it read to [onScanned]. Pictures from the camera are read in memory and dropped.
 */
@Composable
fun rememberQrScanner(onScanned: (String) -> Unit): () -> Unit {
    var open by rememberSaveable { mutableStateOf(false) }
    if (open) {
        Scanner(onClose = { open = false }) {
            open = false
            onScanned(it)
        }
    }
    return remember { { open = true } }
}

@Composable
private fun Scanner(onClose: () -> Unit, onRead: (String) -> Unit) {
    val context = LocalContext.current
    fun mayUseCamera() = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
    var allowed by remember { mutableStateOf(mayUseCamera()) }
    var asked by rememberSaveable { mutableStateOf(false) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed = it }
    LaunchedEffect(Unit) {
        if (!allowed && !asked) {
            asked = true
            permission.launch(Manifest.permission.CAMERA)
        }
    }
    // They may come back from the phone's settings with the camera allowed.
    LifecycleResumeEffect(Unit) {
        allowed = mayUseCamera()
        onPauseOrDispose { }
    }

    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val view = LocalView.current
        SideEffect {
            (view.parent as? DialogWindowProvider)?.window?.let {
                WindowCompat.getInsetsController(it, view).isAppearanceLightStatusBars = false
            }
        }
        var camera by remember { mutableStateOf<Camera?>(null) }
        var light by remember { mutableStateOf(false) }
        var problem by remember { mutableStateOf<String?>(null) }
        val scope = androidx.compose.runtime.rememberCoroutineScope()
        val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
            if (uri != null) scope.launch {
                val text = runCatching { io { context.readQr(uri) } }.getOrNull()
                if (text != null) onRead(text) else context.toast("There is no code in that picture that can be read.")
            }
        }
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            if (allowed && problem == null) {
                CameraView(onReady = { camera = it }, onProblem = { problem = it }, onRead = onRead)
                Frame()
            }
            Column(Modifier.fillMaxSize().safeDrawingPadding().padding(16.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    RoundAction(Icons.Close, "Close", false, onClose)
                    Text(
                        "Scan a code",
                        Modifier.weight(1f),
                        color = Color.White,
                        style = MaterialTheme.typography.titleLarge,
                        textAlign = TextAlign.Center,
                    )
                    if (allowed && camera?.cameraInfo?.hasFlashUnit() == true) {
                        RoundAction(Icons.Light, if (light) "Turn the light off" else "Turn the light on", light) {
                            light = !light
                            camera?.cameraControl?.enableTorch(light)
                        }
                    } else {
                        Spacer(Modifier.size(48.dp))
                    }
                }
                Spacer(Modifier.weight(1f))
                when {
                    !allowed -> Asking(
                        text = "To scan a code, Sharely needs your OK to use the camera. No picture is kept or sent.",
                        action = "Allow the camera",
                    ) {
                        // After a second no, Android does not ask again; only its settings can change it.
                        val activity = context as? android.app.Activity
                        if (activity?.shouldShowRequestPermissionRationale(Manifest.permission.CAMERA) == true) {
                            permission.launch(Manifest.permission.CAMERA)
                        } else {
                            context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)))
                        }
                    }
                    problem != null -> Asking(text = "The camera could not be opened: $problem", action = "Try again") { problem = null }
                    else -> Text(
                        "Point the camera at a Sharely code. It is read by itself.",
                        Modifier.fillMaxWidth().padding(bottom = 32.dp),
                        color = Color.White,
                        style = MaterialTheme.typography.bodyLarge,
                        textAlign = TextAlign.Center,
                    )
                }
                if (!allowed || problem != null) Spacer(Modifier.weight(1f))
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                    Pill("From a picture", Icons.Image, strong = false) {
                        picker.launch(androidx.activity.result.PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                    }
                }
            }
        }
    }
}

@Composable
private fun Asking(text: String, action: String, onClick: () -> Unit) = Column(
    Modifier.fillMaxWidth(),
    horizontalAlignment = Alignment.CenterHorizontally,
    verticalArrangement = Arrangement.spacedBy(20.dp),
) {
    Text(text, color = Color.White, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center)
    Pill(action, onClick = onClick)
}

@Composable
private fun RoundAction(icon: ImageVector, label: String, on: Boolean, onClick: () -> Unit) = IconButton(
    onClick = onClick,
    modifier = Modifier.size(48.dp).background(if (on) Color.White else Color.White.copy(alpha = 0.18f), CircleShape),
    colors = IconButtonDefaults.iconButtonColors(contentColor = if (on) Color.Black else Color.White),
) { Icon(icon, contentDescription = label) }

/** What the camera sees, read until the first QR code. */
@Composable
private fun CameraView(onReady: (Camera) -> Unit, onProblem: (String) -> Unit, onRead: (String) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val haptics = LocalHapticFeedback.current
    val latest by rememberUpdatedState(onRead)
    val picture = remember {
        PreviewView(context).apply {
            scaleType = PreviewView.ScaleType.FILL_CENTER
            implementationMode = PreviewView.ImplementationMode.COMPATIBLE
        }
    }
    LaunchedEffect(owner) {
        val reading = Executors.newSingleThreadExecutor()
        val main = ContextCompat.getMainExecutor(context)
        val found = AtomicBoolean(false)
        val reader = QrReader()
        val preview = Preview.Builder().build().apply { surfaceProvider = picture.surfaceProvider }
        val analysis = ImageAnalysis.Builder()
            .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
            // Enough detail for the long codes that add a device.
            .setResolutionSelector(
                ResolutionSelector.Builder()
                    .setResolutionStrategy(ResolutionStrategy(android.util.Size(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
                    .build(),
            )
            .build()
        analysis.setAnalyzer(reading) { image ->
            val text = image.use(reader::read)
            if (text != null && found.compareAndSet(false, true)) {
                main.execute {
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    latest(text)
                }
            }
        }
        var provider: ProcessCameraProvider? = null
        try {
            provider = ProcessCameraProvider.awaitInstance(context)
            val facing = if (provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) CameraSelector.DEFAULT_BACK_CAMERA else CameraSelector.DEFAULT_FRONT_CAMERA
            onReady(provider.bindToLifecycle(owner, facing, preview, analysis))
            awaitCancellation()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            onProblem(error.message ?: "no camera was found")
        } finally {
            analysis.clearAnalyzer()
            provider?.unbind(preview, analysis)
            reading.shutdown()
        }
    }
    AndroidView(factory = { picture }, modifier = Modifier.fillMaxSize())
}

/** The text of a QR code in a saved picture. Blocks. */
private fun android.content.Context.readQr(uri: Uri): String? {
    val whole = readPicture(uri, 1600)
    // Large and small: a code is found in one when it is too coarse or too fine in the other.
    return listOf(1600, 800, 400).firstNotNullOfOrNull { most ->
        val scale = minOf(1f, most.toFloat() / maxOf(whole.width, whole.height))
        val picture = android.graphics.Bitmap.createScaledBitmap(whole, maxOf(1, (whole.width * scale).toInt()), maxOf(1, (whole.height * scale).toInt()), true)
        val dots = IntArray(picture.width * picture.height)
        picture.getPixels(dots, 0, picture.width, 0, 0, picture.width, picture.height)
        QrReader().read(com.google.zxing.RGBLuminanceSource(picture.width, picture.height, dots))
    }
}

/** Finds a QR code in a camera picture. */
private class QrReader {
    private val reader = MultiFormatReader().apply {
        setHints(
            mapOf(
                DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE),
                DecodeHintType.TRY_HARDER to true,
                DecodeHintType.ALSO_INVERTED to true,
            ),
        )
    }
    private var gray = ByteArray(0)

    fun read(image: ImageProxy): String? {
        // The first plane is the brightness; its rows can be longer than the picture is wide.
        val plane = image.planes[0]
        val row = plane.rowStride
        if (gray.size != row * image.height) gray = ByteArray(row * image.height)
        plane.buffer.rewind()
        plane.buffer.get(gray, 0, minOf(plane.buffer.remaining(), gray.size))
        val source = PlanarYUVLuminanceSource(gray, row, image.height, 0, 0, image.width, image.height, false)
        return read(source)
    }

    fun read(source: com.google.zxing.LuminanceSource): String? {
        return try {
            reader.decodeWithState(BinaryBitmap(HybridBinarizer(source))).text.trim().ifEmpty { null }
        } catch (_: com.google.zxing.ReaderException) {
            null
        } finally {
            reader.reset()
        }
    }
}

/** The square to aim with: the rest is dimmed, and a line runs through it. */
@Composable
private fun Frame() {
    val run by rememberInfiniteTransition(label = "scan").animateFloat(
        initialValue = 0.08f,
        targetValue = 0.92f,
        animationSpec = infiniteRepeatable(tween(1800), RepeatMode.Reverse),
        label = "line",
    )
    val blue = Color(0xFF6E8BFF)
    Canvas(Modifier.fillMaxSize()) {
        val side = minOf(size.width * 0.72f, size.height * 0.6f)
        val box = Rect(Offset((size.width - side) / 2, (size.height - side) / 2), Size(side, side))
        val round = 28.dp.toPx()
        drawPath(
            Path().apply {
                fillType = PathFillType.EvenOdd
                addRect(Rect(Offset.Zero, size))
                addRoundRect(RoundRect(box, CornerRadius(round)))
            },
            Color.Black.copy(alpha = 0.55f),
        )
        // One corner, turned to the other three.
        val arm = side * 0.16f
        val corner = Path().apply {
            moveTo(box.left, box.top + round + arm)
            lineTo(box.left, box.top + round)
            arcTo(Rect(box.left, box.top, box.left + 2 * round, box.top + 2 * round), 180f, 90f, false)
            lineTo(box.left + round + arm, box.top)
        }
        repeat(4) { turn ->
            drawContext.canvas.save()
            drawContext.transform.rotate(90f * turn, box.center)
            drawPath(corner, Color.White, style = Stroke(5.dp.toPx(), cap = StrokeCap.Round))
            drawContext.canvas.restore()
        }
        val y = box.top + side * run
        drawLine(
            Brush.horizontalGradient(listOf(Color.Transparent, blue, Color.Transparent), box.left, box.right),
            Offset(box.left + round / 2, y),
            Offset(box.right - round / 2, y),
            strokeWidth = 3.dp.toPx(),
            cap = StrokeCap.Round,
        )
    }
}
