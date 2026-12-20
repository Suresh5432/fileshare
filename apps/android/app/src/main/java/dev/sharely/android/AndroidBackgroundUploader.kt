package dev.sharely.android

import android.content.Context
import androidx.work.Data
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import uniffi.sharely_ffi.BackgroundUploader

/** Schedules each encrypted mailbox chunk as durable WorkManager work. */
class AndroidBackgroundUploader(context: Context) : BackgroundUploader {
    private val workManager = WorkManager.getInstance(context.applicationContext)

    override fun enqueue(shareId: ByteArray, chunkIndex: UInt, stagedPath: String, url: String) {
        val id = shareId.toHex()
        val request = OneTimeWorkRequestBuilder<MailboxChunkWorker>()
            .setInputData(
                Data.Builder()
                    .putString(MailboxChunkWorker.KEY_SHARE_ID, id)
                    .putInt(MailboxChunkWorker.KEY_CHUNK_INDEX, chunkIndex.toInt())
                    .putString(MailboxChunkWorker.KEY_STAGED_PATH, stagedPath)
                    .putString(MailboxChunkWorker.KEY_URL, url)
                    .build(),
            )
            .build()
        workManager.enqueueUniqueWork("sharely-mailbox-$id-$chunkIndex", ExistingWorkPolicy.REPLACE, request)
    }

    fun cancel(shareId: ByteArray, chunkCount: UInt) {
        val id = shareId.toHex()
        repeat(chunkCount.toInt()) { index ->
            workManager.cancelUniqueWork("sharely-mailbox-$id-$index")
        }
    }
}
