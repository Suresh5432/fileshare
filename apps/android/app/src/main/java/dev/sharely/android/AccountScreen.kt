package dev.sharely.android

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.unit.dp
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import uniffi.sharely_ffi.AccountDeviceInfo
import uniffi.sharely_ffi.AccountInfo
import uniffi.sharely_ffi.AccountStatus
import uniffi.sharely_ffi.EntitlementInfo
import uniffi.sharely_ffi.JoinRequestInfo
import uniffi.sharely_ffi.UsageInfo

@Composable
fun AccountScreen(sharely: Sharely, devicesOnly: Boolean, onBack: () -> Unit, startsAtSettings: Boolean = false) {
    val context = LocalContext.current
    val accountVm: AccountViewModel = viewModel(key = "account", factory = AccountViewModel.factory(context, sharely))
    val repository = accountVm.repository
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var view by remember { mutableIntStateOf(if (startsAtSettings) 1 else 0) }
    var advanced by remember { mutableStateOf(false) }
    var serverUrl by remember { mutableStateOf(repository.serverUrl()) }
    var account by remember { mutableStateOf<AccountInfo?>(null) }
    var plan by remember { mutableStateOf<EntitlementInfo?>(null) }
    var usage by remember { mutableStateOf<UsageInfo?>(null) }
    var fingerprint by remember { mutableStateOf("") }
    var joinUserId by remember { mutableStateOf("") }
    var joinRequest by remember { mutableStateOf<String?>(null) }
    var approveText by remember { mutableStateOf("") }
    var pending by remember { mutableStateOf<JoinRequestInfo?>(null) }
    var removing by remember { mutableStateOf<AccountDeviceInfo?>(null) }
    var deleting by remember { mutableStateOf(false) }
    var left by remember { mutableStateOf(AccountStatus.NO_ACCOUNT) }

    // After a refresh fails, the device may have left the account.
    suspend fun reloadAccount() {
        val refreshed = repository.reloadAccount()
        account = refreshed.first
        left = refreshed.second
    }

    fun checkRequest(request: String) {
        scope.perform(state, "Reading the request…") {
            pending = repository.describeJoinRequest(request)
            "Compare the fingerprint with the new device's screen."
        }
    }

    val scanAccountId = rememberQrScanner { scanned ->
        if (scanned.hexToBytes()?.size == 32) {
            joinUserId = scanned
            state.show("Account ID scanned. Now make the join request.")
        } else {
            state.show("That QR code is not a Sharely account ID.", error = true)
        }
    }
    val scanJoinRequest = rememberQrScanner { scanned ->
        approveText = scanned
        pending = null
        checkRequest(scanned)
    }

    LaunchedEffect(Unit) {
        runCatching { repository.deviceFingerprint() to repository.account() }
            .onSuccess { (device, own) ->
                fingerprint = device
                account = own
            }
            .onFailure { state.show(it.userMessage(), error = true) }
        runCatching { repository.leftStatus() }.onSuccess { left = it }
        // Ask the server whether this device is still in its account; offline or
        // with no server set, keep what is known.
        if (account != null) {
            runCatching { repository.accountStatus() }
                .onSuccess { status ->
                    if (status == AccountStatus.DELETED || status == AccountStatus.REMOVED) reloadAccount()
                }
        }
    }

    Column(Modifier.fillMaxSize()) {
    TopLine(if (devicesOnly) "My devices" else "Account and settings", onBack)
    if (!devicesOnly) Column(Modifier.padding(horizontal = 16.dp)) { Segments(listOf("Account", "Settings"), view) { view = it } }
    if (view == 1) return@Column SettingsScreen(sharely)
    Page {
        val current = account
        if (current == null && (left == AccountStatus.DELETED || left == AccountStatus.REMOVED)) {
            InfoCard {
                Text("This device left its account", style = MaterialTheme.typography.titleSmall)
                Text(
                    if (left == AccountStatus.DELETED) {
                        "The account was deleted, from this device or another one."
                    } else {
                        "Another device of the account removed this one."
                    } + " Contacts, received files and documents stay on this device. " +
                        "Create a new account or join one to send again."
                )
                TextButton(onClick = {
                    scope.perform(state, "Dismissing…") {
                        repository.dismissNotice()
                        left = AccountStatus.NO_ACCOUNT
                        null
                    }
                }) { Text("Dismiss") }
            }
        }
        if (current == null) {
            SignInSection(sharely, scope, state) { account = it }
            Heading("Advanced", if (advanced) "Hide" else "Show") { advanced = !advanced }
            if (advanced) {
            SectionTitle("Without a password")
            Text("Create a new account with this device only. You can add a password later.")
            WideButton("Create without a password", enabled = !state.busy) {
                scope.perform(state, "Creating the account…") {
                    account = repository.createAccount()
                    "Account created."
                }
            }
            SectionTitle("Join with another device")
            Text("On a device already in the account, open Account: scan the QR code it shows under Add a device, or copy its account ID.")
            WideButton("Scan account ID", enabled = !state.busy) { scanAccountId() }
            OutlinedTextField(
                value = joinUserId,
                onValueChange = { joinUserId = it },
                label = { Text("Account ID") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            WideButton("Make join request", enabled = !state.busy && joinUserId.isNotBlank()) {
                scope.perform(state, "Preparing the request…") {
                    val userId = joinUserId.hexToBytes() ?: error("The account ID should be 64 hexadecimal characters.")
                    joinRequest = repository.joinRequest(userId)
                    "Send this request to the other device and approve it there."
                }
            }
            joinRequest?.let { request ->
                InfoCard {
                    Text("Join request", style = MaterialTheme.typography.titleSmall)
                    Text("On the other device, tap Scan join request and point it here.")
                    QrImage(request)
                    Text(request, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                    Text("The other device will show this fingerprint: $fingerprint")
                    Row {
                        TextButton(onClick = { context.copyText("Sharely join request", request) }) { Text("Copy") }
                        TextButton(onClick = { context.shareText(request) }) { Text("Share") }
                    }
                }
                WideButton("I approved it — join", enabled = !state.busy) {
                    scope.perform(state, "Joining…") {
                        val userId = joinUserId.hexToBytes() ?: error("Invalid account ID.")
                        account = repository.joinAccount(userId)
                        joinRequest = null
                        "This device joined the account."
                    }
                }
            }
        SectionTitle("Server")
        OutlinedTextField(
            value = serverUrl,
            onValueChange = { serverUrl = it },
            label = { Text("Server address") },
            placeholder = { Text("https://sharely.example.org") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        WideButton("Save server", enabled = !state.busy && serverUrl.isNotBlank()) {
            scope.perform(state, "Checking the address…") {
                repository.connect(serverUrl)
                "Server saved."
            }
        }
        Text("This device's fingerprint: $fingerprint", style = MaterialTheme.typography.bodySmall)

            }
        } else {
            if (!devicesOnly) {
            ProfileSection(sharely) {
                account = null
                state.show("You are signed out.", success = true)
            }
            Heading("Plan and usage")
            Row {
                TextButton(enabled = !state.busy, onClick = {
                    scope.perform(state, "Loading usage…") {
                        usage = repository.usage()
                        null
                    }
                }) { Text("Show usage") }
                TextButton(enabled = !state.busy, onClick = {
                    scope.perform(state, "Loading the plan…") {
                        plan = repository.entitlement()
                        null
                    }
                }) { Text(if (plan == null) "Show free limits" else "Refresh free limits") }
            }
            usage?.let { UsageCard(it) }
            plan?.let { limits ->
                InfoCard {
                    Text("${limits.planId.replaceFirstChar { it.uppercase() }} plan limits", style = MaterialTheme.typography.titleSmall)
                    Text("Mailbox: up to ${formatBytes(limits.mailboxShareBytes)} per share; ${formatBytes(limits.mailboxQuotaBytes)} active quota.")
                    Text("Mailbox shares expire after ${limits.shareExpiryDays} days and can reach ${limits.recipientsPerShare} recipients.")
                    Text("Share links: ${limits.activeShareLinks?.toString() ?: "unlimited"} active, up to ${formatBytes(limits.linkShareBytes)} each, for up to ${limits.shareExpiryDays} days.")
                    Text("Nearby LAN transfers have no server connection cap. Server relay use is rate-limited.", style = MaterialTheme.typography.bodySmall)
                }
            }

            PlanSection(accountVm, state)

            Heading("Advanced", if (advanced) "Hide" else "Show") { advanced = !advanced }
            if (advanced) {
            
            val userIdHex = current.userId.toHex()
            InfoCard {
                Text("Account ID", style = MaterialTheme.typography.titleSmall)
                Text(userIdHex, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                TextButton(onClick = { context.copyText("Sharely account ID", userIdHex) }) { Text("Copy") }
            }
        SectionTitle("Server")
        OutlinedTextField(
            value = serverUrl,
            onValueChange = { serverUrl = it },
            label = { Text("Server address") },
            placeholder = { Text("https://sharely.example.org") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        WideButton("Save server", enabled = !state.busy && serverUrl.isNotBlank()) {
            scope.perform(state, "Checking the address…") {
                repository.connect(serverUrl)
                "Server saved."
            }
        }
        Text("This device's fingerprint: $fingerprint", style = MaterialTheme.typography.bodySmall)

            SectionTitle("Delete account")
            Text(
                "Deletes the account and everything it stored on the server. " +
                    "Contacts, received files and notes stay on this device.",
            )
            TextButton(enabled = !state.busy, onClick = { deleting = true }) { Text("Delete account…") }
            }
            } else {
            val userIdHex = current.userId.toHex()
            Heading("Devices")
            current.devices.forEach { device ->
                InfoCard {
                    Text(
                        if (device.isThisDevice) "${device.name} (this device)" else device.name,
                        style = MaterialTheme.typography.titleSmall,
                    )
                    Text(device.deviceId.toHex(), fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                    if (!device.isThisDevice) {
                        TextButton(enabled = !state.busy, onClick = { removing = device }) { Text("Remove") }
                    }
                }
            }

            SectionTitle("Add a device")
            Text("1. On the new device, open Account, choose Advanced, tap Scan account ID and scan this:")
            QrImage(userIdHex)
            Text("2. Make the join request there, then scan the code it shows:")
            WideButton("Scan join request", enabled = !state.busy) { scanJoinRequest() }
            Text("Or paste the request:", style = MaterialTheme.typography.bodySmall)
            OutlinedTextField(
                value = approveText,
                onValueChange = {
                    approveText = it
                    pending = null
                },
                label = { Text("Join request") },
                modifier = Modifier.fillMaxWidth(),
            )
            WideButton("Check request", enabled = !state.busy && approveText.isNotBlank()) {
                checkRequest(approveText)
            }
            pending?.let { request ->
                InfoCard {
                    Text("Add “${request.name}”?", style = MaterialTheme.typography.titleSmall)
                    Text("Fingerprint: ${request.fingerprint}")
                    Text("Approve only if this matches the fingerprint on the new device.")
                    WideButton("Fingerprints match — approve", enabled = !state.busy) {
                        scope.perform(state, "Approving…") {
                            account = repository.approveDevice(approveText)
                            approveText = ""
                            pending = null
                            "Approved. On the new device, tap “I approved it — join”."
                        }
                    }
                }
            }

                OutlinedButton(enabled = !state.busy, onClick = {
                    scope.perform(state, "Refreshing…") {
                        try {
                            account = repository.refreshAccount()
                        } finally {
                            reloadAccount()
                        }
                        "Device list is up to date."
                    }
                }) { Text("Refresh") }
            }
        }
        StatusLine(state)
    }
    }

    if (deleting) {
        ConfirmDialog(
            title = "Delete your account?",
            text = "This removes the account and all its devices, shares, links, clipboard, synced " +
                "documents and plan from the server. It cannot be undone, and your other devices " +
                "will be signed out. A subscription bought in Google Play must be cancelled there.",
            confirm = "Delete account",
            onConfirm = {
                scope.perform(state, "Deleting the account…") {
                    repository.deleteAccount()
                    account = null
                    usage = null
                    "Your account was deleted."
                }
            },
            onDismiss = { deleting = false },
        )
    }

    removing?.let { device ->
        ConfirmDialog(
            title = "Remove ${device.name}?",
            text = "It will no longer be able to sign in or receive anything sent after this. " +
                "Files it already has stay on it.",
            confirm = "Remove",
            onConfirm = {
                scope.perform(state, "Removing the device…") {
                    account = repository.revoke(device)
                    "${device.name} was removed."
                }
            },
            onDismiss = { removing = null },
        )
    }
}

/** What the account uses of its plan's server allowances. */
@Composable
private fun UsageCard(usage: UsageInfo) {
    SectionTitle("Usage (${usage.planId} plan)")
    usage.lines.forEach { line ->
        InfoCard {
            Text(line.title, style = MaterialTheme.typography.titleSmall)
            Text(
                line.detail,
                color = if (line.limitReached) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            )
            LinearProgressIndicator(
                progress = { line.fraction.toFloat() },
                modifier = Modifier.fillMaxWidth(),
                color = if (line.limitReached) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
            )
            Text(line.rules, style = MaterialTheme.typography.bodySmall)
            if (line.limitReached) {
                Text(line.explanation, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
    Text(
        "Sending nearby or over the internet does not count and has no limit.",
        style = MaterialTheme.typography.bodySmall,
    )
}
