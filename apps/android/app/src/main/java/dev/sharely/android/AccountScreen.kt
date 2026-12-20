package dev.sharely.android

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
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
fun AccountScreen(sharely: Sharely) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var serverUrl by remember { mutableStateOf(sharely.serverUrl.orEmpty()) }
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
        account = io { sharely.client.ownAccount() }
        left = io { sharely.client.leftAccountStatus() }
    }

    fun checkRequest(request: String) {
        scope.perform(state, "Reading the request…") {
            pending = io { sharely.client.describeJoinRequest(request.trim()) }
            "Compare the fingerprint with the new device's screen."
        }
    }

    val scanAccountId = rememberQrScanner(state) { scanned ->
        if (scanned.hexToBytes()?.size == 32) {
            joinUserId = scanned
            state.show("Account ID scanned. Now make the join request.")
        } else {
            state.show("That QR code is not a Sharely account ID.", error = true)
        }
    }
    val scanJoinRequest = rememberQrScanner(state) { scanned ->
        approveText = scanned
        pending = null
        checkRequest(scanned)
    }

    LaunchedEffect(Unit) {
        runCatching { io { sharely.client.deviceInfo().fingerprint to sharely.client.ownAccount() } }
            .onSuccess { (device, own) ->
                fingerprint = device
                account = own
            }
            .onFailure { state.show(it.userMessage(), error = true) }
        runCatching { io { sharely.client.leftAccountStatus() } }.onSuccess { left = it }
        // Ask the server whether this device is still in its account; offline or
        // with no server set, keep what is known.
        if (account != null) {
            runCatching { io { sharely.client.accountStatus() } }
                .onSuccess { status ->
                    if (status == AccountStatus.DELETED || status == AccountStatus.REMOVED) reloadAccount()
                }
        }
    }

    ScreenColumn {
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
                io { sharely.connect(serverUrl) }
                "Server saved."
            }
        }
        Text("This device's fingerprint: $fingerprint", style = MaterialTheme.typography.bodySmall)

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
                        io { sharely.client.dismissAccountNotice() }
                        left = AccountStatus.NO_ACCOUNT
                        null
                    }
                }) { Text("Dismiss") }
            }
        }
        if (current == null) {
            SectionTitle("Start")
            Text("Create a new account with this device, or add this device to an account you already use.")
            WideButton("Create account", enabled = !state.busy) {
                scope.perform(state, "Creating the account…") {
                    account = io { sharely.client.createAccount() }
                    "Account created."
                }
            }
            SectionTitle("Join an existing account")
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
                    joinRequest = io { sharely.client.joinRequest(userId) }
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
                        account = io { sharely.client.joinAccount(userId) }
                        joinRequest = null
                        "This device joined the account."
                    }
                }
            }
        } else {
            SectionTitle("Account")
            val userIdHex = current.userId.toHex()
            InfoCard {
                Text("Account ID", style = MaterialTheme.typography.titleSmall)
                Text(userIdHex, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                TextButton(onClick = { context.copyText("Sharely account ID", userIdHex) }) { Text("Copy") }
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                OutlinedButton(enabled = !state.busy, onClick = {
                    scope.perform(state, "Refreshing…") {
                        try {
                            account = io { sharely.client.refreshAccount() }
                        } finally {
                            reloadAccount()
                        }
                        "Device list is up to date."
                    }
                }) { Text("Refresh") }
                TextButton(enabled = !state.busy, onClick = {
                    scope.perform(state, "Loading usage…") {
                        usage = io { sharely.client.fetchUsage() }
                        null
                    }
                }) { Text("Show usage") }
                TextButton(enabled = !state.busy, onClick = {
                    scope.perform(state, "Loading the plan…") {
                        plan = io { sharely.client.fetchEntitlement() }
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

            PlanSection(sharely, state)

            SectionTitle("Devices")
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
            Text("1. On the new device, open Account, tap Scan account ID and scan this:")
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
                            account = io { sharely.client.approveDevice(approveText.trim()) }
                            approveText = ""
                            pending = null
                            "Approved. On the new device, tap “I approved it — join”."
                        }
                    }
                }
            }

            SectionTitle("Delete account")
            Text(
                "Deletes the account and everything it stored on the server. " +
                    "Contacts, received files and notes stay on this device.",
            )
            TextButton(enabled = !state.busy, onClick = { deleting = true }) { Text("Delete account…") }
        }
        StatusLine(state)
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
                    io { sharely.client.deleteAccount() }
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
                    account = io { sharely.client.revokeDevice(device.deviceId) }
                    io { sharely.client.syncDocuments(0uL) }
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
