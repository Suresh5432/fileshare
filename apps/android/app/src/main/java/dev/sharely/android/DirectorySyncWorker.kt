package dev.sharely.android

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.Data
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

/** Polls a user-granted directory and uploads new or changed files to one synced folder. */
class DirectorySyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val tree = inputData.getString(KEY_TREE)?.let(Uri::parse) ?: return Result.failure()
        val docId = inputData.getString(KEY_FOLDER_ID)?.hexToBytes() ?: return Result.failure()
        val sharely = Sharely.get(applicationContext)
        if (sharely.serverUrl == null) return Result.success()

        return try {
            io {
                val resolver = applicationContext.contentResolver
                val bodies = File(applicationContext.filesDir, "folder-files").absolutePath
                val client = sharely.client
                if (sharely.serverUrl != null) client.syncDocuments(0uL)
                val existing = client.folderFiles(docId).associateBy { it.path }
                val sourceFiles = scanTree(tree)
                val folderKey = docId.toHex()
                val stateDirectory = File(applicationContext.filesDir, "folder-directory-state/$folderKey")
                    .apply { check(isDirectory || mkdirs()) { "Could not create directory sync state." } }
                for ((relativePath, uri) in sourceFiles) {
                    if (isStopped) return@io
                    val source = File.createTempFile("folder-sync-", ".part", applicationContext.cacheDir)
                    try {
                        resolver.openInputStream(uri)?.use { input ->
                            source.outputStream().use { output -> input.copyTo(output) }
                        }
                            ?: error("Could not read $relativePath from the selected directory.")
                        val hash = source.inputStream().use { input ->
                            val digest = MessageDigest.getInstance("SHA-256")
                            val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                            while (true) {
                                val count = input.read(buffer)
                                if (count < 0) break
                                digest.update(buffer, 0, count)
                            }
                            digest.digest()
                        }
                        val stateFile = File(stateDirectory, sha256(relativePath.toByteArray()).toHex())
                        val savedState = stateFile.takeIf { it.isFile }?.readText()?.split(':')
                        val remote = existing[relativePath]
                        if (savedState?.getOrNull(0) != hash.toHex() ||
                            savedState?.getOrNull(1) != remote?.contentHash?.toHex() ||
                            remote == null || remote.size.toLong() != source.length()
                        ) {
                            val uploaded = client.addFolderFile(docId, source.absolutePath, relativePath, bodies, CHUNK_SIZE.toInt())
                            stateFile.writeText("${hash.toHex()}:${uploaded.contentHash.toHex()}")
                        }
                    } finally {
                        source.delete()
                    }
                }
                if (sharely.serverUrl != null) client.syncDocuments(0uL)
            }
            Result.success()
        } catch (_: SecurityException) {
            Result.failure()
        } catch (_: Exception) {
            Result.retry()
        }
    }

    private fun scanTree(tree: Uri): List<Pair<String, Uri>> {
        val resolver = applicationContext.contentResolver
        val rootId = DocumentsContract.getTreeDocumentId(tree)
        val rootUri = DocumentsContract.buildDocumentUriUsingTree(tree, rootId)
        val result = mutableListOf<Pair<String, Uri>>()
        val visitedDirectories = mutableSetOf(rootId)

        fun walk(directoryUri: Uri, prefix: String) {
            val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(
                tree,
                DocumentsContract.getDocumentId(directoryUri),
            )
            resolver.query(
                childrenUri,
                arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME, DocumentsContract.Document.COLUMN_MIME_TYPE),
                null,
                null,
                null,
            )?.use { cursor ->
                val idColumn = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
                val nameColumn = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
                val mimeColumn = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_MIME_TYPE)
                while (cursor.moveToNext()) {
                    val id = cursor.getString(idColumn) ?: continue
                    val name = cursor.getString(nameColumn)?.takeIf { it.isNotBlank() } ?: continue
                    require('/' !in name && '\\' !in name && name != "." && name != "..") {
                        "A directory entry has an invalid file name."
                    }
                    val path = if (prefix.isEmpty()) name else "$prefix/$name"
                    val child = DocumentsContract.buildDocumentUriUsingTree(tree, id)
                    if (cursor.getString(mimeColumn) == DocumentsContract.Document.MIME_TYPE_DIR) {
                        if (visitedDirectories.add(id)) walk(child, path)
                    }
                    else result += path to child
                }
            } ?: error("Could not read the selected directory.")
        }

        walk(rootUri, "")
        return result
    }

    private fun sha256(bytes: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(bytes)

    companion object {
        private const val KEY_TREE = "tree_uri"
        private const val KEY_FOLDER_ID = "folder_id"
        private const val INITIAL_SUFFIX = "-initial"

        private fun workName(folderId: ByteArray) = "sharely-directory-${folderId.toHex()}"

        private fun input(tree: Uri, folderId: ByteArray) = Data.Builder()
            .putString(KEY_TREE, tree.toString())
            .putString(KEY_FOLDER_ID, folderId.toHex())
            .build()

        fun enable(context: Context, tree: Uri, folderId: ByteArray) {
            val manager = WorkManager.getInstance(context.applicationContext)
            val data = input(tree, folderId)
            manager.enqueueUniqueWork(
                workName(folderId) + INITIAL_SUFFIX,
                ExistingWorkPolicy.REPLACE,
                OneTimeWorkRequestBuilder<DirectorySyncWorker>()
                    .setInputData(data)
                    .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                    .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                    .build(),
            )
            manager.enqueueUniquePeriodicWork(
                workName(folderId),
                ExistingPeriodicWorkPolicy.UPDATE,
                PeriodicWorkRequestBuilder<DirectorySyncWorker>(15, TimeUnit.MINUTES)
                    .setInputData(data)
                    .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                    .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                    .build(),
            )
        }

        fun disable(context: Context, folderId: ByteArray) {
            WorkManager.getInstance(context.applicationContext).apply {
                cancelUniqueWork(workName(folderId))
                cancelUniqueWork(workName(folderId) + INITIAL_SUFFIX)
            }
        }
    }
}
