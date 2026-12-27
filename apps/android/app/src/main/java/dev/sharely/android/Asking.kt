package dev.sharely.android

import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.sharely_ffi.OfferedFile
import uniffi.sharely_ffi.StrangerAsker

/** Asks the user whether to take a file from someone nearby who is not known. */
object Asking : StrangerAsker {
    class Question(val file: OfferedFile) {
        val answer = CompletableFuture<Boolean>()
    }

    /** How long the sender is kept waiting. */
    private const val SECONDS = 90L
    private val current = MutableStateFlow<Question?>(null)
    val question: StateFlow<Question?> = current

    /** For the notice, when no screen is showing. */
    @Volatile
    var context: Context? = null

    override fun take(file: OfferedFile): Boolean {
        val question = Question(file)
        current.value = question
        context?.let { IncomingFiles.tellOffer(it, file) }
        return try {
            runCatching { question.answer.get(SECONDS, TimeUnit.SECONDS) }.getOrDefault(false)
        } finally {
            current.value = null
            context?.let(IncomingFiles::forgetOffer)
        }
    }

    fun answer(yes: Boolean) {
        current.value?.answer?.complete(yes)
    }
}

/** The question itself, on the Receive screen. */
@Composable
fun AskAboutFile() {
    val context = LocalContext.current
    val question by Asking.question.collectAsState()
    val met by Met.people.collectAsState()
    val file = question?.file ?: return
    LaunchedEffect(question) { Met.look(context, listOf(file.deviceId)) }
    val account = met[file.deviceId.toHex()]?.takeIf { it.userId != null }
    val name = account?.name ?: file.saidName.ifBlank { "A device nearby" }
    InfoCard {
        Text("$name wants to send you a file", style = MaterialTheme.typography.titleMedium)
        Text("${file.fileName.ifEmpty { "Unknown file" }} · up to ${formatBytes(file.sizeBytes)}")
        Text(
            if (account != null) "They are on this Wi-Fi, and not one of your friends."
            else "You do not know this device, and nothing proves the name it gives.",
            style = MaterialTheme.typography.bodySmall,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Pill("Accept") { Asking.answer(true) }
            Pill("Decline", strong = false) { Asking.answer(false) }
        }
    }
}
