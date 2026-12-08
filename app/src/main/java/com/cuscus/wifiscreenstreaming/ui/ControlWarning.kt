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
 * Said every time remote control is turned on, here and on the desktop:
 * what a grant allows, how it is given and ended, and that WFSS-control is
 * experimental (no desktop has been proved for it yet, section 38 of the
 * specification). Cancel comes first and is always ready; Continue waits a
 * moment, as every yes does.
 */

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
private val Experimental = Status("control-warning", "EXPERIMENTAL", MaterialShapes.Burst, Icons.Rounded.Warning, Hue.Amber, Motif.Still)

@Composable
fun ControlWarningDialog(onCancel: () -> Unit, onContinue: () -> Unit) {
    val touch = rememberAppHaptics()
    AskDialog(
        status = Experimental,
        title = "Remote control",
        detail = "For the duration of a grant, the device that controls can do everything you can do on the controlled computer, " +
            "and what it does can remain after it ends (files, keys, settings).",
        onDismiss = onCancel
    ) {
        Text(
            "Every grant needs a yes on the controlled device, with a code shown on the device that asks, unless the person there chose " +
                "control without confirmation for this device. A grant ends after 30 minutes, or after the limit chosen there. " +
                "Locking the screen or Stop and revoke ends it at once.",
            style = MaterialTheme.typography.bodyMedium
        )
        Text(
            "WFSS-control is experimental: no desktop has been proved for it yet (section 38 of the specification).",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.error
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
