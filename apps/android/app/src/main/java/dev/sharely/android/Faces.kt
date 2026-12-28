package dev.sharely.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color as Ink
import android.graphics.ImageDecoder
import android.graphics.Paint
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.ByteArrayOutputStream
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.sharely_ffi.ProfileInfo
import uniffi.sharely_ffi.StickerPicture
import uniffi.sharely_ffi.avatarPicture
import uniffi.sharely_ffi.stickerPicture

/** The pictures that come with the app, decoded once each. */
private val drawn = ConcurrentHashMap<String, ImageBitmap>()

/** The largest side of a sticker someone else made: small files can hold huge pictures. */
private const val MOST_PIXELS = 1024

private fun decode(bytes: ByteArray): ImageBitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    if (bounds.outWidth !in 1..MOST_PIXELS || bounds.outHeight !in 1..MOST_PIXELS) return null
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
}

fun avatarImage(number: UShort): ImageBitmap? =
    drawn["avatar $number"] ?: avatarPicture(number)?.let(::decode)?.also { drawn["avatar $number"] = it }

/** Null for a sticker of a newer Sharely, or one that cannot be read. */
fun stickerImage(sticker: StickerPicture): ImageBitmap? {
    sticker.picture?.let { return decode(it) }
    val id = sticker.id ?: return null
    return drawn["sticker $id"] ?: stickerPicture(id)?.let(::decode)?.also { drawn["sticker $id"] = it }
}

/** The user's own picture, once the server has said which. */
@Composable
fun myFace(): UShort? = Myself.profile.collectAsState().value?.avatar

/** Who the user is to others, asked for once and again after a change. */
object Myself {
    private val known = MutableStateFlow<ProfileInfo?>(null)
    val profile: StateFlow<ProfileInfo?> = known

    suspend fun refresh(context: Context) {
        val client = Sharely.get(context).client
        known.value = io { client.ownAccount()?.let { runCatching { client.profile() }.getOrDefault(known.value) } }
    }
}

/** Someone's picture, or the first letter of their name while they have none. */
@Composable
fun Face(avatar: UShort?, name: String, size: Dp = 42.dp, online: Boolean = false) {
    val image = remember(avatar) { avatar?.let(::avatarImage) }
    // The name stands beside it, so a screen reader need not say it twice.
    Box(Modifier.size(size).clearAndSetSemantics {}) {
        if (image != null) {
            Image(image, contentDescription = null, modifier = Modifier.fillMaxSize().clip(CircleShape))
        } else {
            Box(Modifier.fillMaxSize().clip(CircleShape).background(ButtonBlue), contentAlignment = Alignment.Center) {
                val letter = name.ifEmpty { "?" }.let { it.substring(0, it.offsetByCodePoints(0, 1)) }.uppercase()
                Text(letter, color = Color.White, fontWeight = FontWeight.Bold, fontSize = (size.value * 0.4f).sp)
            }
        }
        if (online) {
            Box(
                Modifier
                    .align(Alignment.BottomEnd)
                    .size(12.dp)
                    .clip(CircleShape)
                    .background(Color(0xFF1FAE6B))
                    .border(2.dp, MaterialTheme.colorScheme.surface, CircleShape),
            )
        }
    }
}

/** A picked picture, the right way up and no larger than it has to be. */
internal fun Context.readPicture(uri: Uri, most: Int = 512): Bitmap {
    if (Build.VERSION.SDK_INT >= 28) {
        return ImageDecoder.decodeBitmap(ImageDecoder.createSource(contentResolver, uri)) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            decoder.setTargetSampleSize((maxOf(info.size.width, info.size.height) / most).coerceAtLeast(1))
        }
    }
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
    val options = BitmapFactory.Options().apply {
        inSampleSize = (maxOf(bounds.outWidth, bounds.outHeight) / most).coerceAtLeast(1)
    }
    return contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, options) }
        ?: error("That picture cannot be opened.")
}

/** Make a picture small enough to go inside a message, with words on it. Blocks. */
fun Context.drawSticker(uri: Uri, words: String): ByteArray {
    val picture = readPicture(uri)
    for (side in listOf(256, 200, 150, 110)) {
        val scale = side.toFloat() / maxOf(picture.width, picture.height)
        val width = (picture.width * scale).toInt().coerceAtLeast(1)
        val height = (picture.height * scale).toInt().coerceAtLeast(1)
        val made = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(made)
        canvas.drawColor(Ink.WHITE)
        canvas.drawBitmap(Bitmap.createScaledBitmap(picture, width, height, true), 0f, 0f, null)
        if (words.isNotEmpty()) {
            val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                textAlign = Paint.Align.CENTER
                typeface = Typeface.DEFAULT_BOLD
                strokeJoin = Paint.Join.ROUND
                textSize = minOf(side * 0.15f, height * 0.4f)
            }
            paint.textSize = minOf(paint.textSize, paint.textSize * width * 0.88f / paint.measureText(words)).coerceAtLeast(8f)
            val base = height - paint.textSize * 0.45f
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = paint.textSize * 0.28f
            paint.color = Ink.WHITE
            canvas.drawText(words, width / 2f, base, paint)
            paint.style = Paint.Style.FILL
            paint.color = 0xFF1D1848.toInt()
            canvas.drawText(words, width / 2f, base, paint)
        }
        for (quality in listOf(80, 60, 40)) {
            val bytes = ByteArrayOutputStream().also { made.compress(Bitmap.CompressFormat.JPEG, quality, it) }.toByteArray()
            if (bytes.size <= 11_000) return bytes
        }
    }
    error("That picture cannot be made small enough.")
}
