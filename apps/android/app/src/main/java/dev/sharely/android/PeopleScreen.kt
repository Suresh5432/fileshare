package dev.sharely.android

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.text.input.KeyboardCapitalization
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.RecipientGroupInfo

/** Contacts (other people's accounts or single devices) and recipient groups. */
@Composable
fun PeopleScreen(sharely: Sharely) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var accountId by remember { mutableStateOf<String?>(null) }
    var deviceKey by remember { mutableStateOf("") }
    var fingerprint by remember { mutableStateOf("") }
    var contacts by remember { mutableStateOf<List<ContactInfo>>(emptyList()) }
    var groups by remember { mutableStateOf<List<RecipientGroupInfo>>(emptyList()) }

    var newName by remember { mutableStateOf("") }
    var newCode by remember { mutableStateOf("") }
    var newVerified by remember { mutableStateOf(false) }

    var groupName by remember { mutableStateOf("") }
    var groupMembers by remember { mutableStateOf(setOf<String>()) }

    var renaming by remember { mutableStateOf<ContactInfo?>(null) }
    var removing by remember { mutableStateOf<ContactInfo?>(null) }
    var deletingGroup by remember { mutableStateOf<RecipientGroupInfo?>(null) }

    suspend fun reload() {
        val loaded = io {
            Triple(sharely.client.listContacts(), sharely.client.listRecipientGroups(), sharely.client.ownAccount())
        }
        contacts = loaded.first
        groups = loaded.second
        accountId = loaded.third?.userId?.toHex()
    }

    val scanNewContact = rememberQrScanner(state) { scanned ->
        val name = newName.trim()
        scope.perform(state, "Adding…") {
            val contact = io { sharely.client.addContactFromQr(name, scanned) }
            newName = ""
            reload()
            "Added ${contact.name} (${contact.devices.size} device(s)), verified by QR."
        }
    }
    var verifying by remember { mutableStateOf<ContactInfo?>(null) }
    val scanToVerify = rememberQrScanner(state) { scanned ->
        val contact = verifying ?: return@rememberQrScanner
        verifying = null
        scope.perform(state, "Checking…") {
            io { sharely.client.verifyContactByQr(contact.contactId, scanned) }
            reload()
            "${contact.name} is verified by QR."
        }
    }

    LaunchedEffect(Unit) {
        runCatching {
            val device = io { sharely.client.deviceInfo() }
            deviceKey = device.publicKey.toHex()
            fingerprint = device.fingerprint
            reload()
        }.onFailure { state.show(it.userMessage(), error = true) }
    }

    ScreenColumn {
        SectionTitle("Your details")
        InfoCard {
            val id = accountId
            Text("Let the other person scan this on their People tab:")
            QrImage(id ?: deviceKey)
            if (id != null) {
                Text("Account ID — give this to people who want to send to all your devices:")
                Text(id, style = MaterialTheme.typography.bodySmall)
                Row {
                    TextButton(onClick = { context.copyText("Sharely account ID", id) }) { Text("Copy") }
                    TextButton(onClick = { context.shareText(id) }) { Text("Share") }
                }
            } else {
                Text("Create or join an account on the Account tab to get an account ID. Until then, share this device's key.")
            }
            Text("This device's key:")
            Text(deviceKey, style = MaterialTheme.typography.bodySmall)
            Row {
                TextButton(onClick = { context.copyText("Sharely device key", deviceKey) }) { Text("Copy") }
                TextButton(onClick = { context.shareText(deviceKey) }) { Text("Share") }
            }
            Text("Fingerprint: $fingerprint", style = MaterialTheme.typography.bodySmall)
        }

        SectionTitle("Add a contact")
        OutlinedTextField(
            value = newName,
            onValueChange = { newName = it },
            label = { Text("Name") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words),
            modifier = Modifier.fillMaxWidth(),
        )
        WideButton("Scan their QR code", enabled = !state.busy && newName.isNotBlank()) { scanNewContact() }
        Text("Or paste their code:", style = MaterialTheme.typography.bodySmall)
        OutlinedTextField(
            value = newCode,
            onValueChange = { newCode = it },
            label = { Text("Their account ID or device key") },
            modifier = Modifier.fillMaxWidth(),
        )
        Row(verticalAlignment = Alignment.CenterVertically) {
            Checkbox(checked = newVerified, onCheckedChange = { newVerified = it })
            Text("I got this from them directly, or compared the fingerprint with their screen")
        }
        WideButton("Add contact", enabled = !state.busy && newName.isNotBlank() && newCode.isNotBlank()) {
            scope.perform(state, "Adding…") {
                val bytes = newCode.hexToBytes() ?: error("That is not an account ID or device key.")
                val contact = io {
                    when (bytes.size) {
                        32 -> sharely.client.addAccountContact(newName.trim(), bytes, newVerified)
                        64 -> sharely.client.addContact(newName.trim(), bytes, newVerified)
                        else -> error("An account ID has 64 characters and a device key 128.")
                    }
                }
                newName = ""
                newCode = ""
                newVerified = false
                reload()
                "Added ${contact.name} (${contact.devices.size} device(s))."
            }
        }

        SectionTitle("Contacts")
        if (contacts.isEmpty()) Text("No contacts yet.")
        contacts.forEach { contact ->
            InfoCard {
                Text(contact.name, style = MaterialTheme.typography.titleSmall)
                Text(
                    (if (contact.userId != null) "Account" else "Single device") + " · " + verificationLabel(contact.verification),
                    style = MaterialTheme.typography.bodySmall,
                )
                contact.devices.forEach { device ->
                    Text(
                        "${device.name}: ${device.fingerprint}" + if (device.revoked) " (removed)" else "",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                Row {
                    if (contact.verification == "first_use") {
                        TextButton(enabled = !state.busy, onClick = {
                            scope.perform(state, "Saving…") {
                                io { sharely.client.verifyContact(contact.contactId) }
                                reload()
                                "${contact.name} is marked as verified."
                            }
                        }) { Text("Verified") }
                    }
                    if (contact.userId != null) {
                        TextButton(enabled = !state.busy, onClick = {
                            scope.perform(state, "Fetching their devices…") {
                                val updated = io { sharely.client.refreshContact(contact.contactId) }
                                reload()
                                "${updated.name} has ${updated.devices.count { !it.revoked }} device(s)."
                            }
                        }) { Text("Refresh") }
                    }
                }
                Row {
                    if (contact.verification != "qr") {
                        TextButton(enabled = !state.busy, onClick = {
                            verifying = contact
                            scanToVerify()
                        }) { Text("Verify by QR") }
                    }
                    TextButton(enabled = !state.busy, onClick = { renaming = contact }) { Text("Rename") }
                    TextButton(enabled = !state.busy, onClick = { removing = contact }) { Text("Remove") }
                }
            }
        }

        SectionTitle("Groups")
        groups.forEach { group ->
            InfoCard {
                Text(group.name, style = MaterialTheme.typography.titleSmall)
                Text(memberNames(group, contacts), style = MaterialTheme.typography.bodySmall)
                TextButton(enabled = !state.busy, onClick = { deletingGroup = group }) { Text("Delete") }
            }
        }
        if (contacts.isEmpty()) {
            Text("Add contacts to make a group.")
        } else {
            OutlinedTextField(
                value = groupName,
                onValueChange = { groupName = it },
                label = { Text("New group name") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            contacts.forEach { contact ->
                val key = contact.contactId.toHex()
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(
                        checked = key in groupMembers,
                        onCheckedChange = { checked -> groupMembers = if (checked) groupMembers + key else groupMembers - key },
                    )
                    Text(contact.name)
                }
            }
            WideButton("Create group", enabled = !state.busy && groupName.isNotBlank() && groupMembers.isNotEmpty()) {
                scope.perform(state, "Creating…") {
                    val devices = contacts
                        .filter { it.contactId.toHex() in groupMembers }
                        .flatMap { contact -> contact.devices.filterNot { it.revoked }.map { it.deviceId } }
                    val group = io { sharely.client.createRecipientGroup(groupName.trim(), devices) }
                    groupName = ""
                    groupMembers = emptySet()
                    reload()
                    "Created ${group.name}. Send to it from the Inbox tab."
                }
            }
            Text(
                "A group holds the devices its contacts have now. Make it again after a contact adds a device.",
                style = MaterialTheme.typography.bodySmall,
            )
        }
        StatusLine(state)
    }

    renaming?.let { contact ->
        var name by remember(contact.contactId.toHex()) { mutableStateOf(contact.name) }
        AlertDialog(
            onDismissRequest = { renaming = null },
            title = { Text("Rename contact") },
            text = { OutlinedTextField(value = name, onValueChange = { name = it }, singleLine = true) },
            confirmButton = {
                TextButton(enabled = name.isNotBlank(), onClick = {
                    renaming = null
                    scope.perform(state, "Renaming…") {
                        io { sharely.client.renameContact(contact.contactId, name.trim()) }
                        reload()
                        null
                    }
                }) { Text("Rename") }
            },
            dismissButton = { TextButton(onClick = { renaming = null }) { Text("Cancel") } },
        )
    }
    removing?.let { contact ->
        ConfirmDialog(
            title = "Remove ${contact.name}?",
            text = "You will no longer be able to send to or receive from their devices until you add them again.",
            confirm = "Remove",
            onConfirm = {
                scope.perform(state, "Removing…") {
                    io { sharely.client.removeContact(contact.contactId) }
                    reload()
                    "Removed ${contact.name}."
                }
            },
            onDismiss = { removing = null },
        )
    }
    deletingGroup?.let { group ->
        ConfirmDialog(
            title = "Delete ${group.name}?",
            text = "The contacts in it stay.",
            confirm = "Delete",
            onConfirm = {
                scope.perform(state, "Deleting…") {
                    io { sharely.client.deleteRecipientGroup(group.groupId) }
                    reload()
                    "Deleted ${group.name}."
                }
            },
            onDismiss = { deletingGroup = null },
        )
    }
}

fun verificationLabel(verification: String): String = when (verification) {
    "first_use" -> "not verified"
    "fingerprint" -> "verified"
    "qr" -> "verified by QR"
    else -> verification
}

/** The contacts a group's devices belong to, and how many devices it has left. */
fun memberNames(group: RecipientGroupInfo, contacts: List<ContactInfo>): String {
    val ids = group.deviceIds.map { it.toHex() }.toSet()
    val names = contacts
        .filter { contact -> contact.devices.any { !it.revoked && it.deviceId.toHex() in ids } }
        .map { it.name }
    return if (names.isEmpty()) "No current contacts" else names.joinToString(", ")
}
