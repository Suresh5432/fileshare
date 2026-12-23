package dev.sharely.android

import android.content.Context
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.launch
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

data class SettingsUiState(
    val knownDevicesOnly: Boolean,
    val backgroundDocumentSync: Boolean,
    /** Null when this build has no push service. */
    val pushEnabled: Boolean?,
    val crashReportingEnabled: Boolean,
    val serverUrl: String?,
)

/** Owns settings persistence and background work scheduling for the Settings screen. */
class SettingsRepository(context: Context, private val sharely: Sharely) {
    private val appContext = context.applicationContext

    fun load(): SettingsUiState = SettingsUiState(
        knownDevicesOnly = sharely.receiveKnownDevicesOnly,
        backgroundDocumentSync = sharely.backgroundDocumentSyncEnabled,
        pushEnabled = sharely.pushEnabled.takeIf { Push.configured },
        crashReportingEnabled = sharely.crashReportingEnabled,
        serverUrl = sharely.serverUrl,
    )

    fun setKnownDevicesOnly(enabled: Boolean) {
        sharely.receiveKnownDevicesOnly = enabled
    }

    fun setBackgroundDocumentSync(enabled: Boolean) {
        sharely.backgroundDocumentSyncEnabled = enabled
        if (enabled) DocumentSyncWorker.enable(appContext) else DocumentSyncWorker.disable(appContext)
    }

    suspend fun setPush(enabled: Boolean) = io { sharely.setPush(enabled) }

    fun setCrashReporting(enabled: Boolean) {
        sharely.crashReportingEnabled = enabled
    }
}

class SettingsViewModel(private val repository: SettingsRepository) : ViewModel() {
    var state by mutableStateOf(repository.load())
        private set

    fun setKnownDevicesOnly(enabled: Boolean) {
        repository.setKnownDevicesOnly(enabled)
        state = state.copy(knownDevicesOnly = enabled)
    }

    fun setBackgroundDocumentSync(enabled: Boolean) {
        repository.setBackgroundDocumentSync(enabled)
        state = state.copy(backgroundDocumentSync = enabled)
    }

    fun setPush(enabled: Boolean) {
        state = state.copy(pushEnabled = enabled)
        viewModelScope.launch { repository.setPush(enabled) }
    }

    fun setCrashReporting(enabled: Boolean) {
        repository.setCrashReporting(enabled)
        state = state.copy(crashReportingEnabled = enabled)
    }

    companion object {
        fun factory(context: Context, sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(SettingsViewModel::class.java))
                    return SettingsViewModel(SettingsRepository(context, sharely)) as T
                }
            }
    }
}
