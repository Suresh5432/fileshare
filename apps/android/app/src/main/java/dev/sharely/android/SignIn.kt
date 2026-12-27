package dev.sharely.android

import androidx.compose.ui.platform.LocalContext
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.CoroutineScope
import uniffi.sharely_ffi.AccountDeviceInfo
import uniffi.sharely_ffi.AccountInfo
import uniffi.sharely_ffi.LoginInfo
import uniffi.sharely_ffi.ProfileInfo
import uniffi.sharely_ffi.ProfileTotals
import uniffi.sharely_ffi.SharelyException
import uniffi.sharely_ffi.avatars

@Composable
private fun Typed(label: String, value: String, type: KeyboardType = KeyboardType.Text, onChange: (String) -> Unit) {
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = type, autoCorrectEnabled = false),
        visualTransformation = if (type == KeyboardType.Password) PasswordVisualTransformation() else VisualTransformation.None,
        modifier = Modifier.fillMaxWidth(),
    )
}

/** Signing in, a new account, or a forgotten password: one at a time. */
@Composable
fun SignInSection(sharely: Sharely, scope: CoroutineScope, state: ActionState, onAccount: (AccountInfo) -> Unit) {
    var step by remember { mutableStateOf("in") }
    var name by remember { mutableStateOf("") }
    var email by remember { mutableStateOf("") }
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    var devices by remember { mutableStateOf<List<AccountDeviceInfo>>(emptyList()) }

    fun go(next: String) {
        step = next
        code = ""
        password = ""
        state.show(null)
    }
    fun enter(working: String, said: String, get: () -> AccountInfo) = scope.perform(state, working) {
        val account = io { get().also { runCatching { sharely.registerPush() } } }
        password = ""
        onAccount(account)
        said
    }
    fun signIn(replace: ByteArray?) = scope.perform(state, "Signing in…") {
        try {
            val account = io {
                sharely.client.signInWithPassword(name.trim(), password, replace).also { runCatching { sharely.registerPush() } }
            }
            password = ""
            onAccount(account)
            "You are signed in."
        } catch (error: SharelyException.LimitReached) {
            devices = io { sharely.client.devicesWithPassword(name.trim(), password) }
            if (devices.isEmpty()) throw error
            step = "full"
            null
        }
    }

    when (step) {
        "in" -> {
            SectionTitle("Sign in")
            Text("Use the same username or email address and password as on the website.")
            Typed("Email address or username", name, KeyboardType.Email) { name = it }
            Typed("Password", password, KeyboardType.Password) { password = it }
            WideButton("Sign in", enabled = !state.busy && name.isNotBlank() && password.isNotEmpty(), state = state) { signIn(null) }
            Row {
                TextButton(onClick = { go("up") }) { Text("Create an account") }
                TextButton(onClick = { go("forgot") }) { Text("Forgot password?") }
            }
        }
        "full" -> {
            SectionTitle("Choose a device to remove")
            Text("Your plan allows no more devices. Remove one to sign in here; files it already has stay on it.")
            devices.forEach { device ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(device.name, Modifier.weight(1f))
                    TextButton(enabled = !state.busy, onClick = { signIn(device.deviceId) }) { Text("Remove") }
                }
            }
            TextButton(onClick = { go("in") }) { Text("Back") }
        }
        "up" -> {
            SectionTitle("Create an account")
            Typed("Email address", email, KeyboardType.Email) { email = it }
            Typed("Username", username) { username = it }
            Typed("New password", password, KeyboardType.Password) { password = it }
            Text("At least 10 characters. The server never sees it.", style = MaterialTheme.typography.bodySmall)
            WideButton(
                "Create account",
                enabled = !state.busy && email.isNotBlank() && username.isNotBlank() && password.isNotEmpty(),
                state = state,
            ) {
                scope.perform(state, "Creating the account…") {
                    if (io { sharely.client.sendSignUpCode(email.trim(), username.trim(), password) }) {
                        code = ""
                        step = "code"
                        return@perform "We sent a code to your email address."
                    }
                    val account = io {
                        sharely.client.createAccountWithPassword(email.trim(), username.trim(), password, null)
                            .also { runCatching { sharely.registerPush() } }
                    }
                    password = ""
                    onAccount(account)
                    "Account created."
                }
            }
            TextButton(onClick = { go("in") }) { Text("I have an account") }
        }
        "code" -> {
            SectionTitle("Confirm your email address")
            Text("Type the 6 digits we sent to ${email.trim()}.")
            Typed("Code", code, KeyboardType.Number) { code = it }
            WideButton("Confirm", enabled = !state.busy && code.isNotBlank(), state = state) {
                enter("Creating the account…", "Account created.") {
                    sharely.client.createAccountWithPassword(email.trim(), username.trim(), password, code.trim())
                }
            }
            TextButton(onClick = { go("up") }) { Text("Back") }
        }
        "forgot" -> {
            SectionTitle("Forgot password")
            Typed("Email address or username", name, KeyboardType.Email) { name = it }
            WideButton("Send a code", enabled = !state.busy && name.isNotBlank(), state = state) {
                scope.perform(state, "Sending the code…") {
                    io { sharely.client.sendResetCode(name.trim()) }
                    code = ""
                    password = ""
                    step = "reset"
                    "If there is an account with that name, a code is on its way."
                }
            }
            TextButton(onClick = { go("in") }) { Text("Back") }
        }
        "reset" -> {
            SectionTitle("Set a new password")
            Typed("Code", code, KeyboardType.Number) { code = it }
            Typed("New password", password, KeyboardType.Password) { password = it }
            WideButton("Set password", enabled = !state.busy && code.isNotBlank() && password.isNotEmpty(), state = state) {
                enter("Setting the password…", "Your password is changed, and you are signed in.") {
                    sharely.client.resetPassword(name.trim(), code.trim(), password)
                }
            }
            TextButton(onClick = { go("forgot") }) { Text("Back") }
        }
    }
}

@Composable
private fun Totals(label: String, totals: ProfileTotals, modifier: Modifier) {
    val seconds = (totals.durationMs / 1000uL).coerceAtLeast(1uL)
    Column(
        modifier.clip(MaterialTheme.shapes.small).background(MaterialTheme.colorScheme.primary.copy(alpha = 0.1f)).padding(12.dp),
    ) {
        Text(totals.files.toString(), style = MaterialTheme.typography.titleLarge)
        Text("${if (totals.files == 1uL) "file" else "files"} $label")
        Text(
            if (totals.files == 0uL) "None yet"
            else "${formatBytes(totals.sizeBytes)} in " + if (seconds < 60uL) "$seconds s" else "${seconds / 60uL} min",
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

/** Who this account is to others, what it sent and received, and how it is signed in to. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ProfileSection(sharely: Sharely, onSignedOut: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var profile by remember { mutableStateOf<ProfileInfo?>(null) }
    var login by remember { mutableStateOf<LoginInfo?>(null) }
    var visits by remember { mutableIntStateOf(0) }
    var dialog by remember { mutableStateOf("") }
    LaunchedEffect(visits) {
        try {
            val (mine, how) = io { sharely.client.profile() to sharely.client.loginInfo() }
            profile = mine
            login = how
            Myself.refresh(context)
        } catch (error: Exception) {
            if (error is kotlinx.coroutines.CancellationException) throw error
            state.show(error.userMessage(), error = true)
        }
    }

    SectionTitle("Profile")
    InfoCard {
        profile?.let { mine ->
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                Face(mine.avatar, mine.username.orEmpty(), 72.dp)
                Column {
                    Text(mine.username ?: "No username yet", style = MaterialTheme.typography.titleMedium)
                    mine.email?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                    Text("Since " + DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(mine.createdAt * 1000)), style = MaterialTheme.typography.bodySmall)
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Totals("sent", mine.sent, Modifier.weight(1f))
                Totals("received", mine.received, Modifier.weight(1f))
            }
            FlowRow {
                TextButton(onClick = { dialog = "picture" }) { Text("Change picture") }
                if (login != null) TextButton(onClick = { dialog = "email" }) { Text("Change email") }
                TextButton(onClick = { dialog = "password" }) { Text(if (login == null) "Set a password" else "Change password") }
                if (mine.sent.files + mine.received.files > 0uL) TextButton(onClick = { dialog = "totals" }) { Text("Clear totals") }
                if (login != null) TextButton(onClick = { dialog = "out" }) { Text("Sign out", color = MaterialTheme.colorScheme.error) }
            }
        }
        StatusLine(state)
    }

    fun close() {
        dialog = ""
        visits += 1
    }
    when (dialog) {
        "picture" -> FormDialog("Choose a picture", yes = null, onYes = {}, onDismiss = { dialog = "" }) {
            fun choose(number: UShort?) {
                dialog = ""
                scope.perform(state, "Saving…") {
                    io { sharely.client.setAvatar(number) }
                    visits += 1
                    "Your picture is changed."
                }
            }
            Text("Friends, groups and people nearby see it.")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                avatars().forEach { one ->
                    avatarImage(one.number)?.let { image ->
                        Image(image, contentDescription = one.label, modifier = Modifier.size(56.dp).clip(CircleShape).clickable { choose(one.number) })
                    }
                }
            }
            TextButton(onClick = { choose(null) }) { Text("Use no picture") }
        }
        "email", "password" -> LoginDialog(sharely, login, changesEmail = dialog == "email", onDismiss = { dialog = "" }, onDone = ::close)
        "totals" -> ConfirmDialog(
            title = "Clear the totals?",
            text = "The counts of what you sent and received start again, on the website too.",
            confirm = "Clear",
            onConfirm = {
                scope.perform(state, "Clearing…") {
                    io { sharely.client.clearProfileHistory() }
                    visits += 1
                    "Cleared."
                }
            },
            onDismiss = { dialog = "" },
        )
        "out" -> {
            val here = rememberActionState()
            var password by remember { mutableStateOf("") }
            // Not on the device whose key the password opens: that one only steps aside.
            var asks by remember { mutableStateOf<Boolean?>(null) }
            LaunchedEffect(Unit) { asks = runCatching { io { sharely.client.signOutNeedsPassword() } }.getOrDefault(true) }
            FormDialog("Sign out", yes = "Sign out", enabled = !here.busy && (asks == false || password.isNotEmpty()), state = here, onDismiss = { dialog = "" }, onYes = {
                scope.perform(here, "Signing out…") {
                    io { sharely.client.signOut(password) }
                    Myself.refresh(context)
                    dialog = ""
                    onSignedOut()
                    null
                }
            }) {
                Text("This device leaves the account. Received files, contacts and notes stay on it, and your password brings it back.")
                if (asks == true) Typed("Your password", password, KeyboardType.Password) { password = it }
            }
        }
    }
}

/** A new email address, a new password, or both for an account that had neither. */
@Composable
private fun LoginDialog(sharely: Sharely, login: LoginInfo?, changesEmail: Boolean, onDismiss: () -> Unit, onDone: () -> Unit) {
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    val asksEmail = changesEmail || login == null
    var email by remember { mutableStateOf("") }
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    var sentTo by remember { mutableStateOf<String?>(null) }
    FormDialog(
        title = if (changesEmail) "Change email address" else if (login == null) "Set a password" else "Change password",
        yes = "Save",
        enabled = !state.busy && password.isNotEmpty() && (!asksEmail || email.isNotBlank()),
        state = state,
        onDismiss = onDismiss,
        onYes = {
            scope.perform(state, "Saving…") {
                val address = email.trim()
                if (asksEmail && sentTo != address && io { sharely.client.sendEmailCode(address) }) {
                    sentTo = address
                    return@perform "We sent a code to $address. Type it above and save again."
                }
                val typed = code.trim().ifEmpty { null }
                io {
                    if (changesEmail) sharely.client.changeEmail(address, password, typed)
                    else sharely.client.setLogin(login?.email ?: address, login?.username ?: username.trim(), password, typed)
                }
                onDone()
                null
            }
        },
    ) {
        if (login == null) Text("With a password you can sign in on other devices and on the website, and friends can find you by your username.")
        if (asksEmail) Typed(if (changesEmail) "New email address" else "Email address", email, KeyboardType.Email) { email = it }
        if (login == null) Typed("Username", username) { username = it }
        Typed(if (changesEmail) "Your password" else "New password", password, KeyboardType.Password) { password = it }
        if (sentTo != null) Typed("Code from the email", code, KeyboardType.Number) { code = it }
    }
}
