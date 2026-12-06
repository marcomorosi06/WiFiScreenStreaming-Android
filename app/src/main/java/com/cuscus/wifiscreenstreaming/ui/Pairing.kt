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

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.graphics.shapes.Morph
import androidx.compose.material.icons.rounded.Pin
import androidx.compose.material.icons.rounded.QrCode
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.TextButton
import androidx.compose.ui.text.input.KeyboardCapitalization
import com.cuscus.wifiscreenstreaming.Asked
import com.cuscus.wifiscreenstreaming.ClientPairing
import com.cuscus.wifiscreenstreaming.PairWindow
import com.cuscus.wifiscreenstreaming.core.Wfss
import com.cuscus.wifiscreenstreaming.core.WfssBeacon
import com.cuscus.wifiscreenstreaming.core.WfssPair
import kotlinx.coroutines.delay

/*
 * Module: ui/pairing (Android)
 *
 * The questions and the steps of WFAS v3 and WFSS that the person sees:
 *  - on the sharing side (T): the question of the host, for a paired
 *    device that asks to watch, a guest, or a pairing, with the texts of
 *    section 40.3; the code or the PIN of the pairing window;
 *  - on the watching side (R): typing the code of the other device, or
 *    picking it among the devices near by that show a PIN and typing its
 *    eight digits, then comparing the six digits both screens show;
 *  - a pair removed on the other device.
 * They all share one dialog: the shape of the state on top, which grows
 * out of a circle when the dialog opens; a title that says what is being
 * decided; and buttons where No is first and never waits, and yes works
 * only after 1 s (section 40.1).
 */

/** The dialog every question uses. The body is laid out in a column. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun AskDialog(
    status: Status,
    title: String,
    detail: String,
    onDismiss: () -> Unit,
    body: @Composable ColumnScope.() -> Unit
) {
    val tone = toneOf(status.hue)
    val open = remember { Animatable(0f) }
    val grow = remember { Animatable(0f) }
    val openSpring = Motion.defaultSpatial<Float>()
    val growSpring = Motion.slowSpatial<Float>()
    LaunchedEffect(Unit) { open.animateTo(1f, openSpring) }
    LaunchedEffect(Unit) {
        delay(60)
        grow.animateTo(1f, growSpring)
    }
    val morph = remember(status.key) { Morph(MaterialShapes.Circle, status.shape) }

    Dialog(onDismissRequest = onDismiss) {
        Surface(
            shape = RoundedCornerShape(36.dp),
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            tonalElevation = 6.dp,
            modifier = Modifier.graphicsLayer {
                val v = open.value
                scaleX = 0.9f + 0.1f * v
                scaleY = 0.9f + 0.1f * v
                alpha = v.coerceIn(0f, 1f)
            }
        ) {
            Column(
                modifier = Modifier
                    .verticalScroll(rememberScrollState())
                    .padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                Box(contentAlignment = Alignment.Center, modifier = Modifier.size(84.dp)) {
                    Box(
                        modifier = Modifier
                            .size(80.dp)
                            .graphicsLayer {
                                rotationZ = 120f * grow.value
                                scaleX = 0.7f + 0.3f * grow.value
                                scaleY = 0.7f + 0.3f * grow.value
                            }
                            .background(tone.container, MorphShape(morph, grow.value.coerceIn(0f, 1f)))
                    )
                    Icon(status.icon, contentDescription = null, tint = tone.onContainer, modifier = Modifier.size(34.dp))
                }
                Text(
                    text = title,
                    style = MaterialTheme.typography.headlineSmall,
                    fontWeight = FontWeight.SemiBold,
                    textAlign = TextAlign.Center
                )
                Text(
                    text = detail,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center
                )
                body()
            }
        }
    }
}

/** The question of the host on this device as T (section 40.3). Each answer goes to the question it was shown for. */
@Composable
fun QuestionDialog(asked: Asked, onAnswer: (Boolean) -> Unit) {
    val touch = rememberAppHaptics()
    val q = asked.q
    val amber = toneOf(Hue.Amber)
    val violet = toneOf(Hue.Violet)
    val name = q.name.ifEmpty { "(no name)" }
    when (q.kind) {
        Wfss.Q_SCREEN -> AskDialog(
            status = Statuses.SendAsked,
            title = "Watch this screen?",
            detail = "$name (code of the pair ${q.code}) wants to watch this screen" +
                (if (q.audio) " and hear the audio of this device" else "") + ".",
            onDismiss = { touch.reject(); onAnswer(false) }
        ) {
            CodeTiles(q.code, 4, amber.accent, amber.container, Modifier.fillMaxWidth(), tile = 30.dp)
            Text(
                "The code of the pair is the same on both devices: look at Paired devices on the other one.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            AnswerRow(
                key = q.id,
                no = "No",
                yes = "Yes",
                onNo = { touch.reject(); onAnswer(false) },
                onYes = { touch.confirm(); onAnswer(true) }
            )
        }
        Wfss.Q_GUEST -> AskDialog(
            status = Statuses.SendAsked,
            title = "A guest asks to watch",
            detail = "$name, declared, not verified, from ${q.address} will be able to watch this screen" +
                (if (q.audio) " and hear the audio of this device" else "") + " for one session.",
            onDismiss = { touch.reject(); onAnswer(false) }
        ) {
            AnswerRow(
                key = q.id,
                no = "No",
                yes = "Yes",
                onNo = { touch.reject(); onAnswer(false) },
                onYes = { touch.confirm(); onAnswer(true) }
            )
        }
        else -> AskDialog(
            status = Statuses.SendPairing,
            title = "Pair with this device?",
            detail = "$name, declared, not verified, from ${q.address}.",
            onDismiss = { touch.reject(); onAnswer(false) }
        ) {
            if (q.code.isNotEmpty()) {
                CodeTiles(q.code, 3, violet.accent, violet.container, Modifier.fillMaxWidth(), tile = 40.dp)
                Text(
                    "The other device must show exactly the same digits: if not, say No.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            } else {
                Text(
                    "It used the code of this window (scanned or typed): there are no digits to compare. Say Pair if it is the device you expect.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            Text(
                "A paired device may then ask to watch this screen; you decide for each one what it may do (Settings, Paired devices).",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            AnswerRow(
                key = q.id,
                no = "No",
                yes = "Pair",
                onNo = { touch.reject(); onAnswer(false) },
                onYes = { touch.success(); onAnswer(true) }
            )
        }
    }
}

/** The pairing window of this device: the code or the PIN, and how long it stays open. */
@Composable
fun WindowContent(window: PairWindow, tone: Tone) {
    if (window.pin) {
        Overline("Type this PIN on the other device", color = tone.onContainer)
        CodeTiles(window.text, 4, tone.accent, tone.container, Modifier.fillMaxWidth())
        Text(
            "On the other device: Watch > With a PIN on a PC, Receive > With a PIN on a phone. Pick this device there and " +
                "type these eight digits; then both screens show six digits, which must be the same.",
            style = MaterialTheme.typography.bodySmall,
            color = tone.onContainer.copy(alpha = 0.85f)
        )
    } else {
        Overline("Scan this code with the other device", color = tone.onContainer)
        if (window.qr.isNotEmpty()) {
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                QrImage(window.qr, Modifier.fillMaxWidth(0.72f))
            }
        }
        Text(
            "On a phone: Receive > With a code > Scan. On a PC, or without a camera, type it:",
            style = MaterialTheme.typography.bodySmall,
            color = tone.onContainer.copy(alpha = 0.85f)
        )
        Text(
            window.text,
            style = MaterialTheme.typography.titleMedium,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.SemiBold,
            color = tone.onContainer
        )
    }
    Text(
        "Open for one pairing. While it is open no viewer gets a new picture, and this screen is hidden from screenshots.",
        style = MaterialTheme.typography.bodySmall,
        color = tone.onContainer.copy(alpha = 0.85f)
    )
}

/** Pairing by typing the code the other device shows (52 characters, or the text of its QR). */
@Composable
fun CodeEntryDialog(onPair: (String, Boolean) -> Unit, onClose: () -> Unit) {
    var code by remember { mutableStateOf("") }
    var guest by remember { mutableStateOf(false) }
    var scanning by remember { mutableStateOf(false) }
    val touch = rememberAppHaptics()
    val letters = code.count { it.isLetterOrDigit() }
    if (scanning) {
        // The text of the QR goes to pairing as it is: the host checks it like a typed code.
        QrScanner(
            onCode = { text ->
                scanning = false
                onPair(text, guest)
            },
            onClose = { scanning = false }
        )
    }
    AskDialog(
        status = Statuses.Pairing,
        title = "Pair with a code",
        detail = "On the other device, while it shares: Show a code. Scan it with the camera, or type its 52 characters; dashes and spaces do not matter.",
        onDismiss = onClose
    ) {
        BigButton(
            text = "Scan the code",
            icon = Icons.Rounded.QrCodeScanner,
            onClick = { touch.tap(); scanning = true },
            modifier = Modifier.fillMaxWidth()
        )
        OutlinedTextField(
            value = code,
            onValueChange = { text -> code = text.uppercase().filter { c -> c.isLetterOrDigit() || c == '-' || c == ' ' || c == ':' }.take(80) },
            label = { Text("Code") },
            singleLine = false,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters, autoCorrectEnabled = false, keyboardType = KeyboardType.Password),
            textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace),
            modifier = Modifier.fillMaxWidth()
        )
        GuestRow(guest) { guest = it }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            BigButton(
                text = "Cancel",
                icon = Icons.Rounded.Close,
                container = MaterialTheme.colorScheme.secondaryContainer,
                content = MaterialTheme.colorScheme.onSecondaryContainer,
                onClick = { touch.tap(); onClose() },
                modifier = Modifier.weight(1f)
            )
            BigButton(
                text = "Pair",
                icon = Icons.Rounded.QrCode,
                enabled = letters >= 52,
                onClick = { touch.confirm(); onPair(code, guest) },
                modifier = Modifier.weight(1f)
            )
        }
    }
}

/** Pairing with a PIN: the devices near by that show one (names declared, not verified), and the eight digits. */
@Composable
fun PinEntryDialog(beacons: List<WfssBeacon>, onPair: (WfssBeacon, String, Boolean) -> Unit, onClose: () -> Unit) {
    var chosen by remember { mutableStateOf<WfssBeacon?>(null) }
    var pin by remember { mutableStateOf("") }
    var guest by remember { mutableStateOf(false) }
    val touch = rememberAppHaptics()
    val focus = remember { FocusRequester() }
    AskDialog(
        status = Statuses.Pairing,
        title = "Pair with a PIN",
        detail = "On the other device, while it shares: Show a PIN. Pick it here, type its eight digits, then compare the six digits both screens show.",
        onDismiss = onClose
    ) {
        if (beacons.isEmpty()) {
            Text(
                "Looking for devices that show a PIN on this network...",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
        for (b in beacons) {
            val picked = chosen?.nonce?.contentEquals(b.nonce) == true
            Surface(
                onClick = { touch.tap(); chosen = b; runCatching { focus.requestFocus() } },
                shape = RoundedCornerShape(18.dp),
                color = if (picked) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainerHighest,
                modifier = Modifier.fillMaxWidth()
            ) {
                Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp)) {
                    Text(b.name.ifEmpty { "(no name)" }, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        b.address + (if (b.used != 0) "  (already used)" else "") + "  declared, not verified",
                        style = MaterialTheme.typography.bodySmall,
                        fontFamily = FontFamily.Monospace,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
        }
        BasicTextField(
            value = pin,
            onValueChange = { text ->
                val next = text.filter { it.isDigit() }.take(PIN_LENGTH)
                if (next.length > pin.length) {
                    if (next.length == PIN_LENGTH) touch.confirm() else touch.tick()
                } else if (next.length < pin.length) {
                    touch.tap()
                }
                pin = next
            },
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
            textStyle = TextStyle(color = Color.Transparent),
            cursorBrush = SolidColor(Color.Transparent),
            modifier = Modifier
                .fillMaxWidth()
                .focusRequester(focus),
            decorationBox = { field ->
                Box(contentAlignment = Alignment.Center) {
                    // The real field stays underneath, invisible: it owns the keyboard and the cursor.
                    Box(Modifier.size(1.dp)) { field() }
                    PinBoxes(pin)
                }
            }
        )
        GuestRow(guest) { guest = it }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            BigButton(
                text = "Cancel",
                icon = Icons.Rounded.Close,
                container = MaterialTheme.colorScheme.secondaryContainer,
                content = MaterialTheme.colorScheme.onSecondaryContainer,
                onClick = { touch.tap(); onClose() },
                modifier = Modifier.weight(1f)
            )
            BigButton(
                text = "Pair",
                icon = Icons.Rounded.Pin,
                enabled = chosen != null && pin.length == PIN_LENGTH,
                onClick = { chosen?.let { touch.confirm(); onPair(it, pin, guest) } },
                modifier = Modifier.weight(1f)
            )
        }
    }
}

@Composable
private fun GuestRow(guest: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text("As a guest", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            Text(
                "Only for one session; nothing is written on either device.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
        Switch(checked = guest, onCheckedChange = onChange)
    }
}

/** A pairing of this device in progress: waiting, the six digits to compare, or why it failed. */
@Composable
fun ClientPairingDialog(pairing: ClientPairing, onSame: (Boolean) -> Unit, onClose: () -> Unit) {
    val touch = rememberAppHaptics()
    val violet = toneOf(Hue.Violet)
    when (pairing.stage) {
        "compare" -> AskDialog(
            status = Statuses.Pairing,
            title = "Same six digits on the other device?",
            detail = "Say yes only if the other device shows exactly these digits. If they differ, someone is sitting in the middle.",
            onDismiss = { touch.reject(); onSame(false) }
        ) {
            CodeTiles("%06d".format(pairing.code ?: 0), 3, violet.accent, violet.container, Modifier.fillMaxWidth(), tile = 40.dp)
            AnswerRow(
                key = pairing,
                no = "They are different",
                yes = "They are the same",
                onNo = { touch.reject(); onSame(false) },
                onYes = { touch.success(); onSame(true) }
            )
        }
        "failed" -> AskDialog(
            status = Statuses.Failed,
            title = "Not paired",
            detail = pairing.failed ?: "the pairing did not complete",
            onDismiss = onClose
        ) {
            TextButton(onClick = { touch.tap(); onClose() }) { Text("Close") }
        }
        else -> AskDialog(
            status = Statuses.Pairing,
            title = if (pairing.stage == "waiting") "Waiting for the other device" else "Pairing",
            detail = if (pairing.stage == "waiting") {
                "The pairing starts when the window of the other device is found on this network."
            } else if (pairing.pin) {
                "The other device asks its person; then both screens show six digits."
            } else {
                "Say yes on the other device, and you are done. With a code there are no digits to compare: the code itself proves it is that device."
            },
            onDismiss = {}
        ) {
            TextButton(onClick = { touch.tap(); onClose() }) { Text("Cancel") }
        }
    }
}

/** A pair removed on the other device: remove it here too? */
@Composable
fun ForgetDialog(pair: WfssPair?, onAnswer: (Boolean) -> Unit) {
    val touch = rememberAppHaptics()
    AskDialog(
        status = Statuses.Ended,
        title = "Removed on the other device",
        detail = "${pair?.name?.ifEmpty { null } ?: "A device"} removed its pair with this device. Remove it here too?",
        onDismiss = { onAnswer(false) }
    ) {
        AnswerRow(
            key = "forget-${pair?.id}",
            no = "Keep it",
            yes = "Remove",
            onNo = { touch.tap(); onAnswer(false) },
            onYes = { touch.reject(); onAnswer(true) }
        )
    }
}

private const val PIN_LENGTH = 8

@Composable
private fun PinBoxes(pin: String) {
    Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        for (group in 0 until 2) {
            Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                for (slot in 0 until 4) {
                    val index = group * 4 + slot
                    PinBox(pin.getOrNull(index), current = index == pin.length)
                }
            }
        }
    }
}

@Composable
private fun PinBox(digit: Char?, current: Boolean) {
    val scheme = MaterialTheme.colorScheme
    val filled = digit != null
    val pop by animateFloatAsState(if (filled) 1f else 0f, Motion.fastSpatial(), label = "pinPop")
    val lift by animateFloatAsState(if (current) 1f else 0f, Motion.fastSpatial(), label = "pinLift")
    val back by animateColorAsState(if (filled) scheme.primaryContainer else scheme.surfaceContainerHighest, Motion.fastEffects(), label = "pinBack")
    val edge by animateColorAsState(if (current) scheme.primary else scheme.surfaceContainerHighest, Motion.fastEffects(), label = "pinEdge")
    Box(
        modifier = Modifier
            .width(30.dp)
            .height(44.dp)
            .graphicsLayer {
                translationY = -4f * lift
                val s = 1f + 0.08f * lift
                scaleX = s
                scaleY = s
            }
            .background(back, RoundedCornerShape(10.dp))
            .border(2.dp, edge, RoundedCornerShape(10.dp)),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = digit?.toString() ?: "",
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = 22.sp,
            color = scheme.onPrimaryContainer,
            modifier = Modifier.graphicsLayer {
                scaleX = 0.4f + 0.6f * pop
                scaleY = 0.4f + 0.6f * pop
                alpha = pop.coerceIn(0f, 1f)
            }
        )
    }
}
