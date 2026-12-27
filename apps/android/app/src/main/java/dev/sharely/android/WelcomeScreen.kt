package dev.sharely.android

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/** Shown once, before anything else. */
@Composable
fun WelcomeScreen(onContinue: () -> Unit) {
    Column(Modifier.fillMaxSize()) {
        Page(Modifier.weight(1f)) {
            Column(Modifier.fillMaxWidth().padding(vertical = 28.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Image(painterResource(R.drawable.ic_sharely_logo), contentDescription = null, modifier = Modifier.size(84.dp).clip(RoundedCornerShape(25.dp)))
                Text("Welcome to Sharely", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold)
                Hint("Send photos, videos and files, fast and private.")
            }
            RowsCard(
                listOf<@Composable () -> Unit>(
                    { CardRow("People beside you", "On the same Wi-Fi, no internet and no size limit", start = { Badge(Icons.Phone, Tint.green, MaterialTheme.shapes.extraSmall, tint = Tint.greenInk) }) },
                    { CardRow("Friends far away", "They get it as soon as they are back online", start = { Badge(Icons.People, Tint.blue, MaterialTheme.shapes.extraSmall, tint = Tint.blueInk) }) },
                    { CardRow("Only for them", "Files are locked on your phone. Nobody else can open them, not even we", start = { Badge(Icons.Done, Tint.violet, MaterialTheme.shapes.extraSmall, tint = Tint.violetInk) }) },
                ),
            ) { it() }
        }
        Row(Modifier.padding(16.dp)) { BigButton("Get started", Icons.Next, SendBlue, Modifier.weight(1f), onClick = onContinue) }
    }
}
