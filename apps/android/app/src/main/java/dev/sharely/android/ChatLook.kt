package dev.sharely.android

import android.content.Context
import android.media.RingtoneManager
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.core.content.edit

/** How chats look and sound on this phone; the website has the same choices. */
object ChatLook {
    val sizes = listOf("Small", "Normal", "Large")
    val looks = listOf("Plain", "Ocean", "Sunset", "Forest")

    var size by mutableStateOf(1)
        private set
    var look by mutableStateOf(0)
        private set
    var sound by mutableStateOf(false)
        private set
    private var known = false

    private fun kept(context: Context) = context.getSharedPreferences("sharely", Context.MODE_PRIVATE)

    fun load(context: Context) {
        if (known) return
        known = true
        size = kept(context).getInt("chat_size", 1).coerceIn(sizes.indices)
        look = kept(context).getInt("chat_look", 0).coerceIn(looks.indices)
        sound = kept(context).getBoolean("chat_sound", false)
    }

    fun set(context: Context, size: Int = this.size, look: Int = this.look, sound: Boolean = this.sound) {
        this.size = size
        this.look = look
        this.sound = sound
        kept(context).edit {
            putInt("chat_size", size)
            putInt("chat_look", look)
            putBoolean("chat_sound", sound)
        }
    }

    /** How much larger or smaller than usual. */
    val scale get() = listOf(0.88f, 1f, 1.25f)[size]

    val background: Brush?
        get() = when (look) {
            1 -> Brush.linearGradient(listOf(Color(0x4738BDF8), Color(0x423350E0)))
            2 -> Brush.linearGradient(listOf(Color(0x47FB923C), Color(0x3DDB2777)))
            3 -> Brush.linearGradient(listOf(Color(0x424ADE80), Color(0x470D9488)))
            else -> null
        }

    /** For a message that comes while the app is open, in a chat that is not. */
    fun chime(context: Context) {
        load(context)
        if (!sound) return
        runCatching {
            RingtoneManager.getRingtone(context.applicationContext, RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION))?.play()
        }
    }
}
