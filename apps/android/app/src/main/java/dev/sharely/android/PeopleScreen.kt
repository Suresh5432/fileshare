package dev.sharely.android

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.lifecycle.viewmodel.compose.viewModel
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.RecipientGroupInfo

/** Friends, requests and groups. */
@Composable
fun PeopleScreen(onOpenChat: (String) -> Unit, onContacts: () -> Unit, onScan: () -> Unit, onSignIn: () -> Unit) {
    Column(Modifier.fillMaxSize()) {
        TopLine("People") { Pill("Scan", Icons.Scan, onClick = onScan) }
        Page {
            FriendsSection(onOpenChat, onSignIn)
            Column(Modifier.fillMaxWidth().card()) {
                LinkRow("My code and contacts", Icons.Scan, Tint.violet, Tint.violetInk, "Add people with a QR code, no account needed", onContacts)
            }
        }
    }
}

/** Contacts (other people's accounts or single devices) and recipient groups. */
@Composable
fun ContactsScreen(sharely: Sharely, scanned: String?, onScannedTaken: () -> Unit, onBack: () -> Unit) {
    val context = LocalContext.current
    val peopleViewModel: PeopleViewModel = viewModel(factory = PeopleViewModel.factory(sharely))
    val state = peopleViewModel.state
    val qrState = rememberActionState()
    var verifying by remember { mutableStateOf<ContactInfo?>(null) }
    var renaming by remember { mutableStateOf<ContactInfo?>(null) }
    var removing by remember { mutableStateOf<ContactInfo?>(null) }
    var deletingGroup by remember { mutableStateOf<RecipientGroupInfo?>(null) }

    val scanNewContact = rememberQrScanner(qrState) { scanned ->
        peopleViewModel.addFromQr(scanned)
    }
    val scanToVerify = rememberQrScanner(qrState) { scanned ->
        verifying?.let { peopleViewModel.verifyByQr(it, scanned) }
        verifying = null
    }

    LaunchedEffect(peopleViewModel) { peopleViewModel.load() }

    LaunchedEffect(scanned) {
        if (scanned != null) {
            peopleViewModel.setNewCode(scanned)
            peopleViewModel.setNewVerified(true)
            onScannedTaken()
        }
    }

    Column(Modifier.fillMaxSize()) {
    TopLine("My code and contacts", onBack)
    Page {
        if (state.newCode.isNotBlank() && state.newVerified) {
            InfoCard {
                Text("Code scanned", style = MaterialTheme.typography.titleMedium)
                Text("Whose is it? Give the person a name to save them.")
                OutlinedTextField(state.newName, peopleViewModel::setNewName, label = { Text("Name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                WideButton("Save contact", enabled = !state.busy && state.newName.isNotBlank()) {
                    peopleViewModel.add(state.newName, state.newCode, true)
                }
            }
        }
        SectionTitle("Your details")
        InfoCard {
            val id = state.accountId
            Text("Let the other person scan this on their People tab, under My code and contacts:")
            QrImage(id ?: state.deviceKey)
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
            Text(state.deviceKey, style = MaterialTheme.typography.bodySmall)
            Row {
                TextButton(onClick = { context.copyText("Sharely device key", state.deviceKey) }) { Text("Copy") }
                TextButton(onClick = { context.shareText(state.deviceKey) }) { Text("Share") }
            }
            Text("Fingerprint: ${state.fingerprint}", style = MaterialTheme.typography.bodySmall)
        }

        SectionTitle("Add a contact")
        OutlinedTextField(
            value = state.newName,
            onValueChange = peopleViewModel::setNewName,
            label = { Text("Name") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words),
            modifier = Modifier.fillMaxWidth(),
        )
        WideButton("Scan their QR code", enabled = !state.busy && state.newName.isNotBlank()) { scanNewContact() }
        Text("Or paste their code:", style = MaterialTheme.typography.bodySmall)
        OutlinedTextField(
            value = state.newCode,
            onValueChange = peopleViewModel::setNewCode,
            label = { Text("Their account ID or device key") },
            modifier = Modifier.fillMaxWidth(),
        )
        Row(verticalAlignment = Alignment.CenterVertically) {
            Checkbox(checked = state.newVerified, onCheckedChange = peopleViewModel::setNewVerified)
            Text("I got this from them directly, or compared the fingerprint with their screen")
        }
        WideButton(
            "Add contact",
            enabled = !state.busy && state.newName.isNotBlank() && state.newCode.isNotBlank(),
        ) { peopleViewModel.add(state.newName, state.newCode, state.newVerified) }

        SectionTitle("Contacts")
        if (state.contacts.isEmpty()) Text("No contacts yet.")
        state.contacts.forEach { contact ->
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
                        TextButton(enabled = !state.busy, onClick = { peopleViewModel.verify(contact) }) {
                            Text("Verified")
                        }
                    }
                    if (contact.userId != null) {
                        TextButton(enabled = !state.busy, onClick = { peopleViewModel.refresh(contact) }) {
                            Text("Refresh")
                        }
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

        SectionTitle("Contact groups")
        Text("Lists of contacts to send to at once, on this device only.", style = MaterialTheme.typography.bodySmall)
        state.groups.forEach { group ->
            InfoCard {
                Text(group.name, style = MaterialTheme.typography.titleSmall)
                Text(memberNames(group, state.contacts), style = MaterialTheme.typography.bodySmall)
                TextButton(enabled = !state.busy, onClick = { deletingGroup = group }) { Text("Delete") }
            }
        }
        if (state.contacts.isEmpty()) {
            Text("Add contacts to make a group.")
        } else {
            OutlinedTextField(
                value = state.groupName,
                onValueChange = peopleViewModel::setGroupName,
                label = { Text("New contact group name") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            state.contacts.forEach { contact ->
                val key = contact.contactId.toHex()
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(
                        checked = key in state.groupMembers,
                        onCheckedChange = { peopleViewModel.setGroupMember(key, it) },
                    )
                    Text(contact.name)
                }
            }
            WideButton(
                "Create contact group",
                enabled = !state.busy && state.groupName.isNotBlank() && state.groupMembers.isNotEmpty(),
            ) { peopleViewModel.createGroup(state.groupName, state.groupMembers) }
            Text(
                "A group sends to every device of its contacts, including devices they add later.",
                style = MaterialTheme.typography.bodySmall,
            )
        }
        state.message?.let { message ->
            Text(
                message,
                color = if (state.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        StatusLine(qrState)
    }
    }

    renaming?.let { contact ->
        var name by remember(contact.contactId.toHex()) { mutableStateOf(contact.name) }
        AlertDialog(
            onDismissRequest = { renaming = null },
            title = { Text("Rename contact") },
            text = { OutlinedTextField(value = name, onValueChange = { name = it }, singleLine = true) },
            confirmButton = {
                TextButton(enabled = name.isNotBlank() && !state.busy, onClick = {
                    renaming = null
                    peopleViewModel.rename(contact, name)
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
                removing = null
                peopleViewModel.remove(contact)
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
                deletingGroup = null
                peopleViewModel.deleteGroup(group)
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
