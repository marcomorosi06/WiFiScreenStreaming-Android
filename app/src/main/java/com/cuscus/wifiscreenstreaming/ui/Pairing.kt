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
import kotlinx.coroutines.delay

/*
 * Module: ui/pairing (Android)
 *
 * The questions asked while connecting: the PIN of a first pairing, the
 * code to compare, and (in other files) the questions of sharing and the
 * refusal. They all share one dialog: the shape of the state on top, which
 * grows out of a circle when the dialog opens; a title that says what is
 * being decided; and buttons where No never needs to wait and yes does.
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

/** The PIN of a first pairing: eight boxes, two groups, a tick for every digit. */
@Composable
fun PinDialog(ask: PinAsk, onClosed: () -> Unit) {
    var pin by remember { mutableStateOf("") }
    val touch = rememberAppHaptics()
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        delay(150)
        runCatching { focus.requestFocus() }
    }

    AskDialog(
        status = Statuses.Pairing,
        title = "First handshake",
        detail = "On the other device press \"Pair a device\". It shows eight digits: type them here.",
        onDismiss = {
            ask.finish(null)
            onClosed()
        }
    ) {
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

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            BigButton(
                text = "Not now",
                icon = Icons.Rounded.Close,
                container = MaterialTheme.colorScheme.secondaryContainer,
                content = MaterialTheme.colorScheme.onSecondaryContainer,
                onClick = {
                    touch.tap()
                    ask.finish(null)
                    onClosed()
                },
                modifier = Modifier.weight(1f)
            )
            BigButton(
                text = "Continue",
                icon = Icons.Rounded.Check,
                enabled = pin.length == PIN_LENGTH,
                onClick = {
                    touch.confirm()
                    ask.finish(pin)
                    onClosed()
                },
                modifier = Modifier.weight(1f)
            )
        }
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

/** The code to compare after the PIN. "They match" waits a moment, as every yes does. */
@Composable
fun SasDialog(ask: SasAsk, onClosed: () -> Unit) {
    val touch = rememberAppHaptics()
    val violet = toneOf(Hue.Violet)

    AskDialog(
        status = Statuses.Pairing,
        title = "Same number?",
        detail = "The other device is showing a code too. If the two differ, someone is sitting in the middle: refuse.",
        onDismiss = {
            ask.finish(false)
            onClosed()
        }
    ) {
        CodeTiles(ask.code, 3, violet.accent, violet.container, Modifier.fillMaxWidth(), tile = 40.dp)
        AnswerRow(
            key = ask,
            no = "They differ",
            yes = "They match",
            onNo = {
                touch.reject()
                ask.finish(false)
                onClosed()
            },
            onYes = {
                touch.success()
                ask.finish(true)
                onClosed()
            }
        )
    }
}
