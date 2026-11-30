/*
 * Copyright (c) 2026 Marco Morosi
 *
 * Licensed under the EUPL, Version 1.2 or - as soon they will be approved by
 * the European Commission - subsequent versions of the EUPL (the "Licence");
 * You may not use this work except in compliance with the Licence.
 * You may obtain a copy of the Licence at:
 *
 * https://joinup.ec.europa.eu/software/page/eupl
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the Licence is distributed on an "AS IS" basis,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the Licence for the specific language governing permissions and
 * limitations under the Licence.
 */
package com.cuscus.wifiscreenstreaming.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Spacer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Fingerprint
import androidx.compose.material.icons.rounded.Key
import androidx.compose.material.icons.rounded.Warning
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

/*
 * Module: ui/refusal (Android)
 *
 * A transmitter that did not prove to be a paired one. Nothing was opened:
 * the person decides what happens next. Pairing with the PIN is the large
 * button; watching it unverified is a small, deliberate step, and takes a
 * second confirmation when the answer looks like someone impersonating a
 * paired transmitter.
 */

/** A connection that was not opened. */
class ViewRefusal(
    val machine: Machine,
    val why: String,
    /** The identity that answered, when it sent one. */
    val fingerprint: String?,
    /** Looks like someone answering in place of a paired transmitter. */
    val suspicious: Boolean
)

@Composable
fun RefusalDialog(refusal: ViewRefusal, onClose: () -> Unit, onPair: () -> Unit, onWatch: () -> Unit) {
    var sure by remember(refusal) { mutableStateOf(false) }
    val touch = rememberAppHaptics()
    AskDialog(
        status = if (refusal.suspicious) Statuses.Failed else Statuses.Refused,
        title = if (refusal.suspicious) "This may not be the device you think" else "Not a paired transmitter",
        detail = refusal.why,
        onDismiss = onClose
    ) {
        if (refusal.suspicious) {
            Panel(color = MaterialTheme.colorScheme.errorContainer, corner = 20.dp) {
                Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Rounded.Warning, contentDescription = null, tint = MaterialTheme.colorScheme.onErrorContainer)
                    Spacer(Modifier.width(10.dp))
                    Text(
                        "${refusal.machine.host} answered with an identity this device does not know, under the name of a " +
                            "paired transmitter. Someone on this network may be answering in its place. Do not type passwords in what it shows.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onErrorContainer
                    )
                }
            }
        }
        refusal.fingerprint?.let { print ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Rounded.Fingerprint, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text(print, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
            }
        }
        Text(
            "To be sure: pair with the PIN shown on the transmitter and compare the code on both screens.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center
        )
        BigButton(
            text = "Pair with PIN",
            icon = Icons.Rounded.Key,
            onClick = {
                touch.confirm()
                onPair()
            }
        )
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(2.dp)) {
            TextButton(onClick = { touch.tap(); onClose() }) {
                Icon(Icons.Rounded.Close, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text("Close")
            }
            if (!refusal.suspicious || sure) {
                TextButton(onClick = { touch.reject(); onWatch() }) {
                    Text(if (refusal.suspicious) "Yes, watch unverified" else "Watch unverified", color = MaterialTheme.colorScheme.error)
                }
            }
            AnimatedVisibility(visible = refusal.suspicious && !sure) {
                TextButton(onClick = { touch.tap(); sure = true }) {
                    Text("Watch anyway...", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}
