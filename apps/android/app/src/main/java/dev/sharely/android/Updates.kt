package dev.sharely.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.flow.MutableStateFlow
import org.json.JSONObject

/**
 * New versions of the app. It is not in a store, so nothing else would tell of one: the
 * website lists what it offers for download, and people install that over this one.
 */
object Updates {
    /** The version the website offers, if it is newer than this app. */
    val newer = MutableStateFlow<String?>(null)

    /** The same, until the user puts the notice away; the next version is told again. */
    val notice = MutableStateFlow<String?>(null)

    /** Asks the website this app came from. Nothing about the user or the device is sent. */
    fun look(context: Context) {
        if (BuildConfig.DEFAULT_SERVER.isEmpty()) return
        val connection = URL("${BuildConfig.DEFAULT_SERVER}/download/apps.json").openConnection() as HttpURLConnection
        val offered = try {
            connection.connectTimeout = TIMEOUT_MILLIS
            connection.readTimeout = TIMEOUT_MILLIS
            if (connection.responseCode != HttpURLConnection.HTTP_OK) return
            val list = connection.inputStream.use { it.readNBytesOrLess(LIST_BYTES) }
            JSONObject(list).optJSONObject("android")?.optString("version").orEmpty()
        } finally {
            connection.disconnect()
        }
        newer.value = offered.takeIf { isNewer(it, BuildConfig.VERSION_NAME) }
        notice.value = newer.value.takeIf { it != preferences(context).getString(PUT_AWAY, null) }
    }

    fun putAway(context: Context) {
        preferences(context).edit().putString(PUT_AWAY, notice.value).apply()
        notice.value = null
    }

    /** The part of the website with the downloads. Android asks before it installs one. */
    fun open(context: Context) {
        val page = Uri.parse("${BuildConfig.DEFAULT_SERVER}/#download")
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, page)) }
            .onFailure { context.toast("No browser found. Open $page on this phone.") }
    }

    /** Whether [offered] comes after [own]. Anything but x.y.z is no version to offer. */
    internal fun isNewer(offered: String, own: String): Boolean {
        val theirs = numbers(offered) ?: return false
        val ours = numbers(own) ?: return false
        return theirs.zip(ours).firstOrNull { (a, b) -> a != b }?.let { (a, b) -> a > b } ?: false
    }

    private fun numbers(version: String): List<Int>? =
        Regex("""(\d{1,4})\.(\d{1,4})\.(\d{1,4})""").matchEntire(version)?.destructured?.toList()?.map(String::toInt)

    private fun java.io.InputStream.readNBytesOrLess(most: Int): String {
        val bytes = ByteArray(most)
        var read = 0
        while (read < most) {
            val more = read(bytes, read, most - read)
            if (more < 0) break
            read += more
        }
        return String(bytes, 0, read)
    }

    private fun preferences(context: Context) = context.getSharedPreferences("sharely", Context.MODE_PRIVATE)

    private const val PUT_AWAY = "update_put_away"
    private const val TIMEOUT_MILLIS = 15_000
    private const val LIST_BYTES = 64 * 1024
}
