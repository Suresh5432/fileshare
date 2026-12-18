package dev.sharely.android

import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.sharely_ffi.SharelyClient
import java.io.File
import java.security.SecureRandom
import java.util.UUID

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    ShareScreen()
                }
            }
        }
    }

    @androidx.compose.runtime.Composable
    private fun ShareScreen() {
        var selectedUri by remember { mutableStateOf<Uri?>(null) }
        var message by remember { mutableStateOf("Choose a file to prepare its share metadata.") }
        var isWorking by remember { mutableStateOf(false) }
        val scope = rememberCoroutineScope()
        val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) {
            selectedUri = it
            message = if (it == null) "No file selected." else "File selected. Prepare the share when ready."
        }

        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(24.dp),
            verticalArrangement = Arrangement.Center,
        ) {
            Text("Sharely", style = MaterialTheme.typography.headlineLarge)
            Spacer(Modifier.height(12.dp))
            Text(message, style = MaterialTheme.typography.bodyLarge)
            Spacer(Modifier.height(24.dp))
            Button(
                onClick = { picker.launch(arrayOf("*/*")) },
                enabled = !isWorking,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text("Choose file")
            }
            Spacer(Modifier.height(12.dp))
            Button(
                onClick = {
                    val uri = selectedUri ?: return@Button
                    isWorking = true
                    message = "Preparing share metadata…"
                    scope.launch {
                        message = try {
                            val summary = withContext(Dispatchers.IO) { prepareShare(uri) }
                            "Prepared metadata for ${summary.second} chunks.\nShare ID: ${summary.first}"
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Exception) {
                            "Could not prepare share: ${error.message ?: "unknown error"}"
                        }
                        isWorking = false
                    }
                },
                enabled = selectedUri != null && !isWorking,
                modifier = Modifier.fillMaxWidth(),
            ) {
                if (isWorking) {
                    CircularProgressIndicator()
                } else {
                    Text("Prepare share")
                }
            }
        }
    }

    private fun prepareShare(uri: Uri): Pair<String, UInt> {
        val source = copyToPrivateStorage(uri)
        val shareId = ByteArray(16).also(SecureRandom()::nextBytes)
        val database = File(filesDir, "sharely.sqlite")
        val client = SharelyClient(database.absolutePath)
        return client.use {
            val summary = it.createFileShare(source.absolutePath, 1_048_576u, shareId)
            summary.shareId.joinToString("") { byte -> "%02x".format(byte) } to summary.chunkCount
        }
    }

    private fun copyToPrivateStorage(uri: Uri): File {
        val input = contentResolver.openInputStream(uri)
            ?: error("The selected file could not be opened.")
        val sourceDirectory = File(filesDir, "share-sources")
        check(sourceDirectory.isDirectory || sourceDirectory.mkdirs()) {
            "The app could not create its private share directory."
        }
        val target = File(sourceDirectory, "share-${UUID.randomUUID()}")
        try {
            input.use { source ->
                target.outputStream().use(source::copyTo)
            }
        } catch (error: Exception) {
            target.delete()
            throw error
        }
        return target
    }
}
