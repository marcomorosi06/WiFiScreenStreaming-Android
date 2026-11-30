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

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Warning
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable

/*
 * Module: ui/control-warning (Android)
 *
 * Said every time remote control is turned on: it is experimental, it has
 * not been through a security audit, it is there for convenience, and it
 * should not be used on a public network or one not fully trusted. KDE
 * Connect is suggested for sending commands. Cancel comes first and is
 * always ready; Continue waits a moment, as every yes does.
 */

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
private val Experimental = Status("control-warning", "EXPERIMENTAL", MaterialShapes.Burst, Icons.Rounded.Warning, Hue.Amber, Motif.Still)

@Composable
fun ControlWarningDialog(onCancel: () -> Unit, onContinue: () -> Unit) {
    val touch = rememberAppHaptics()
    AskDialog(
        status = Experimental,
        title = "Remote control is experimental",
        detail = "Touch, mouse and keyboard over the network have not been through a security audit: they are here for convenience.",
        onDismiss = onCancel
    ) {
        Text(
            "Do not use them on a public network, or on a local network you do not trust completely.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.error
        )
        Text(
            "To send commands to another device, KDE Connect is the better choice.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        AnswerRow(
            key = "control-warning",
            no = "Cancel",
            yes = "Continue",
            onNo = { touch.tap(); onCancel() },
            onYes = { touch.confirm(); onContinue() }
        )
    }
}
