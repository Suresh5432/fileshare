package dev.sharely.android

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.media.ThumbnailUtils
import android.os.Build
import android.provider.MediaStore
import android.text.format.DateUtils
import android.util.LruCache
import android.util.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.content.ContextCompat
import java.io.File
import java.text.DateFormat
import java.util.Date

/** A picture, video or song on the phone. */
data class LibraryItem(val file: PickedFile, val addedAt: Long, val folder: String)

/** What to ask for before the phone's own [kind] of files can be listed; null for those Android only picks. */
fun libraryPermissions(kind: Kind): Array<String>? = when {
    kind == Kind.DOCS || kind == Kind.FILES -> null
    Build.VERSION.SDK_INT < 33 -> arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)
    kind == Kind.MUSIC -> arrayOf(Manifest.permission.READ_MEDIA_AUDIO)
    else -> {
        val wanted = if (kind == Kind.IMAGES) Manifest.permission.READ_MEDIA_IMAGES else Manifest.permission.READ_MEDIA_VIDEO
        // From Android 14 the user may allow a few pictures only.
        if (Build.VERSION.SDK_INT >= 34) arrayOf(wanted, Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED) else arrayOf(wanted)
    }
}

private fun Context.has(permission: String) = ContextCompat.checkSelfPermission(this, permission) == PackageManager.PERMISSION_GRANTED

fun Context.mayList(kind: Kind): Boolean = libraryPermissions(kind)?.any { has(it) } ?: false

/** Whether the user allowed only some of their pictures or videos. */
fun Context.listsSome(kind: Kind): Boolean = libraryPermissions(kind)?.let { mayList(kind) && !has(it.first()) } ?: false

/** Newest first. Blocks. */
fun Context.library(kind: Kind): List<LibraryItem> {
    val table = when (kind) {
        Kind.IMAGES -> MediaStore.Images.Media.EXTERNAL_CONTENT_URI
        Kind.VIDEOS -> MediaStore.Video.Media.EXTERNAL_CONTENT_URI
        else -> MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
    }
    // The folder has a column of its own only since Android 10.
    val folder = if (Build.VERSION.SDK_INT >= 29 || kind != Kind.MUSIC) "bucket_display_name" else MediaStore.Audio.AudioColumns.ALBUM
    val columns = arrayOf(
        MediaStore.MediaColumns._ID, MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.SIZE,
        MediaStore.MediaColumns.MIME_TYPE, MediaStore.MediaColumns.DATE_ADDED, folder,
    )
    val found = ArrayList<LibraryItem>()
    contentResolver.query(table, columns, null, null, "${MediaStore.MediaColumns.DATE_ADDED} DESC")?.use { rows ->
        while (rows.moveToNext()) {
            val file = PickedFile(
                uri = ContentUris.withAppendedId(table, rows.getLong(0)),
                name = rows.getString(1).orEmpty(),
                size = rows.getLong(2),
                type = rows.getString(3) ?: "application/octet-stream",
            )
            if (file.size > 0) found += LibraryItem(file, rows.getLong(4), rows.getString(5) ?: "Phone")
        }
    }
    return found
}

/** "Today", "Yesterday" or the date. */
fun dayName(unix: Long): String {
    val millis = unix * 1000
    return when {
        DateUtils.isToday(millis) -> "Today"
        DateUtils.isToday(millis + DateUtils.DAY_IN_MILLIS) -> "Yesterday"
        else -> DateFormat.getDateInstance(DateFormat.LONG).format(Date(millis))
    }
}

/** Small pictures of pictures and videos, kept while there is room. */
object Thumbnails {
    private const val SIDE = 256
    private val kept = object : LruCache<String, ImageBitmap>((Runtime.getRuntime().maxMemory() / 8).toInt()) {
        override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
    }

    fun known(file: PickedFile): ImageBitmap? = kept.get(file.uri.toString())

    /** Null for a file that has none. Blocks. */
    fun load(context: Context, file: PickedFile): ImageBitmap? {
        known(file)?.let { return it }
        val made = runCatching {
            val path = file.uri.takeIf { it.scheme == "file" }?.path?.let(::File)
            if (Build.VERSION.SDK_INT >= 29 && path != null) {
                if (file.type.startsWith("image/")) ThumbnailUtils.createImageThumbnail(path, Size(SIDE, SIDE), null)
                else ThumbnailUtils.createVideoThumbnail(path, Size(SIDE, SIDE), null)
            } else if (Build.VERSION.SDK_INT >= 29) {
                context.contentResolver.loadThumbnail(file.uri, Size(SIDE, SIDE), null)
            } else if (file.type.startsWith("image/")) {
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                context.contentResolver.openInputStream(file.uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
                val options = BitmapFactory.Options().apply {
                    inSampleSize = (minOf(bounds.outWidth, bounds.outHeight) / SIDE).coerceAtLeast(1)
                }
                context.contentResolver.openInputStream(file.uri)?.use { BitmapFactory.decodeStream(it, null, options) }
                    ?.let { ThumbnailUtils.extractThumbnail(it, SIDE, SIDE) }
            } else {
                null
            }
        }.getOrNull()?.asImageBitmap()
        made?.let { kept.put(file.uri.toString(), it) }
        return made
    }
}
