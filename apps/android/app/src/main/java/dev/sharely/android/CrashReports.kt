package dev.sharely.android

import android.content.Context
import org.json.JSONObject
import uniffi.sharely_ffi.SharelyClient
import java.io.File
import java.util.UUID

private const val MAX_PENDING = 8
private const val ENABLED = "crash_reporting_enabled"

/** The switch in Settings, read without opening the client: it may be what crashed. */
fun crashReportingEnabled(context: Context): Boolean =
    context.getSharedPreferences("sharely", Context.MODE_PRIVATE).getBoolean(ENABLED, false)

/** Either way, reports kept from before the change are dropped, not sent. */
fun setCrashReportingEnabled(context: Context, enabled: Boolean) {
    context.getSharedPreferences("sharely", Context.MODE_PRIVATE).edit().putBoolean(ENABLED, enabled).apply()
    CrashReportRepository(context).discardPending()
}
private const val MAX_MESSAGE = 4096
private const val MAX_STACK = 8192

/**
 * Keeps uncaught-exception reports on the device until a later launch sends them.
 * Only the exception type and code frames are stored: no file contents, keys,
 * message text, contacts or chunks are ever read here.
 */
class CrashReportRepository(private val context: Context) {
    private val directory = File(context.filesDir, "crash-reports")

    fun save(throwable: Throwable) {
        if (!directory.isDirectory && !directory.mkdirs()) return
        val report = JSONObject()
            .put("app", "android")
            .put("version", version())
            .put("message", throwable.javaClass.name.take(MAX_MESSAGE))
            .put("stack", stack(throwable).take(MAX_STACK))
            .put("occurred_at", System.currentTimeMillis() / 1000)
        val name = "crash-%020d-%s.json".format(System.currentTimeMillis(), UUID.randomUUID())
        runCatching { File(directory, name).writeText(report.toString()) }
        val pending = pending()
        if (pending.size > MAX_PENDING) pending.dropLast(MAX_PENDING).forEach(File::delete)
    }

    fun submitPending(client: SharelyClient) {
        for (file in pending()) {
            val sent = runCatching {
                val report = JSONObject(file.readText())
                client.submitCrashReport(
                    app = report.getString("app"),
                    version = report.getString("version"),
                    message = report.getString("message"),
                    stack = report.getString("stack"),
                    occurredAt = report.getLong("occurred_at").toULong(),
                )
            }.isSuccess
            if (!sent) return
            file.delete()
        }
    }

    /** Drop reports not sent yet, for when the user changes the switch. */
    fun discardPending() {
        pending().forEach(File::delete)
    }

    private fun pending(): List<File> =
        directory.listFiles { file -> file.name.startsWith("crash-") && file.name.endsWith(".json") }
            ?.sortedBy { it.name }
            ?: emptyList()

    @Suppress("DEPRECATION")
    private fun version(): String =
        context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: "unknown"

    private fun stack(throwable: Throwable): String {
        val frames = throwable.stackTrace.take(200).joinToString("\n") { frame ->
            "${frame.className}.${frame.methodName} (${frame.fileName}:${frame.lineNumber})"
        }
        val causes = generateSequence(throwable.cause) { it.cause }
            .take(8)
            .joinToString("\n") { "caused by ${it.javaClass.name}" }
        return listOf(frames, causes).filter(String::isNotBlank).joinToString("\n")
            .ifBlank { throwable.javaClass.name }
    }
}

/**
 * With crash reporting on, write a pending report before Android closes the app.
 * Either way, let it crash normally.
 */
class CrashHandler(
    private val context: Context,
    private val previous: Thread.UncaughtExceptionHandler?,
) : Thread.UncaughtExceptionHandler {
    private val repository = CrashReportRepository(context)

    override fun uncaughtException(thread: Thread, throwable: Throwable) {
        runCatching { if (crashReportingEnabled(context)) repository.save(throwable) }
        if (previous != null) previous.uncaughtException(thread, throwable)
        else Runtime.getRuntime().halt(2)
    }
}
