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

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Upload
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.graphics.shapes.Morph
import kotlinx.coroutines.launch
import kotlin.math.PI
import kotlin.math.roundToInt
import kotlin.math.sin

/*
 * Module: ui/hero (Android)
 *
 * The top of the home screen: the shape of the current state, its label,
 * a headline and a note; under it the switch between receiving and sending.
 *
 * The shape morphs only when the state changes. A tap answers with a small
 * pulse (it dips, springs back, and a ring spreads out and fades), a light
 * tick under the finger, and nothing else. All the endless movement (turning,
 * breathing, floating) runs in the draw phase from one frame clock, so it
 * never recomposes the screen, and it slows almost to a stop with calm motion.
 */

private const val SPIN_DEG_PER_S = 150f
private const val TURN_DEG_PER_S = 12f
private const val BREATHE_PERIOD_S = 3.4f
private const val FLOAT_PERIOD_S = 2.8f

@Composable
fun StatusHero(
    status: Status,
    headline: String,
    note: String,
    modifier: Modifier = Modifier
) {
    val tone = toneOf(status.hue)
    val container by animateColorAsState(tone.container, Motion.slowEffects(), label = "heroContainer")
    val onContainer by animateColorAsState(tone.onContainer, Motion.slowEffects(), label = "heroContent")
    val accent by animateColorAsState(tone.accent, Motion.slowEffects(), label = "heroAccent")

    // The morph, from the shape of the last state to the shape of this one.
    var from by remember { mutableStateOf(status.shape) }
    var to by remember { mutableStateOf(status.shape) }
    val settle = remember { Animatable(1f) }
    val morphSpring = Motion.slowSpatial<Float>()
    LaunchedEffect(status.key) {
        if (to !== status.shape) {
            from = to
            to = status.shape
            settle.snapTo(0f)
            settle.animateTo(1f, morphSpring)
        }
    }
    val morph = remember(from, to) { Morph(from, to) }

    // Endless movement: speeds change smoothly, the angle and the clock never jump.
    val ambient = Motion.ambient()
    val speed by animateFloatAsState(
        targetValue = ambient * when (status.motif) {
            Motif.Spin -> SPIN_DEG_PER_S
            Motif.Turn -> TURN_DEG_PER_S
            Motif.Breathe -> TURN_DEG_PER_S * 0.5f
            Motif.Float, Motif.Still, Motif.Shake -> 0f
        },
        animationSpec = tween(900),
        label = "speed"
    )
    val breathe by animateFloatAsState(
        targetValue = ambient * if (status.motif == Motif.Breathe) 1f else 0.35f,
        animationSpec = tween(900),
        label = "breathe"
    )
    val float by animateFloatAsState(
        targetValue = ambient * if (status.motif == Motif.Float) 1f else 0f,
        animationSpec = tween(900),
        label = "float"
    )
    val angle = remember { mutableFloatStateOf(0f) }
    val clock = remember { mutableFloatStateOf(0f) }
    LaunchedEffect(Unit) {
        var last = 0L
        while (true) {
            withFrameNanos { now ->
                if (last != 0L) {
                    val dt = ((now - last) / 1_000_000_000f).coerceAtMost(0.1f)
                    angle.floatValue = (angle.floatValue + speed * dt) % 360f
                    clock.floatValue = (clock.floatValue + dt) % 3600f
                }
                last = now
            }
        }
    }

    // A failure shakes once when it arrives.
    val shake = remember { Animatable(0f) }
    val shakeSpring = Motion.fastSpatial<Float>()
    LaunchedEffect(status.key) {
        if (status.motif == Motif.Shake && ambient == 1f) {
            for (x in floatArrayOf(-1f, 0.9f, -0.6f, 0.35f, 0f)) shake.animateTo(x, shakeSpring)
        } else {
            shake.snapTo(0f)
        }
    }

    // The answer to a tap: a dip and a spreading ring. The shape stays the same.
    val interaction = remember { MutableInteractionSource() }
    val press by rememberPressScale(interaction, 0.94f)
    val kick = remember { Animatable(1f) }
    val ring = remember { Animatable(1f) }
    val kickSpring = Motion.fastSpatial<Float>()
    val scope = rememberCoroutineScope()
    val touch = rememberAppHaptics()
    val density = LocalDensity.current
    val shakePx = with(density) { 10.dp.toPx() }
    val floatPx = with(density) { 7.dp.toPx() }

    Column(
        modifier = modifier
            .fillMaxWidth()
            .padding(top = 18.dp, bottom = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier
                .size(212.dp)
                .semantics(mergeDescendants = true) {
                    contentDescription = "Status: ${status.label.lowercase()}"
                    liveRegion = LiveRegionMode.Polite
                }
        ) {
            // A faint halo turning the other way.
            Box(
                modifier = Modifier
                    .size(204.dp)
                    .graphicsLayer {
                        val wave = sin(clock.floatValue * 2f * PI.toFloat() / BREATHE_PERIOD_S)
                        val grow = 1f + 0.05f * breathe * wave
                        scaleX = grow
                        scaleY = grow
                        rotationZ = -angle.floatValue * 0.5f
                        translationY = floatPx * float * sin(clock.floatValue * 2f * PI.toFloat() / FLOAT_PERIOD_S + 0.6f)
                        alpha = 0.18f
                    }
                    .background(container, MorphShape(morph, settle.value))
            )

            // The ring of a tap.
            Box(
                modifier = Modifier
                    .size(150.dp)
                    .graphicsLayer {
                        val r = ring.value
                        val grow = 1f + 0.32f * r
                        scaleX = grow
                        scaleY = grow
                        rotationZ = angle.floatValue
                        alpha = (1f - r) * 0.6f
                    }
                    .border(3.dp, accent, MorphShape(morph, settle.value))
            )

            // The shape itself.
            Box(
                modifier = Modifier
                    .size(150.dp)
                    .graphicsLayer {
                        val wave = sin(clock.floatValue * 2f * PI.toFloat() / BREATHE_PERIOD_S)
                        val s = press * kick.value * (1f + 0.035f * breathe * wave)
                        scaleX = s
                        scaleY = s
                        rotationZ = angle.floatValue
                        translationX = shake.value * shakePx
                        translationY = floatPx * float * sin(clock.floatValue * 2f * PI.toFloat() / FLOAT_PERIOD_S)
                    }
                    .background(container, MorphShape(morph, settle.value))
                    .clickable(
                        interactionSource = interaction,
                        indication = null,
                        role = Role.Button,
                        onClickLabel = "feel it"
                    ) {
                        touch.tick()
                        scope.launch {
                            kick.animateTo(0.95f, Motion.fastEffects())
                            kick.animateTo(1f, kickSpring)
                        }
                        scope.launch {
                            ring.snapTo(0f)
                            ring.animateTo(1f, tween(720, easing = FastOutSlowInEasing))
                        }
                    }
            )

            // The icon: it does not turn, it follows the dip and the float.
            AnimatedContent(
                targetState = status.icon,
                transitionSpec = {
                    (scaleIn(initialScale = 0.5f) + fadeIn()) togetherWith (scaleOut(targetScale = 0.5f) + fadeOut())
                },
                label = "heroIcon",
                modifier = Modifier.graphicsLayer {
                    val s = press * kick.value
                    scaleX = s
                    scaleY = s
                    translationX = shake.value * shakePx
                    translationY = floatPx * float * sin(clock.floatValue * 2f * PI.toFloat() / FLOAT_PERIOD_S)
                }
            ) { icon: ImageVector ->
                Icon(icon, contentDescription = null, tint = onContainer, modifier = Modifier.size(54.dp))
            }
        }

        Spacer(Modifier.height(8.dp))
        StatusPill(status, container, onContainer, accent)
        Spacer(Modifier.height(12.dp))

        AnimatedContent(
            targetState = headline,
            transitionSpec = {
                (slideInVertically { it / 2 } + fadeIn()) togetherWith (slideOutVertically { -it / 2 } + fadeOut()) using
                    SizeTransform(clip = false)
            },
            label = "headline"
        ) { text ->
            Text(
                text = text,
                style = MaterialTheme.typography.headlineMedium,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onBackground,
                textAlign = TextAlign.Center
            )
        }

        AnimatedContent(
            targetState = note,
            transitionSpec = { fadeIn(tween(220)) togetherWith fadeOut(tween(160)) using SizeTransform(clip = false) },
            label = "note"
        ) { text ->
            Text(
                text = text,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 4.dp, start = 12.dp, end = 12.dp)
            )
        }
    }
}

/** The name of the state, in its colours, with a dot that pulses while something is going on. */
@Composable
private fun StatusPill(
    status: Status,
    container: androidx.compose.ui.graphics.Color,
    onContainer: androidx.compose.ui.graphics.Color,
    accent: androidx.compose.ui.graphics.Color
) {
    val active = status.motif == Motif.Spin || status.motif == Motif.Breathe
    val ambient = Motion.ambient()
    val beat = remember { Animatable(1f) }
    LaunchedEffect(active, ambient) {
        if (!active || ambient < 1f) {
            beat.snapTo(1f)
            return@LaunchedEffect
        }
        while (true) {
            beat.animateTo(0.35f, tween(650))
            beat.animateTo(1f, tween(650))
        }
    }
    Surface(shape = CircleShape, color = container, contentColor = onContainer) {
        Row(
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Box(
                modifier = Modifier
                    .size(8.dp)
                    .graphicsLayer { alpha = beat.value }
                    .background(accent, CircleShape)
            )
            Spacer(Modifier.width(8.dp))
            AnimatedContent(
                targetState = status.label,
                transitionSpec = {
                    (slideInVertically { it } + fadeIn()) togetherWith (slideOutVertically { -it } + fadeOut()) using
                        SizeTransform(clip = true)
                },
                label = "pill"
            ) { label ->
                Text(label, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Black, letterSpacing = 1.4.sp)
            }
        }
    }
}

/**
 * Receive or Send. The indicator slides with a spatial spring and stretches
 * on the way, as if it were pulled; each step is a selector tick. While this
 * screen is being shared a dot pulses on Send, whatever side is shown.
 */
@Composable
fun ModeSwitch(mode: Mode, sharing: Boolean, onMode: (Mode) -> Unit, modifier: Modifier = Modifier) {
    val touch = rememberAppHaptics()
    val position by animateFloatAsState(
        targetValue = if (mode == Mode.Send) 1f else 0f,
        animationSpec = Motion.defaultSpatial(),
        label = "modeIndicator"
    )
    Surface(
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = modifier
            .fillMaxWidth()
            .height(64.dp)
    ) {
        BoxWithConstraints(modifier = Modifier.padding(5.dp)) {
            val half = maxWidth / 2
            val halfPx = with(LocalDensity.current) { half.toPx() }
            Box(
                modifier = Modifier
                    .width(half)
                    .fillMaxHeight()
                    .offset { IntOffset((halfPx * position).roundToInt(), 0) }
                    .graphicsLayer {
                        val stretch = 1f + 0.16f * sin(PI.toFloat() * position.coerceIn(0f, 1f))
                        scaleX = stretch
                        scaleY = 1f - (stretch - 1f) * 0.35f
                    }
                    .background(MaterialTheme.colorScheme.primary, CircleShape)
            )
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .fillMaxHeight()
                    .selectableGroup()
            ) {
                ModeSegment(
                    label = "Receive",
                    icon = Icons.Rounded.Download,
                    selected = mode == Mode.Receive,
                    live = false,
                    onClick = {
                        if (mode != Mode.Receive) touch.segment()
                        onMode(Mode.Receive)
                    },
                    modifier = Modifier.weight(1f)
                )
                ModeSegment(
                    label = "Send",
                    icon = Icons.Rounded.Upload,
                    selected = mode == Mode.Send,
                    live = sharing,
                    onClick = {
                        if (mode != Mode.Send) touch.segment()
                        onMode(Mode.Send)
                    },
                    modifier = Modifier.weight(1f)
                )
            }
        }
    }
}

@Composable
private fun ModeSegment(
    label: String,
    icon: ImageVector,
    selected: Boolean,
    live: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    val interaction = remember { MutableInteractionSource() }
    val press by rememberPressScale(interaction, 0.92f)
    val tint by animateColorAsState(
        if (selected) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant,
        Motion.fastEffects(),
        label = "segmentTint"
    )
    val lift by animateFloatAsState(if (selected) 1f else 0f, Motion.fastSpatial(), label = "segmentLift")
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .fillMaxHeight()
            .selectable(
                selected = selected,
                interactionSource = interaction,
                indication = null,
                role = Role.Tab,
                onClick = onClick
            )
            .graphicsLayer {
                scaleX = press
                scaleY = press
            }
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(
                icon,
                contentDescription = null,
                tint = tint,
                modifier = Modifier
                    .size(22.dp)
                    .graphicsLayer { translationY = -2f * lift }
            )
            Spacer(Modifier.width(8.dp))
            Text(label, color = tint, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
            if (live) {
                Spacer(Modifier.width(8.dp))
                LiveDot(if (selected) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.error)
            }
        }
    }
}

/** A dot that beats: something is live. Still with calm motion. */
@Composable
fun LiveDot(color: androidx.compose.ui.graphics.Color, modifier: Modifier = Modifier) {
    val ambient = Motion.ambient()
    val beat = remember { Animatable(1f) }
    LaunchedEffect(ambient) {
        if (ambient < 1f) {
            beat.snapTo(1f)
            return@LaunchedEffect
        }
        while (true) {
            beat.animateTo(1.45f, tween(520))
            beat.animateTo(1f, tween(520))
        }
    }
    Box(
        modifier = modifier
            .size(8.dp)
            .graphicsLayer {
                scaleX = beat.value
                scaleY = beat.value
            }
            .background(color, CircleShape)
    )
}

/** The haptics of states that change by themselves, wherever the person is in the application. */
@Composable
fun StatusHaptics(state: HomeState) {
    val touch = rememberAppHaptics()
    val rx = Statuses.receive(state)
    val tx = Statuses.send(state)
    var lastRx by remember { mutableStateOf(rx.key) }
    var lastTx by remember { mutableStateOf(tx.key) }

    LaunchedEffect(rx.key) {
        if (rx.key == lastRx) return@LaunchedEffect
        lastRx = rx.key
        when (rx.key) {
            Statuses.Connected.key -> touch.success()
            Statuses.Failed.key, Statuses.Lost.key, Statuses.Refused.key -> touch.failure()
            Statuses.Pairing.key -> touch.attention()
            Statuses.Connecting.key -> touch.gestureStart()
            Statuses.Ended.key -> touch.gestureEnd()
            else -> Unit
        }
    }
    LaunchedEffect(tx.key) {
        if (tx.key == lastTx) return@LaunchedEffect
        val before = lastTx
        lastTx = tx.key
        when (tx.key) {
            Statuses.SendWatched.key -> touch.success()
            Statuses.SendAsked.key -> touch.attention()
            Statuses.SendPairing.key -> touch.gestureStart()
            Statuses.SendReady.key -> if (before == Statuses.SendOff.key) touch.confirm() else touch.gestureEnd()
            Statuses.SendOff.key -> touch.gestureEnd()
            else -> Unit
        }
    }
    // A code to compare arrives within the same state: it deserves a kick of its own.
    LaunchedEffect(state.question?.q?.id) { if (state.question != null) touch.attention() }
    LaunchedEffect(state.clientPairing?.stage) { if (state.clientPairing?.stage == "compare") touch.attention() }
}
