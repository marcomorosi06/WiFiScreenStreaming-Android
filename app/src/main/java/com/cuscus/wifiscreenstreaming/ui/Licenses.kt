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

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/*
 * Module: ui/licences
 *
 * The licences of this application and of what it ships with, read from
 * the assets: nothing is fetched, the screen works without any network.
 * The same list is in THIRD_PARTY_NOTICES.md; a new library goes into both.
 */

/** One component and the licence text (an asset under licenses/) that covers it. */
private class Component(val name: String, val what: String, val licence: String, val file: String)

private val COMPONENTS = listOf(
    Component(
        "Read me first", "which text covers what, with versions (README.txt of the licences)",
        "the index of the licence texts", "README.txt"
    ),
    Component(
        "WiFi Screen Streaming", "this application, by Marco Morosi: its notice",
        "European Union Public Licence 1.2", "wifi-screen-streaming/NOTICE.txt"
    ),
    Component(
        "WiFi Screen Streaming", "this application, by Marco Morosi: the licence",
        "European Union Public Licence 1.2", "wifi-screen-streaming/LICENSE.txt"
    ),
    Component(
        "WFSS protocol library (wfss-core, wfss-wire, wfas3-sys)", "WFSS, WFSS-control and WFAS v3, by Marco Morosi, used unmodified",
        "MIT licence", "WFSS-MIT.txt"
    ),
    Component(
        "WFAS v3 primitives: HACL*, KaRaMeL headers, libcrux ML-KEM-768, fiat-crypto; zeroize; Unicode Character Database",
        "the cryptography of WFAS v3, erasing secrets, the classes of TEXT (their licence texts in the notices of the WFSS library)",
        "MIT, Apache License 2.0, BSD-1-Clause, Unicode License v3", "WFSS-THIRD-PARTY.txt"
    ),
    Component(
        "Rust standard library", "the runtime of the native part (the Rust project)",
        "Apache License 2.0 (dual-licensed MIT or Apache-2.0)", "Apache-2.0.txt"
    ),
    Component(
        "Jetpack Compose, Material 3, Material icons", "the interface (Google, the Android Open Source Project)",
        "Apache License 2.0", "Apache-2.0.txt"
    ),
    Component(
        "AndroidX Activity, Core, Lifecycle, SplashScreen, Graphics Shapes", "the application shell (Google, AOSP)",
        "Apache License 2.0", "Apache-2.0.txt"
    ),
    Component(
        "AndroidX CameraX (camera2, lifecycle, view), Lifecycle Runtime Compose", "the camera of the scanner of a pairing code (Google, AOSP)",
        "Apache License 2.0", "Apache-2.0.txt"
    ),
    Component(
        "ZXing core", "drawing and reading the QR code of a pairing (the ZXing authors)",
        "Apache License 2.0", "zxing/LICENSE.txt"
    ),
    Component(
        "Kotlin standard library", "the language runtime (JetBrains)",
        "Apache License 2.0", "kotlin/LICENSE.txt"
    ),
    Component(
        "Kotlin standard library: its NOTICE", "the notices the Apache License asks to keep with it",
        "Apache License 2.0", "kotlin/NOTICE.txt"
    ),
    Component(
        "kotlinx.coroutines", "the coroutines of the app (JetBrains)",
        "Apache License 2.0", "kotlinx-coroutines/LICENSE.txt"
    )
)

/** The list of components; one of them opens its licence text. */
@Composable
fun LicensesDialog(onClose: () -> Unit) {
    var open by remember { mutableStateOf<Component?>(null) }
    val shown = open
    if (shown != null) {
        LicenceText(shown, onBack = { open = null })
        return
    }
    AlertDialog(
        onDismissRequest = onClose,
        confirmButton = { TextButton(onClick = onClose) { Text("Close") } },
        title = { Text("Open-source licences") },
        text = {
            Column(
                modifier = Modifier.heightIn(max = 480.dp).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Text(
                    "This application and the libraries it is built with. Tap one to read its licence.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                for (c in COMPONENTS) {
                    Surface(
                        shape = RoundedCornerShape(16.dp),
                        color = MaterialTheme.colorScheme.surfaceContainerHigh,
                        modifier = Modifier.fillMaxWidth().clickable { open = c }
                    ) {
                        Column(Modifier.padding(12.dp)) {
                            Text(c.name, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            Text(c.what, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text(c.licence, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                        }
                    }
                }
            }
        }
    )
}

@Composable
private fun LicenceText(component: Component, onBack: () -> Unit) {
    val context = LocalContext.current
    val text = remember(component.file) {
        runCatching {
            context.assets.open("licenses/${component.file}").use { it.readBytes().toString(Charsets.UTF_8) }
        }.getOrElse { "The licence text is missing from this build: ${component.licence}." }
    }
    AlertDialog(
        onDismissRequest = onBack,
        confirmButton = { TextButton(onClick = onBack) { Text("Back") } },
        title = { Text(component.licence) },
        text = {
            Column(Modifier.heightIn(max = 520.dp).verticalScroll(rememberScrollState())) {
                Text(component.name, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                Text(
                    text,
                    style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace, fontSize = 11.sp),
                    modifier = Modifier.padding(top = 8.dp)
                )
            }
        }
    )
}
