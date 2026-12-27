package dev.sharely.android

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import uniffi.sharely_ffi.MetPerson

/** Who the devices are that files were exchanged with, when they are no contacts. */
object Met {
    private val known = MutableStateFlow<Map<String, MetPerson>>(emptyMap())

    /** By device, in hex. */
    val people: StateFlow<Map<String, MetPerson>> = known

    /** Ask about these devices. What cannot be found out stays as it was. */
    suspend fun look(context: Context, devices: List<ByteArray>) {
        val asked = devices.filter { it.size == 16 }.distinctBy { it.toHex() }.take(100)
        if (asked.isEmpty()) return
        val client = Sharely.get(context.applicationContext).client
        runCatching { io { client.peopleMet(asked) } }.onSuccess { found ->
            known.update { before -> before + found.associateBy { it.deviceId.toHex() } }
        }
    }
}
