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

import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.DragIndicator
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.Mouse
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material.icons.rounded.GppMaybe
import androidx.compose.material.icons.rounded.HourglassTop
import androidx.compose.material.icons.rounded.LinkOff
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.MusicOff
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.VerifiedUser
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FloatingToolbarDefaults
import androidx.compose.material3.HorizontalFloatingToolbar
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.ToggleButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.cuscus.wifiscreenstreaming.input.KeySink

class StageActions(
    val leave: () -> Unit = {},
    val escape: () -> Unit = {},
    val toggleKeyboard: () -> Unit = {},
    val togglePointer: () -> Unit = {},
    val barMoved: (Float, Float) -> Unit = { _, _ -> },
    val surfaceReady: (SurfaceView) -> Unit = {},
    val padReady: (android.view.View) -> Unit = {},
    val surfaceChanged: (SurfaceHolder?) -> Unit = {},
    /** This holder's surface is going away: whoever draws into it stops before this returns. */
    val surfaceGone: (SurfaceHolder) -> Unit = {},
    val sinkReady: (KeySink) -> Unit = {},
    /** Silences the sound of this session here, or lets it play again. */
    val mute: (Boolean) -> Unit = {}
)

@Composable
fun StageScreen(state: HomeState, actions: StageActions) {
    BackHandler {
        if (state.overlayOpen) state.overlayOpen = false else actions.leave()
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black)
    ) {
        if (state.padOnly) {
            Touchpad(state, actions.padReady)
        } else {
            Screen(state, actions)
            // Until the first picture: the shape of the connecting state, turning.
            AnimatedVisibility(
                visible = state.video == null,
                enter = fadeIn(),
                exit = fadeOut(tween(400)),
                modifier = Modifier.align(Alignment.Center)
            ) {
                WaitingPicture(state)
            }
        }

        AndroidView(
            factory = { context -> KeySink(context).also(actions.sinkReady) },
            modifier = Modifier.size(1.dp)
        )

        BoxWithConstraints(modifier = Modifier.safeDrawingPadding()) {
            val room = with(LocalDensity.current) {
                IntSize(maxWidth.roundToPx(), maxHeight.roundToPx())
            }
            var barSize by remember { mutableStateOf(IntSize.Zero) }

            // Short notes at the top while the details are closed: unverified, waiting for a clean picture.
            AnimatedVisibility(
                visible = !state.overlayOpen,
                enter = fadeIn(),
                exit = fadeOut(),
                modifier = Modifier.align(Alignment.TopCenter).padding(top = 12.dp)
            ) {
                StageNotes(state) { state.overlayOpen = true }
            }

            AnimatedVisibility(
                visible = state.overlayOpen,
                enter = fadeIn() + slideInVertically(
                    animationSpec = spring(dampingRatio = 0.62f, stiffness = Spring.StiffnessMediumLow)
                ) { -it },
                exit = fadeOut() + slideOutVertically { -it },
                modifier = Modifier.align(Alignment.TopCenter)
            ) {
                Readout(state, actions)
            }

            AnimatedVisibility(
                visible = true,
                enter = fadeIn() + slideInVertically(
                    animationSpec = spring(dampingRatio = 0.55f)
                ) { it },
                exit = fadeOut(),
                modifier = Modifier
                    .offset {
                        val spanX = (room.width - barSize.width).coerceAtLeast(0)
                        val spanY = (room.height - barSize.height).coerceAtLeast(0)
                        IntOffset(
                            (state.barX * spanX).toInt(),
                            (state.barY * spanY).toInt()
                        )
                    }
                    .onSizeChanged { barSize = it }
            ) {
                Bar(state, actions, room, barSize)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Touchpad(state: HomeState, pad: (android.view.View) -> Unit) {
    val pulse = rememberInfiniteTransition(label = "pad")
    val glow by pulse.animateFloat(
        initialValue = 0.35f,
        targetValue = 0.75f,
        animationSpec = infiniteRepeatable(
            animation = tween(2600),
            repeatMode = RepeatMode.Reverse
        ),
        label = "glow"
    )

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.surface),
        contentAlignment = Alignment.Center
    ) {
        AndroidView(
            factory = { context -> android.view.View(context).also(pad) },
            modifier = Modifier.fillMaxSize()
        )

        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(18.dp)
        ) {
            Box(
                modifier = Modifier
                    .size(120.dp)
                    .graphicsLayer { alpha = glow }
                    .background(
                        color = MaterialTheme.colorScheme.primaryContainer,
                        shape = PolygonShape(MaterialShapes.Cookie9Sided)
                    ),
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    imageVector = Icons.Filled.TouchApp,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.onPrimaryContainer,
                    modifier = Modifier.size(44.dp)
                )
            }

            Text(
                text = state.current?.name ?: "Driving the other device",
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onBackground
            )
            Text(
                text = "Drag to move the pointer, tap to click.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(horizontal = 40.dp)
            )
        }
    }
}

@Composable
private fun Screen(state: HomeState, actions: StageActions) {
    val size = state.video

    BoxWithConstraints(
        modifier = Modifier.fillMaxSize(),
        contentAlignment = Alignment.Center
    ) {
        val fitted = if (size == null) {
            Modifier.fillMaxSize()
        } else {
            val scale = minOf(
                maxWidth.value / size.first,
                maxHeight.value / size.second
            )
            Modifier.size(
                width = (size.first * scale).dp,
                height = (size.second * scale).dp
            )
        }

        AndroidView(
            factory = { context ->
                SurfaceView(context).also { view ->
                    view.holder.addCallback(object : SurfaceHolder.Callback {
                        override fun surfaceCreated(holder: SurfaceHolder) =
                            actions.surfaceChanged(holder)

                        override fun surfaceChanged(holder: SurfaceHolder, f: Int, w: Int, h: Int) =
                            actions.surfaceChanged(holder)

                        override fun surfaceDestroyed(holder: SurfaceHolder) =
                            actions.surfaceGone(holder)
                    })
                    actions.surfaceReady(view)
                }
            },
            modifier = fitted
        )
    }
}

/** Before the first picture: the connecting shape, turning, and who it is coming from. */
@Composable
private fun WaitingPicture(state: HomeState) {
    val tone = toneOf(Statuses.Connecting.hue)
    val spin = rememberInfiniteTransition(label = "waiting")
    val turn by spin.animateFloat(0f, 360f, infiniteRepeatable(tween((2400 / Motion.ambient()).toInt())), label = "waitTurn")
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Box(contentAlignment = Alignment.Center) {
            Box(
                Modifier
                    .size(96.dp)
                    .graphicsLayer { rotationZ = turn }
                    .background(tone.container, PolygonShape(Statuses.Connecting.shape))
            )
            Icon(Statuses.Connecting.icon, contentDescription = null, tint = tone.onContainer, modifier = Modifier.size(36.dp))
        }
        Text(
            "Waiting for the first picture",
            style = MaterialTheme.typography.titleMedium,
            color = Color.White
        )
        state.current?.name?.let {
            Text(it, style = MaterialTheme.typography.bodyMedium, color = Color.White.copy(alpha = 0.7f))
        }
    }
}

/** The colour of how the session is doing. */
@Composable
private fun levelColour(level: Int): Color = when (level) {
    0 -> toneOf(Hue.Green).accent
    1 -> toneOf(Hue.Amber).accent
    else -> MaterialTheme.colorScheme.error
}

/** Chips over the picture: unverified, waiting for a clean picture, paused. Tapping opens the details. */
@Composable
private fun StageNotes(state: HomeState, onOpen: () -> Unit) {
    val stats = state.rxStats
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (!state.verified && state.phase == Phase.Live) {
            StageChip(Icons.Rounded.GppMaybe, "Not verified", MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer, onOpen)
        }
        AnimatedVisibility(visible = stats?.frozen == true) {
            StageChip(Icons.Rounded.HourglassTop, "Waiting for a clean picture", MaterialTheme.colorScheme.surfaceContainerHigh, MaterialTheme.colorScheme.onSurface, onOpen)
        }
        AnimatedVisibility(visible = stats?.paused == true) {
            StageChip(Icons.Rounded.Pause, "Paused by the other device", MaterialTheme.colorScheme.surfaceContainerHigh, MaterialTheme.colorScheme.onSurface, onOpen)
        }
    }
}

@Composable
private fun StageChip(icon: androidx.compose.ui.graphics.vector.ImageVector, text: String, back: Color, front: Color, onClick: () -> Unit) {
    val touch = rememberAppHaptics()
    Surface(onClick = { touch.tap(); onClick() }, shape = CircleShape, color = back.copy(alpha = 0.92f), contentColor = front) {
        Row(Modifier.padding(horizontal = 12.dp, vertical = 7.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(icon, contentDescription = null, modifier = Modifier.size(16.dp))
            Spacer(Modifier.width(6.dp))
            Text(text, style = MaterialTheme.typography.labelLarge)
        }
    }
}

/**
 * The details, from the top: who, whether it is verified (and the code to
 * compare when it is not), how the session is doing, the sound, and the
 * ways out. The raw numbers only with "Show the numbers".
 */
@Composable
private fun Readout(state: HomeState, actions: StageActions) {
    val touch = rememberAppHaptics()
    val stats = state.rxStats
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainer.copy(alpha = 0.95f),
        contentColor = MaterialTheme.colorScheme.onSurface,
        shape = RoundedCornerShape(bottomStart = 32.dp, bottomEnd = 32.dp),
        modifier = Modifier.widthIn(max = 560.dp)
    ) {
        Column(
            modifier = Modifier.padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(12.dp).background(levelColour(stats?.level ?: 1), CircleShape))
                Spacer(Modifier.width(10.dp))
                Column(Modifier.weight(1f)) {
                    Text(state.current?.name ?: "Streaming", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        state.video?.let { "${it.first} x ${it.second}" } ?: state.note,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
                Surface(
                    shape = CircleShape,
                    color = if (state.verified) MaterialTheme.colorScheme.tertiaryContainer else MaterialTheme.colorScheme.errorContainer,
                    contentColor = if (state.verified) MaterialTheme.colorScheme.onTertiaryContainer else MaterialTheme.colorScheme.onErrorContainer
                ) {
                    Row(Modifier.padding(horizontal = 10.dp, vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(if (state.verified) Icons.Rounded.VerifiedUser else Icons.Rounded.GppMaybe, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text(if (state.verified) "Verified" else "Not verified", style = MaterialTheme.typography.labelMedium)
                    }
                }
            }

            val sas = state.sas
            if (!state.verified && sas != null) {
                Text(
                    "This device never paired with the other one. The same code must be on its screen: if it is not, disconnect.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                CodeTiles(sas, 3, MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer, Modifier.fillMaxWidth(), tile = 30.dp)
            }

            if (stats != null) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    StageTile("fps", "${stats.fps}", Modifier.weight(1f))
                    StageTile("Mbps", "%.1f".format(stats.mbps), Modifier.weight(1f))
                    StageTile("delay", stats.rttMs?.let { "$it ms" } ?: "-", Modifier.weight(1f), warn = (stats.rttMs ?: 0L) > 120L)
                    StageTile("loss", "%.1f%%".format(stats.lossPercent), Modifier.weight(1f), warn = stats.lossPercent > 1.0)
                }
            }

            state.audio?.let {
                Text(
                    text = it,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (it.contains("no reply") || it.contains("not advertised") ||
                        it.contains("busy") || it.contains("unauthorized") ||
                        it.contains("incompatible")
                    ) {
                        MaterialTheme.colorScheme.error
                    } else {
                        MaterialTheme.colorScheme.secondary
                    }
                )
            }

            if (state.debug) {
                Surface(
                    shape = RoundedCornerShape(20.dp),
                    color = MaterialTheme.colorScheme.surfaceContainerLowest,
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Column(modifier = Modifier.padding(14.dp)) {
                        state.stats?.let {
                            Text(text = it, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        state.geometry?.let {
                            Text(text = it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.tertiary)
                        }
                        Text(text = state.note, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }

            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Button(
                    onClick = { touch.reject(); actions.leave() },
                    shape = RoundedCornerShape(22.dp),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = MaterialTheme.colorScheme.errorContainer,
                        contentColor = MaterialTheme.colorScheme.onErrorContainer
                    )
                ) {
                    Icon(Icons.Rounded.LinkOff, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Disconnect")
                }
                if (state.audio != null) {
                    TextButton(onClick = { touch.toggle(!state.muted); actions.mute(!state.muted) }) {
                        Icon(if (state.muted) Icons.Rounded.MusicOff else Icons.Rounded.MusicNote, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text(if (state.muted) "Sound off" else "Sound on")
                    }
                }
                Spacer(Modifier.weight(1f))
                TextButton(onClick = { touch.tap(); state.overlayOpen = false }) { Text("Close") }
            }
        }
    }
}

@Composable
private fun StageTile(label: String, value: String, modifier: Modifier = Modifier, warn: Boolean = false) {
    Surface(
        shape = RoundedCornerShape(16.dp),
        color = if (warn) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.surfaceContainerHigh,
        contentColor = if (warn) MaterialTheme.colorScheme.onErrorContainer else MaterialTheme.colorScheme.onSurface,
        modifier = modifier
    ) {
        Column(Modifier.padding(horizontal = 10.dp, vertical = 8.dp)) {
            Text(value, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, fontFamily = FontFamily.Monospace, maxLines = 1)
            Text(label, style = MaterialTheme.typography.labelSmall, maxLines = 1)
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Bar(state: HomeState, actions: StageActions, room: IntSize, barSize: IntSize) {
    val touch = rememberAppHaptics()
    val open = state.barExpanded

    val lean by animateFloatAsState(
        targetValue = if (open) 1f else 0.55f,
        animationSpec = spring(dampingRatio = 0.6f, stiffness = Spring.StiffnessMediumLow),
        label = "lean"
    )

    val turn by animateFloatAsState(
        targetValue = if (open) 180f else 0f,
        animationSpec = spring(dampingRatio = 0.5f, stiffness = Spring.StiffnessLow),
        label = "turn"
    )

    HorizontalFloatingToolbar(
        expanded = open,
        colors = FloatingToolbarDefaults.vibrantFloatingToolbarColors(),
        modifier = Modifier.graphicsLayer { alpha = lean },
        leadingContent = if (!state.inputLive) null else {
            {
                IconButton(onClick = { touch.tap(); actions.toggleKeyboard() }) {
                    Icon(Icons.Filled.Keyboard, contentDescription = "Keyboard")
                }
                ToggleButton(
                    checked = state.pointer == Pointer.Trackpad,
                    onCheckedChange = { on -> touch.toggle(on); actions.togglePointer() }
                ) {
                    Icon(
                        imageVector = if (state.pointer == Pointer.Trackpad) {
                            Icons.Filled.Mouse
                        } else {
                            Icons.Filled.TouchApp
                        },
                        contentDescription = "Pointer"
                    )
                }
            }
        },
        trailingContent = {
            Box(
                Modifier
                    .padding(horizontal = 8.dp)
                    .size(10.dp)
                    .background(levelColour(state.rxStats?.level ?: 1), CircleShape)
            )
            if (state.audio != null) {
                IconButton(onClick = { touch.toggle(!state.muted); actions.mute(!state.muted) }) {
                    Icon(
                        if (state.muted) Icons.Rounded.MusicOff else Icons.Rounded.MusicNote,
                        contentDescription = if (state.muted) "Sound off" else "Sound on"
                    )
                }
            }
            if (state.inputLive) {
                TextButton(onClick = { touch.press(); actions.escape() }) { Text("Esc") }
            }
            IconButton(onClick = { touch.tap(); state.overlayOpen = !state.overlayOpen }) {
                Icon(Icons.Filled.Info, contentDescription = "Details")
            }
            Icon(
                imageVector = Icons.Filled.DragIndicator,
                contentDescription = "Drag me",
                modifier = Modifier
                    .padding(horizontal = 6.dp)
                    .pointerInput(room, barSize) {
                        detectDragGestures(
                            onDragStart = { touch.gestureStart() },
                            onDragEnd = {
                                touch.gestureEnd()
                                actions.barMoved(state.barX, state.barY)
                            }
                        ) { change, delta ->
                            change.consume()
                            val spanX = (room.width - barSize.width).coerceAtLeast(1)
                            val spanY = (room.height - barSize.height).coerceAtLeast(1)
                            state.barX = (state.barX + delta.x / spanX).coerceIn(0f, 1f)
                            state.barY = (state.barY + delta.y / spanY).coerceIn(0f, 1f)
                        }
                    }
            )
        }
    ) {
        IconButton(onClick = { touch.toggle(!state.barExpanded); state.barExpanded = !state.barExpanded }) {
            Icon(
                imageVector = Icons.Filled.Tune,
                contentDescription = "Controls",
                modifier = Modifier.graphicsLayer { rotationZ = turn }
            )
        }
    }
}
