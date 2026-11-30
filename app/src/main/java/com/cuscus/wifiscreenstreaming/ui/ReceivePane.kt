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

/*
 * Module: ui/receive (Android)
 *
 * The receiving half of the home screen: how to watch (picture, control),
 * the sonar that listens for transmitters on the local network, and the
 * list of what it found or what was typed by hand. Everything listed lives
 * in memory and is gone when the application closes.
 */

@Composable
fun ReceivePane(state: HomeState, actions: HomeActions) {
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        WatchOptions(state, actions)

        Radar(
            scanning = state.looking || state.machines.none { it.online },
            found = state.machines.count { it.online },
            onManual = { actions.manual(true) }
        )

        val here = state.machines.filter { it.online }
        val saved = state.machines.filter { !it.online }

        if (here.isNotEmpty()) {
            SectionTitle("Here now", "${here.size}")
            here.forEachIndexed { index, machine ->
                key("here-${machine.address}") { MachineRow(state, actions, machine, index) }
            }
        }
        if (saved.isNotEmpty()) {
            // Typed in this run only: the list is not saved anywhere.
            SectionTitle("Typed by hand")
            saved.forEachIndexed { index, machine ->
                key("saved-${machine.address}") { MachineRow(state, actions, machine, index) }
            }
        }
        if (state.machines.isEmpty() && !state.looking) Nothing()
    }
}

@Composable
private fun MachineRow(state: HomeState, actions: HomeActions, machine: Machine, index: Int) {
    MachineCard(
        machine = machine,
        live = state.current?.address == machine.address && state.phase == Phase.Live,
        index = index,
        onLink = { actions.link(machine) },
        onForget = { actions.forget(machine) }
    )
}

/** Picture and control: two tiles, the second only makes sense once the first is on. */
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
                    icon = Icons.Rounded.Mouse,
                    title = "Control it",
                    detail = if (state.wantsInput) "Touch, mouse and keys go to the other device" else "Only watch",
                    checked = state.wantsInput,
                    // Turning control on waits for the warning; turning it off does not.
                    onChange = { on -> if (on) warning = true else actions.wantsInput(false) },
                    modifier = Modifier.weight(1f)
                )
                ToggleTile(
                    icon = if (state.controlOnly) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                    title = if (state.controlOnly) "No picture" else "Picture",
                    detail = when {
                        !state.wantsInput -> "Turn on control to choose"
                        state.controlOnly -> "A touchpad, nothing else"
                        else -> "The screen of the other device"
                    },
                    checked = state.wantsInput && state.controlOnly,
                    enabled = state.wantsInput,
                    onChange = actions.controlOnly,
                    modifier = Modifier.weight(1f)
                )
            }
            AnimatedVisibility(
                visible = state.wantsInput && state.controlOnly,
                enter = expandVertically(Motion.defaultSpatial()) + fadeIn(),
                exit = shrinkVertically(Motion.defaultSpatial()) + fadeOut()
            ) {
                Text(
                    text = "The other device will not send video or sound: your screen becomes a touchpad.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 6.dp)
                )
            }
        }
    }
}

@Composable
private fun MachineCard(
    machine: Machine,
    live: Boolean,
    index: Int,
    onLink: () -> Unit,
    onForget: () -> Unit
) {
    // Cards come in one after the other, from below.
    val entrance = remember { Animatable(0f) }
    val arrive = Motion.defaultSpatial<Float>()
    LaunchedEffect(machine.address) {
        delay(40L * index.coerceAtMost(8))
        entrance.animateTo(1f, arrive)
    }

    val touch = remember { MutableInteractionSource() }
    val pressed by touch.collectIsPressedAsState()
    val feel = rememberAppHaptics()
    LaunchedEffect(pressed) { if (pressed) feel.press() }
    val squeeze by rememberPressScale(touch, 0.96f)
    val corner by animateFloatAsState(if (pressed) 40f else 28f, Motion.fastSpatial(), label = "corner")
    val back by animateColorAsState(
        if (live) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainer,
        Motion.defaultEffects(),
        label = "machineBack"
    )
    val nudge by animateFloatAsState(if (pressed) 6f else 0f, Motion.fastSpatial(), label = "nudge")

    Surface(
        onClick = { feel.confirm(); onLink() },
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
            Badge(machine, live)

            Column(
                modifier = Modifier
                    .weight(1f)
                    .padding(start = 16.dp)
            ) {
                Text(
                    text = if (machine.name == machine.host) "PC" else machine.name,
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold
                )
                Text(
                    text = machine.address,
                    style = MaterialTheme.typography.bodySmall,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                if (machine.paired) {
                    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 4.dp)) {
                        Icon(
                            Icons.Rounded.VerifiedUser,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.tertiary,
                            modifier = Modifier.size(14.dp)
                        )
                        Text(
                            " paired",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.tertiary
                        )
                    }
                }
            }

            if (machine.remembered) {
                IconButton(onClick = { feel.reject(); onForget() }) {
                    Icon(Icons.Rounded.Close, contentDescription = "Forget ${machine.address}")
                }
            }
            Icon(
                Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.graphicsLayer { translationX = nudge }
            )
        }
    }
}

@Composable
private fun Badge(machine: Machine, live: Boolean) {
    val shape = remember(machine.address) { signatureShape(machine.address) }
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
            text = machine.name.take(1).uppercase(),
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
                text = "Nothing found yet",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold
            )
            Text(
                text = "Open WiFi Screen Streaming on the computer and press Start. " +
                    "It will announce itself here.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 8.dp)
            )
        }
    }
}
