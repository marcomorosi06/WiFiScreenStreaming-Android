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
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Mouse
import androidx.compose.material.icons.rounded.VerifiedUser
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.Pin
import androidx.compose.material.icons.rounded.QrCode
import androidx.compose.material.icons.rounded.Warning
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.Timer
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.ui.graphics.Color
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

import com.cuscus.wifiscreenstreaming.core.WfssPair
/*
 * Module: ui/receive (Android)
 *
 * The receiving half of the home screen: how to watch (sound, control),
 * the paired devices, and the two ways to pair with one more: type the
 * code it shows, or pick it among the devices near by that show a PIN
 * (WFAS v3 13.1). A paired device is found by the probes of WFAS v3,
 * which only the two devices of the pair can make: nothing is announced,
 * and nothing is listed that this device has not paired with.
 */

@Composable
fun ReceivePane(state: HomeState, actions: HomeActions) {
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        ConnectingCard(state, actions.stopWatching)
        WatchOptions(state, actions)

        if (state.pairs.isNotEmpty()) {
            SectionTitle("Paired devices", "${state.pairs.size}")
            state.pairs.forEachIndexed { index, pair ->
                key("pair-${pair.id}") {
                    PairCard(
                        pair = pair,
                        live = state.current?.id == pair.id && state.phase == Phase.Live,
                        busy = state.watching,
                        enabled = state.protocolReady,
                        index = index,
                        onWatch = { actions.watch(pair) }
                    )
                }
            }
        } else {
            Nothing()
        }

        PairWays(state, actions)
    }
}

/**
 * While a session is being opened (looking for the device, or waiting for
 * its yes): who, what is happening, and Stop, so that nobody has to wait
 * for the attempt to give up by itself.
 */
@OptIn(androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ConnectingCard(state: HomeState, onStop: () -> Unit) {
    val touch = rememberAppHaptics()
    val name = state.current?.name?.ifEmpty { null } ?: "the other device"
    val scheme = MaterialTheme.colorScheme
    AnimatedVisibility(
        visible = state.busy,
        enter = expandVertically(Motion.defaultSpatial()) + androidx.compose.animation.fadeIn(Motion.defaultEffects()),
        exit = androidx.compose.animation.shrinkVertically(Motion.defaultSpatial()) + androidx.compose.animation.fadeOut(Motion.fastEffects())
    ) {
        Panel(color = scheme.tertiaryContainer) {
            androidx.compose.foundation.layout.Row(
                androidx.compose.ui.Modifier.padding(16.dp),
                verticalAlignment = androidx.compose.ui.Alignment.CenterVertically
            ) {
                androidx.compose.material3.LoadingIndicator(
                    modifier = androidx.compose.ui.Modifier.size(44.dp),
                    color = scheme.onTertiaryContainer
                )
                androidx.compose.foundation.layout.Spacer(androidx.compose.ui.Modifier.width(14.dp))
                Column(androidx.compose.ui.Modifier.weight(1f)) {
                    Text(
                        if (state.phase == Phase.Linking) "Waiting for a yes on $name" else "Connecting to $name",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
                        color = scheme.onTertiaryContainer
                    )
                    // The question on the other device shows the code of the pair:
                    // the same code here tells the person there which device asks.
                    val code = state.current?.code.orEmpty()
                    if (state.phase == Phase.Linking && code.isNotEmpty()) {
                        Text("It must show this code:", style = MaterialTheme.typography.bodySmall, color = scheme.onTertiaryContainer.copy(alpha = 0.8f))
                        Text(
                            code,
                            style = MaterialTheme.typography.headlineSmall,
                            fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                            fontWeight = androidx.compose.ui.text.font.FontWeight.Bold,
                            color = scheme.onTertiaryContainer
                        )
                    } else if (state.note.isNotBlank()) {
                        Text(state.note.replaceFirstChar { it.uppercase() }, style = MaterialTheme.typography.bodySmall, color = scheme.onTertiaryContainer.copy(alpha = 0.8f))
                    }
                }
                androidx.compose.foundation.layout.Spacer(androidx.compose.ui.Modifier.width(10.dp))
                androidx.compose.material3.Surface(
                    onClick = { touch.reject(); onStop() },
                    shape = androidx.compose.foundation.shape.CircleShape,
                    color = scheme.tertiary,
                    contentColor = scheme.onTertiary
                ) {
                    androidx.compose.foundation.layout.Row(
                        androidx.compose.ui.Modifier.padding(horizontal = 16.dp, vertical = 10.dp),
                        verticalAlignment = androidx.compose.ui.Alignment.CenterVertically
                    ) {
                        Icon(Icons.Rounded.Close, contentDescription = null, modifier = androidx.compose.ui.Modifier.size(18.dp))
                        androidx.compose.foundation.layout.Spacer(androidx.compose.ui.Modifier.width(6.dp))
                        Text("Stop", style = MaterialTheme.typography.labelLarge)
                    }
                }
            }
        }
    }
}

/** Sound and control: how the next session is asked for. */
@Composable
private fun WatchOptions(state: HomeState, actions: HomeActions) {
    var warning by remember { mutableStateOf(false) }
    if (warning) {
        ControlWarningDialog(
            onCancel = { warning = false },
            onContinue = {
                warning = false
                actions.wantsInput(true)
            }
        )
    }
    Panel {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Overline("How to watch", Modifier.padding(start = 4.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                ToggleTile(
                    icon = Icons.Rounded.GraphicEq,
                    title = "Sound",
                    detail = if (state.sound) "Encrypted like the picture" else "Picture only",
                    checked = state.sound,
                    onChange = { actions.setting("sound", it) },
                    modifier = Modifier.weight(1f)
                )
                ToggleTile(
                    icon = Icons.Rounded.Mouse,
                    title = "Control",
                    detail = if (state.wantsInput) "May be asked; the other side types a code" else "Only watch",
                    checked = state.wantsInput,
                    // Turning control on waits for the warning; turning it off does not.
                    onChange = { on -> if (on) warning = true else actions.wantsInput(false) },
                    modifier = Modifier.weight(1f)
                )
            }
            AnimatedVisibility(
                visible = state.wantsInput,
                enter = expandVertically(Motion.defaultSpatial()) + fadeIn(),
                exit = shrinkVertically(Motion.defaultSpatial()) + fadeOut()
            ) {
                Text(
                    text = "The session opens with control possible; ask for it with the mouse button of the bar while watching. " +
                        "WFSS never asks you for a password inside the remote screen.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 6.dp)
                )
            }
            SoundDelay(state, actions)
        }
    }
}

/** The sound kept ready before the speakers: folded away, one line while closed. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SoundDelay(state: HomeState, actions: HomeActions) {
    val touch = rememberAppHaptics()
    var shown by remember { mutableStateOf(false) }
    Column {
        Surface(
            onClick = { touch.tap(); shown = !shown },
            shape = RoundedCornerShape(16.dp),
            color = Color.Transparent,
            modifier = Modifier.fillMaxWidth()
        ) {
            Row(Modifier.padding(horizontal = 6.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Rounded.Timer, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(10.dp))
                Text(
                    "Sound delay",
                    style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.weight(1f)
                )
                Text(
                    "${state.soundDelay} ms",
                    style = MaterialTheme.typography.labelLarge,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                Spacer(Modifier.width(4.dp))
                Icon(
                    if (shown) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                    contentDescription = if (shown) "Fold" else "Unfold",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
        }
        AnimatedVisibility(
            visible = shown,
            enter = expandVertically(Motion.defaultSpatial()) + fadeIn(),
            exit = shrinkVertically(Motion.defaultSpatial()) + fadeOut()
        ) {
            Column(Modifier.padding(horizontal = 6.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    SOUND_DELAYS.forEachIndexed { index, ms ->
                        SegmentedButton(
                            selected = state.soundDelay == ms,
                            onClick = { touch.tap(); actions.setting("soundDelay", ms) },
                            shape = SegmentedButtonDefaults.itemShape(index = index, count = SOUND_DELAYS.size)
                        ) {
                            Text("$ms", maxLines = 1)
                        }
                    }
                }
                Text(
                    "Milliseconds of sound kept ready before the speakers of this device. Less: the sound follows the " +
                        "picture more closely, but a busy Wi-Fi makes gaps. Every device watching plays the sound at the same " +
                        "moment; give them the same delay. From the next time you watch.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
        }
    }
}

/** The two ways of pairing with one more device. */
@Composable
private fun PairWays(state: HomeState, actions: HomeActions) {
    val touch = rememberAppHaptics()
    Panel {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Overline("Pair with a device", Modifier.padding(start = 4.dp))
            Text(
                "On the other device: start sharing, then Show a code or Show a PIN.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 4.dp)
            )
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                BigButton(
                    text = "With a code",
                    icon = Icons.Rounded.QrCode,
                    container = MaterialTheme.colorScheme.secondaryContainer,
                    content = MaterialTheme.colorScheme.onSecondaryContainer,
                    enabled = state.protocolReady && state.clientPairing == null,
                    onClick = { touch.confirm(); actions.pairWay(PairWay.Code) },
                    modifier = Modifier.weight(1f)
                )
                BigButton(
                    text = "With a PIN",
                    icon = Icons.Rounded.Pin,
                    container = MaterialTheme.colorScheme.secondaryContainer,
                    content = MaterialTheme.colorScheme.onSecondaryContainer,
                    enabled = state.protocolReady && state.clientPairing == null,
                    onClick = { touch.confirm(); actions.pairWay(PairWay.Pin) },
                    modifier = Modifier.weight(1f)
                )
            }
            state.protocolError?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(horizontal = 4.dp))
            }
        }
    }
}

@Composable
private fun PairCard(
    pair: WfssPair,
    live: Boolean,
    busy: Boolean,
    enabled: Boolean,
    index: Int,
    onWatch: () -> Unit
) {
    // Cards come in one after the other, from below.
    val entrance = remember { Animatable(0f) }
    val arrive = Motion.defaultSpatial<Float>()
    LaunchedEffect(pair.id) {
        delay(40L * index.coerceAtMost(8))
        entrance.animateTo(1f, arrive)
    }
    val blocked = pair.suspect || pair.blockedAsWatcher
    val touch = remember { MutableInteractionSource() }
    val pressed by touch.collectIsPressedAsState()
    val feel = rememberAppHaptics()
    LaunchedEffect(pressed) { if (pressed) feel.press() }
    val squeeze by rememberPressScale(touch, 0.96f)
    val corner by animateFloatAsState(if (pressed) 40f else 28f, Motion.fastSpatial(), label = "corner")
    val back by animateColorAsState(
        when {
            blocked -> MaterialTheme.colorScheme.errorContainer
            live -> MaterialTheme.colorScheme.secondaryContainer
            else -> MaterialTheme.colorScheme.surfaceContainer
        },
        Motion.defaultEffects(),
        label = "pairBack"
    )
    val nudge by animateFloatAsState(if (pressed) 6f else 0f, Motion.fastSpatial(), label = "nudge")

    Surface(
        onClick = { feel.confirm(); onWatch() },
        enabled = enabled && !blocked && !busy,
        interactionSource = touch,
        shape = RoundedCornerShape(corner.dp),
        color = back,
        modifier = Modifier
            .fillMaxWidth()
            .graphicsLayer {
                scaleX = squeeze
                scaleY = squeeze
                alpha = entrance.value.coerceIn(0f, 1f)
                translationY = (1f - entrance.value) * 60f
            }
    ) {
        Row(
            modifier = Modifier.padding(start = 18.dp, top = 16.dp, bottom = 16.dp, end = 10.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Badge(pair, live)

            Column(
                modifier = Modifier
                    .weight(1f)
                    .padding(start = 16.dp)
            ) {
                Text(
                    text = pair.name.ifEmpty { "(no name)" },
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold
                )
                Text(
                    text = "code ${pair.code}",
                    style = MaterialTheme.typography.bodySmall,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                if (blocked) {
                    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 4.dp)) {
                        Icon(Icons.Rounded.Warning, contentDescription = null, tint = MaterialTheme.colorScheme.error, modifier = Modifier.size(14.dp))
                        Text(" ALARM: remove it and pair again", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.error)
                    }
                } else if (pair.guest) {
                    Text("guest, for one session", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.tertiary)
                }
            }

            Icon(
                Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                contentDescription = "Watch",
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.graphicsLayer { translationX = nudge }
            )
        }
    }
}

@Composable
private fun Badge(pair: WfssPair, live: Boolean) {
    val shape = remember(pair.code) { signatureShape(pair.code) }
    val glow by animateFloatAsState(if (live) 1f else 0f, Motion.slowSpatial(), label = "glow")
    val back by animateColorAsState(
        if (live) MaterialTheme.colorScheme.secondary else MaterialTheme.colorScheme.primaryContainer,
        Motion.defaultEffects(),
        label = "badgeBack"
    )
    Box(
        modifier = Modifier
            .size(58.dp)
            .graphicsLayer { rotationZ = glow * 20f }
            .background(color = back, shape = PolygonShape(shape)),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = pair.name.ifEmpty { pair.code }.take(1).uppercase(),
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.Bold,
            color = if (live) MaterialTheme.colorScheme.onSecondary else MaterialTheme.colorScheme.onPrimaryContainer,
            modifier = Modifier.graphicsLayer { rotationZ = -glow * 20f }
        )
    }
}

@Composable
private fun Nothing() {
    Panel {
        Column(modifier = Modifier.padding(24.dp)) {
            Text(
                text = "No paired device yet",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold
            )
            Text(
                text = "Pair once with the computer or the other device, with a code or a PIN: " +
                    "after that it is found on this network by itself.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 8.dp)
            )
        }
    }
}
