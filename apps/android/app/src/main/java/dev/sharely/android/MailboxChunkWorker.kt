package dev.sharely.android

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import uniffi.sharely_ffi.SharelyException
import java.io.File
import java.net.HttpURLConnection
import java.net.URL

/** Uploads one staged encrypted chunk and reports the HTTP status back to the FFI. */
class MailboxChunkWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val shareId = inputData.getString(KEY_SHARE_ID)?.hexToBytes() ?: return Result.failure()
        val chunkIndex = inputData.getInt(KEY_CHUNK_INDEX, -1)
        val path = inputData.getString(KEY_STAGED_PATH) ?: return Result.failure()
        val url = inputData.getString(KEY_URL) ?: return Result.failure()
        if (chunkIndex < 0) return Result.failure()

        val client = try {
            Sharely.get(applicationContext).client
        } catch (_: Exception) {
            return Result.retry()
        }
        if (runCatching { client.backgroundSends().none { it.shareId.contentEquals(shareId) } }.getOrDefault(false)) {
            return Result.success()
        }

        val status = try {
            val file = File(path)
            if (!file.isFile) return Result.failure()
            val connection = (URL(url).openConnection() as HttpURLConnection).apply {
                requestMethod = "PUT"
                doOutput = true
                connectTimeout = 30_000
                readTimeout = 60_000
                setRequestProperty("Content-Type", "application/octet-stream")
                setFixedLengthStreamingMode(file.length())
            }
            try {
                connection.outputStream.use { output -> file.inputStream().use { it.copyTo(output) } }
                connection.responseCode
            } finally {
                connection.disconnect()
            }
        } catch (_: Exception) {
            0
        }

        return try {
            io {
                client.backgroundUploadFinished(
                    shareId,
                    chunkIndex.toUInt(),
                    status.toUShort(),
                )
            }
            Result.success()
        } catch (_: SharelyException) {
            if (runCatching { client.backgroundSends().none { it.shareId.contentEquals(shareId) } }.getOrDefault(false)) {
                Result.success()
            } else Result.retry()
        } catch (_: Exception) {
            Result.retry()
        }
    }

    companion object {
        const val KEY_SHARE_ID = "share_id"
        const val KEY_CHUNK_INDEX = "chunk_index"
        const val KEY_STAGED_PATH = "staged_path"
        const val KEY_URL = "url"
    }
}
