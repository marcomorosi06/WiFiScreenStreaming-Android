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
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.StartOffset
import androidx.compose.animation.scaleIn
import androidx.compose.material.icons.rounded.AddToQueue
import androidx.compose.material.icons.rounded.ViewWeek
import androidx.compose.material3.FilledTonalButton
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.graphics.shapes.Morph
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.DragIndicator
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.Mouse
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material.icons.rounded.Mouse
import androidx.compose.material.icons.rounded.HourglassTop
import androidx.compose.material.icons.rounded.LinkOff
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.MusicOff
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.VerifiedUser
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.horizontalScroll
import androidx.compose.material.icons.rounded.FitScreen
import androidx.compose.material.icons.rounded.KeyboardArrowUp
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import com.cuscus.wifiscreenstreaming.input.Shortcut
import com.cuscus.wifiscreenstreaming.core.Vk
import kotlin.math.roundToInt
import androidx.compose.runtime.Composable
import kotlinx.coroutines.delay
import androidx.compose.runtime.produceState
import androidx.compose.runtime.LaunchedEffect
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
    val mute: (Boolean) -> Unit = {},
    /** Asks the other device for control (section 31.2): its person types the code shown here. */
    val askControl: () -> Unit = {},
    val releaseControl: () -> Unit = {},
    /** The touch surface over the picture: trackpad, mouse, and the zoom. */
    val touchReady: (android.view.View) -> Unit = {},
    /** A key of the row, with the modifiers armed there. */
    val keyTap: (Int) -> Unit = {},
    val toggleModifier: (Int) -> Unit = {},
    val shortcut: (Shortcut) -> Unit = {},
    /** The whole picture again, after a zoom. */
    val zoomReset: () -> Unit = {},
    /** One each: the overview of the screens of the row, to pick one. */
    val openCells: () -> Unit = {},
    val closeCells: () -> Unit = {},
    /** A cell picked: null the own one, -1 the whole picture. */
    val pickCell: (Int?) -> Unit = {}
)

@Composable
fun StageScreen(state: HomeState, actions: StageActions) {
    BackHandler {
        when {
            state.overlayOpen -> state.overlayOpen = false
            state.cellPicker -> actions.closeCells()
            else -> actions.leave()
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black)
    ) {
        if (state.padOnly) {
            Touchpad(state, actions.padReady)
        } else {
            // While controlling, the band takes a thin strip above the
            // picture: always visible (section 40.3), never over the video.
            // It is drawn after the picture, so a zoomed picture passes under it.
            Box(
                Modifier
                    .fillMaxSize()
                    .then(
                        if (state.controlling) {
                            Modifier
                                .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Top))
                                .padding(top = BAND_HEIGHT)
                        } else {
                            Modifier
                        }
                    )
            ) {
                Screen(state, actions)
                AndroidView(
                    factory = { context -> android.view.View(context).also(actions.touchReady) },
                    modifier = Modifier.fillMaxSize()
                )
            }
            Box(Modifier.align(Alignment.TopCenter)) {
                ControlBand(state) { state.overlayOpen = true }
            }
            // Until the first picture: the shape of the connecting state, turning.
            AnimatedVisibility(
                visible = state.video == null,
                enter = fadeIn(),
                exit = fadeOut(tween(400)),
                modifier = Modifier.align(Alignment.Center)
            ) {
                WaitingPicture(state)
            }
            // One each: while the own screen is being found, the row is not shown.
            AnimatedVisibility(
                visible = state.video != null && state.cellSettling,
                enter = fadeIn(),
                exit = fadeOut(tween(500)),
                modifier = Modifier.fillMaxSize()
            ) {
                PreparingCell(state)
            }
            if (state.cellPicker && state.cells >= 2 && state.video != null) {
                CellPicker(state, actions)
            }
        }

        AndroidView(
            factory = { context -> KeySink(context).also(actions.sinkReady) },
            modifier = Modifier.size(1.dp)
        )

        // The row of keys, above the soft keyboard while it is open.
        AnimatedVisibility(
            visible = state.keyboardOpen && state.inputLive,
            enter = fadeIn() + slideInVertically { it },
            exit = fadeOut() + slideOutVertically { it },
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .imePadding()
        ) {
            KeysRow(state, actions)
        }

        BoxWithConstraints(modifier = Modifier.safeDrawingPadding()) {
            val room = with(LocalDensity.current) {
                IntSize(maxWidth.roundToPx(), maxHeight.roundToPx())
            }
            var barSize by remember { mutableStateOf(IntSize.Zero) }
            // The bar glides to the side it was let go towards.
            val barX by animateFloatAsState(
                targetValue = state.barX,
                animationSpec = spring(dampingRatio = 0.85f, stiffness = Spring.StiffnessHigh),
                label = "barX"
            )

            // Short notes at the top while the details are closed: unverified, waiting for a clean picture.
            AnimatedVisibility(
                visible = !state.overlayOpen,
                enter = fadeIn(),
                exit = fadeOut(),
                modifier = Modifier.align(Alignment.TopCenter).padding(top = 12.dp)
            ) {
                StageNotes(state, actions.openCells) { state.overlayOpen = true }
            }

            if (state.overlayOpen) {
                StageSheet(state, actions)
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
                            (barX * spanX).toInt(),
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
    // One each: the part shown glides between the whole row and a cell, as
    // one move of the whole screen (slow spatial spring).
    val target = state.crop
    val cropL by animateFloatAsState(target[0], Motion.slowSpatial(), label = "cropL")
    val cropT by animateFloatAsState(target[1], Motion.slowSpatial(), label = "cropT")
    val cropR by animateFloatAsState(target[2], Motion.slowSpatial(), label = "cropR")
    val cropB by animateFloatAsState(target[3], Motion.slowSpatial(), label = "cropB")
    val partW = (cropR - cropL).coerceAtLeast(0.05f)
    val partH = (cropB - cropT).coerceAtLeast(0.05f)

    BoxWithConstraints(
        modifier = Modifier.fillMaxSize(),
        contentAlignment = Alignment.Center
    ) {
        val fitted = if (size == null) {
            Modifier.fillMaxSize()
        } else {
            // The zoom of this device (input/StageZoom): larger than the stage, centred, moved by the pan.
            // The part shown (the whole picture, or the own cell) fits the stage at zoom 1.
            val scale = minOf(
                maxWidth.value / (size.first * partW),
                maxHeight.value / (size.second * partH)
            ) * state.zoom
            val pictureW = size.first * scale
            val pictureH = size.second * scale
            Modifier
                .requiredSize(
                    width = pictureW.dp,
                    height = pictureH.dp
                )
                .offset {
                    // The centre of the part shown at the centre of the stage.
                    IntOffset(
                        (state.panX + (0.5f - (cropL + cropR) / 2f) * pictureW.dp.toPx()).roundToInt(),
                        (state.panY + (0.5f - (cropT + cropB) / 2f) * pictureH.dp.toPx()).roundToInt()
                    )
                }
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

        // Outside the part shown the stage stays black: the other screens of the row are not drawn.
        val cropped = cropL > 0.001f || cropT > 0.001f || cropR < 0.999f || cropB < 0.999f
        if (size != null && cropped) {
            Canvas(Modifier.fillMaxSize()) {
                val scale = minOf(this.size.width / (size.first * partW), this.size.height / (size.second * partH)) * state.zoom
                val w = size.first * partW * scale
                val h = size.second * partH * scale
                val cx = this.size.width / 2f + state.panX
                val cy = this.size.height / 2f + state.panY
                val left = (cx - w / 2f).coerceIn(0f, this.size.width)
                val right = (cx + w / 2f).coerceIn(0f, this.size.width)
                val top = (cy - h / 2f).coerceIn(0f, this.size.height)
                val bottom = (cy + h / 2f).coerceIn(0f, this.size.height)
                drawRect(Color.Black, Offset.Zero, Size(this.size.width, top))
                drawRect(Color.Black, Offset(0f, bottom), Size(this.size.width, this.size.height - bottom))
                drawRect(Color.Black, Offset(0f, top), Size(left, bottom - top))
                drawRect(Color.Black, Offset(right, top), Size(this.size.width - right, bottom - top))
            }
        }
    }
}

/**
 * One each: the own screen is being found (the PC is still adding it to
 * the row). A shape that breathes between two Material shapes and turns,
 * a ring that spreads, three dots, and what is happening, in words.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun PreparingCell(state: HomeState) {
    val pc = state.current?.name?.ifEmpty { null } ?: "The other device"
    val speed = Motion.ambient()
    val loop = rememberInfiniteTransition(label = "preparing")
    val morph = remember { Morph(MaterialShapes.Cookie9Sided, MaterialShapes.SoftBurst) }
    val breathe by loop.animateFloat(
        0f, 1f,
        infiniteRepeatable(tween((1400 / speed).toInt(), easing = FastOutSlowInEasing), RepeatMode.Reverse),
        label = "breathe"
    )
    val turn by loop.animateFloat(0f, 360f, infiniteRepeatable(tween((7000 / speed).toInt())), label = "turn")
    val ring by loop.animateFloat(0f, 1f, infiniteRepeatable(tween((2200 / speed).toInt())), label = "ring")
    val tone = MaterialTheme.colorScheme
    Box(
        Modifier
            .fillMaxSize()
            .background(Color(0xFF0E1113)),
        contentAlignment = Alignment.Center
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Box(Modifier.size(168.dp), contentAlignment = Alignment.Center) {
                // The ring that spreads and fades.
                Box(
                    Modifier
                        .size(120.dp)
                        .graphicsLayer {
                            val k = 1f + 0.4f * ring
                            scaleX = k
                            scaleY = k
                            alpha = (1f - ring) * 0.35f
                        }
                        .border(2.dp, tone.primary, CircleShape)
                )
                Box(
                    Modifier
                        .size(120.dp)
                        .background(tone.primaryContainer, MorphShape(morph, breathe, turn))
                )
                Icon(
                    Icons.Rounded.AddToQueue,
                    contentDescription = null,
                    tint = tone.onPrimaryContainer,
                    modifier = Modifier.size(46.dp)
                )
            }
            Text(
                "Getting your screen ready",
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.SemiBold,
                color = Color.White
            )
            Text(
                "$pc is making a screen just for this device",
                style = MaterialTheme.typography.bodyMedium,
                color = Color.White.copy(alpha = 0.72f),
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(horizontal = 40.dp)
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(top = 4.dp)) {
                for (i in 0 until 3) {
                    val lift by loop.animateFloat(
                        0f, 1f,
                        infiniteRepeatable(tween((520 / speed).toInt(), easing = FastOutSlowInEasing), RepeatMode.Reverse, StartOffset((160 * i / speed).toInt())),
                        label = "dot$i"
                    )
                    Box(
                        Modifier
                            .size(8.dp)
                            .graphicsLayer {
                                translationY = -6.dp.toPx() * lift
                                alpha = 0.45f + 0.55f * lift
                            }
                            .background(tone.primary, CircleShape)
                    )
                }
            }
        }
    }
}

/**
 * One each: the whole row of screens, each with its number, the own one
 * marked; a tap shows that one (the stage glides into it), Show all keeps
 * the whole picture. What is picked is kept for this row of this PC.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun CellPicker(state: HomeState, actions: StageActions) {
    val size = state.video ?: return
    val k = state.cells
    val touch = rememberAppHaptics()
    val current = state.cellChoice ?: state.ownCell
    BoxWithConstraints(
        Modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.28f))
    ) {
        // Where the stage draws the whole picture at zoom 1 (the overview never zooms).
        val scale = minOf(maxWidth.value / size.first, maxHeight.value / size.second)
        val pw = size.first * scale
        val ph = size.second * scale
        val left = (maxWidth.value - pw) / 2f
        val top = (maxHeight.value - ph) / 2f
        val cw = pw / k
        for (i in 0 until k) {
            CellCard(
                number = i + 1,
                own = i == state.ownCell,
                current = i == current,
                order = i,
                modifier = Modifier
                    .offset(x = (left + i * cw).dp, y = top.dp)
                    .size(width = cw.dp, height = ph.dp)
            ) {
                touch.confirm()
                actions.pickCell(i)
            }
        }
        Surface(
            shape = CircleShape,
            color = MaterialTheme.colorScheme.surfaceContainerHighest.copy(alpha = 0.95f),
            contentColor = MaterialTheme.colorScheme.onSurface,
            modifier = Modifier
                .align(Alignment.TopCenter)
                .safeDrawingPadding()
                .padding(top = 16.dp)
        ) {
            Row(Modifier.padding(horizontal = 18.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Rounded.ViewWeek, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text("${state.current?.name?.ifEmpty { null } ?: "This PC"} has $k screens: pick yours", style = MaterialTheme.typography.titleSmall)
            }
        }
        Row(
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .safeDrawingPadding()
                .padding(bottom = 20.dp)
        ) {
            FilledTonalButton(onClick = { touch.tap(); actions.pickCell(-1) }) {
                Icon(Icons.Rounded.FitScreen, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text("Show all $k")
            }
            Button(onClick = { touch.tap(); actions.closeCells() }) { Text("Back") }
        }
    }
}

/** One screen of the row in the overview: its frame, its number in a shape, and "This device" on the own one. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun CellCard(number: Int, own: Boolean, current: Boolean, order: Int, modifier: Modifier, onClick: () -> Unit) {
    val press = remember { MutableInteractionSource() }
    val pressed by press.collectIsPressedAsState()
    var shown by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(70L * order)
        shown = true
    }
    val grow by animateFloatAsState(if (!shown) 0.86f else if (pressed) 0.95f else 1f, Motion.fastSpatial(), label = "cellGrow")
    val fade by animateFloatAsState(if (shown) 1f else 0f, Motion.defaultEffects(), label = "cellFade")
    val tone = MaterialTheme.colorScheme
    val (frame, badge, ink) = when {
        own -> Triple(tone.primary, tone.primary, tone.onPrimary)
        current -> Triple(tone.tertiary, tone.tertiary, tone.onTertiary)
        else -> Triple(Color.White.copy(alpha = 0.75f), tone.surfaceContainerHighest, tone.onSurface)
    }
    Box(
        modifier
            .padding(6.dp)
            .graphicsLayer {
                scaleX = grow
                scaleY = grow
                alpha = fade
            }
            .border(if (own || current) 3.dp else 2.dp, frame, RoundedCornerShape(18.dp))
            .clickable(interactionSource = press, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Box(
                Modifier
                    .size(56.dp)
                    .background(badge, PolygonShape(if (own) MaterialShapes.Cookie9Sided else MaterialShapes.Circle)),
                contentAlignment = Alignment.Center
            ) {
                Text("$number", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, color = ink)
            }
            if (own) {
                Surface(shape = CircleShape, color = tone.primaryContainer, contentColor = tone.onPrimaryContainer) {
                    Text("This device", style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(horizontal = 12.dp, vertical = 5.dp))
                }
            }
        }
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
            if (state.noPicture != null) "No picture from this device" else "Waiting for the first picture",
            style = MaterialTheme.typography.titleMedium,
            color = Color.White
        )
        state.current?.name?.let {
            Text(it, style = MaterialTheme.typography.bodyMedium, color = Color.White.copy(alpha = 0.7f))
        }
        state.noPicture?.let {
            Text(
                it,
                style = MaterialTheme.typography.bodySmall,
                color = Color.White.copy(alpha = 0.8f),
                textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                modifier = Modifier.padding(horizontal = 32.dp)
            )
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

/**
 * Chips over the picture. While this device controls, the band "you are
 * controlling the screen of <name>" is always there (section 40.3); while
 * a request of control waits, the code the other person types. Tapping
 * opens the details.
 */
@Composable
private fun StageNotes(state: HomeState, onCells: () -> Unit, onOpen: () -> Unit) {
    val name = state.current?.name?.ifEmpty { null } ?: "the other device"
    val code = state.controlCode
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        CellChip(state, onCells)
        if (!state.controlling && code != null && state.controlAsking) {
            StageChip(Icons.Rounded.HourglassTop, "code for the control: ${"%03d".format(code)}", MaterialTheme.colorScheme.tertiaryContainer, MaterialTheme.colorScheme.onTertiaryContainer, onOpen)
        }
        ControlNoteChip(state, onOpen)
        // Section 40.3: in the frame, never inside the picture.
        AnimatedVisibility(visible = state.controlling && state.videoLate) {
            StageChip(Icons.Rounded.Pause, "video late: commands paused", MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer, onOpen)
        }
        AnimatedVisibility(visible = (state.rxStats?.level ?: 0) >= 2) {
            StageChip(Icons.Rounded.Pause, "The network is struggling", MaterialTheme.colorScheme.surfaceContainerHigh, MaterialTheme.colorScheme.onSurface, onOpen)
        }
    }
}

/**
 * The band of section 40.3 while this device controls: "you are
 * controlling the screen of <name>", in a thin strip of its own above the
 * picture, so that it is always there without covering anything of the
 * other screen. Tapping it opens the details, where control is given back.
 */
@Composable
private fun ControlBand(state: HomeState, onOpen: () -> Unit) {
    val name = state.current?.name?.ifEmpty { null } ?: "the other device"
    AnimatedVisibility(visible = state.controlling) {
        Surface(
            onClick = onOpen,
            color = Color(0xFF16161A),
            contentColor = Color.White.copy(alpha = 0.92f),
            modifier = Modifier.fillMaxWidth()
        ) {
            Row(
                modifier = Modifier
                    .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                    .height(BAND_HEIGHT),
                horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Box(Modifier.size(7.dp).background(MaterialTheme.colorScheme.error, CircleShape))
                Spacer(Modifier.width(8.dp))
                Text(
                    "you are controlling the screen of $name",
                    style = MaterialTheme.typography.labelMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

/**
 * One each: which screen of the row is shown, for 6 s after it changes;
 * a tap opens the overview. The bar keeps the way to it afterwards.
 */
@Composable
private fun CellChip(state: HomeState, onOpen: () -> Unit) {
    val k = state.cells
    val c = state.shownCell
    var shown by remember(k, c, state.ownCell) { mutableStateOf(k >= 2) }
    LaunchedEffect(k, c, state.ownCell) {
        if (k >= 2) {
            delay(6_000)
            shown = false
        }
    }
    val text = when {
        c < 0 -> "All $k screens: tap to pick yours"
        c == state.ownCell -> "Your screen, ${c + 1} of $k"
        else -> "Screen ${c + 1} of $k"
    }
    AnimatedVisibility(visible = shown && k >= 2 && !state.cellSettling && !state.cellPicker) {
        StageChip(Icons.Rounded.ViewWeek, text, MaterialTheme.colorScheme.primaryContainer, MaterialTheme.colorScheme.onPrimaryContainer, onOpen)
    }
}

/** What came of the last request of control, over the picture for 8 s; the details keep it. */
@Composable
private fun ControlNoteChip(state: HomeState, onOpen: () -> Unit) {
    val note = state.controlNote
    var shown by remember(note) { mutableStateOf(note != null) }
    LaunchedEffect(note) {
        if (note != null) {
            delay(8_000)
            shown = false
        }
    }
    AnimatedVisibility(visible = shown && note != null && !state.controlAsking) {
        StageChip(Icons.Rounded.Mouse, "no control: tap for why", MaterialTheme.colorScheme.secondaryContainer, MaterialTheme.colorScheme.onSecondaryContainer, onOpen)
    }
}

/** The time of the boot clock, again every second, for the countdowns of control. */
@Composable
private fun rememberClock(): Long {
    val now by produceState(android.os.SystemClock.elapsedRealtime()) {
        while (true) {
            delay(1_000)
            value = android.os.SystemClock.elapsedRealtime()
        }
    }
    return now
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
 * The details, in a sheet from the bottom: who this is and whether this
 * device only watches or controls (section 40.3), how the session is
 * doing, control, the sound, and the way out.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun StageSheet(state: HomeState, actions: StageActions) {
    val touch = rememberAppHaptics()
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val stats = state.rxStats
    val name = state.current?.name?.ifEmpty { null } ?: "the other device"
    ModalBottomSheet(onDismissRequest = { state.overlayOpen = false }, sheetState = sheet) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = 24.dp, end = 24.dp, bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    Modifier
                        .size(52.dp)
                        .background(MaterialTheme.colorScheme.primaryContainer, PolygonShape(MaterialShapes.Cookie9Sided)),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        name.take(1).uppercase(),
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.Bold,
                        color = MaterialTheme.colorScheme.onPrimaryContainer
                    )
                }
                Spacer(Modifier.width(16.dp))
                Column(Modifier.weight(1f)) {
                    Text(
                        name,
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(8.dp).background(levelColour(stats?.level ?: 1), CircleShape))
                        Spacer(Modifier.width(6.dp))
                        Text(
                            if (state.controlling) "you are controlling" else "only watching",
                            style = MaterialTheme.typography.bodyMedium,
                            color = if (state.controlling) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
                Surface(
                    shape = CircleShape,
                    color = MaterialTheme.colorScheme.secondaryContainer,
                    contentColor = MaterialTheme.colorScheme.onSecondaryContainer
                ) {
                    Row(Modifier.padding(horizontal = 10.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Rounded.VerifiedUser, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text(if (state.current?.guest == true) "Guest" else "Paired", style = MaterialTheme.typography.labelMedium)
                    }
                }
            }

            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Metric("delay", stats?.let { "${it.rttMs} ms" } ?: "-", Modifier.weight(1f), warn = (stats?.rttMs ?: 0) > 120)
                Metric("loss", stats?.let { "%.1f%%".format(it.lossPercent) } ?: "-", Modifier.weight(1f), warn = (stats?.lossPercent ?: 0.0) > 1.0)
                Metric("picture", state.video?.let { "${it.first}x${it.second}" } ?: "none", Modifier.weight(1.3f))
            }

            ControlCard(state, actions, name)

            state.audio?.let { audio ->
                Surface(
                    shape = RoundedCornerShape(24.dp),
                    color = MaterialTheme.colorScheme.surfaceContainerHigh,
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Row(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(
                            if (state.muted) Icons.Rounded.MusicOff else Icons.Rounded.MusicNote,
                            contentDescription = null,
                            modifier = Modifier.size(20.dp)
                        )
                        Spacer(Modifier.width(12.dp))
                        Column(Modifier.weight(1f)) {
                            Text("Sound", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            Text(
                                audio,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        Spacer(Modifier.width(12.dp))
                        Switch(
                            checked = !state.muted,
                            onCheckedChange = { on -> touch.toggle(on); actions.mute(!on) }
                        )
                    }
                }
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

            Button(
                onClick = { touch.reject(); state.overlayOpen = false; actions.leave() },
                shape = RoundedCornerShape(20.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = MaterialTheme.colorScheme.errorContainer,
                    contentColor = MaterialTheme.colorScheme.onErrorContainer
                ),
                modifier = Modifier.fillMaxWidth().height(52.dp)
            ) {
                Icon(Icons.Rounded.LinkOff, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text("Disconnect")
            }
        }
    }
}

/**
 * Control in the sheet: ask for it, the code while the request waits,
 * give it back (sections 31.2 and 40.3), or why it cannot be asked.
 */
@Composable
private fun ControlCard(state: HomeState, actions: StageActions, name: String) {
    val touch = rememberAppHaptics()
    val now = rememberClock()
    val code = state.controlCode
    val asking = state.controlAsking && code != null
    val pausedFor = ((state.controlPauseUntil - now + 999) / 1000).coerceAtLeast(0)
    val title = when {
        state.controlling -> "You are controlling"
        asking -> "Waiting for a yes"
        state.controlPossible -> "Control"
        else -> "Control is not available"
    }
    Surface(
        shape = RoundedCornerShape(24.dp),
        color = if (state.controlling) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.surfaceContainerHigh,
        contentColor = if (state.controlling) MaterialTheme.colorScheme.onErrorContainer else MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Rounded.Mouse, contentDescription = null, modifier = Modifier.size(20.dp))
                Spacer(Modifier.width(12.dp))
                Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            }
            val note = state.controlNote
            if (note != null && !state.controlling && !asking) {
                Surface(
                    shape = RoundedCornerShape(14.dp),
                    color = MaterialTheme.colorScheme.secondaryContainer,
                    contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Text(note, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(12.dp))
                }
            }
            when {
                state.controlling -> {
                    Text(
                        "What you touch goes to $name. WFSS never asks you for a password inside the remote screen.",
                        style = MaterialTheme.typography.bodySmall
                    )
                    Button(
                        onClick = { touch.reject(); actions.releaseControl() },
                        colors = ButtonDefaults.buttonColors(
                            containerColor = MaterialTheme.colorScheme.error,
                            contentColor = MaterialTheme.colorScheme.onError
                        )
                    ) { Text("Give control back") }
                }
                asking -> {
                    CodeDigits(code ?: 0)
                    val left = (30 - (now - state.controlAskedAt) / 1000).coerceAtLeast(0)
                    Text(
                        "The person on $name types these three digits there, within about $left s: " +
                            "after 30 s without an answer the request counts as a no.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    OutlinedButton(onClick = { touch.tap(); actions.releaseControl() }) { Text("Cancel the request") }
                }
                state.controlPossible -> {
                    Text(
                        if (pausedFor > 0) {
                            "$name most likely refuses the requests of this device for $pausedFor s more, after the last no. " +
                                "On $name, the page of this device has \"accept the requests again\"."
                        } else {
                            "Ask, then the person on $name types the code shown here within 30 s, unless $name lets this device in " +
                                "without confirmation. A grant lasts 30 minutes, or what $name chose."
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    Button(onClick = { touch.confirm(); actions.askControl() }) {
                        Icon(Icons.Rounded.Mouse, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(8.dp))
                        Text(if (pausedFor > 0) "Ask anyway" else "Ask for control")
                    }
                }
                !state.wantsInput -> Text(
                    "Turn on Control under How to watch, then watch again.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                else -> Text(
                    "$name does not offer control in this session. On a PC: Settings > Access, then Devices > this device > " +
                        "Control this PC, then Stop and Start the sharing.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
        }
    }
}

/** The three digits of a request of control, one box each. */
@Composable
private fun CodeDigits(code: Int) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        "%03d".format(code).forEach { digit ->
            Surface(
                shape = RoundedCornerShape(14.dp),
                color = MaterialTheme.colorScheme.tertiaryContainer,
                contentColor = MaterialTheme.colorScheme.onTertiaryContainer
            ) {
                Text(
                    digit.toString(),
                    style = MaterialTheme.typography.headlineMedium,
                    fontWeight = FontWeight.Bold,
                    fontFamily = FontFamily.Monospace,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp)
                )
            }
        }
    }
}

@Composable
private fun Metric(label: String, value: String, modifier: Modifier = Modifier, warn: Boolean = false) {
    Surface(
        shape = RoundedCornerShape(18.dp),
        color = if (warn) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.surfaceContainerHigh,
        contentColor = if (warn) MaterialTheme.colorScheme.onErrorContainer else MaterialTheme.colorScheme.onSurface,
        modifier = modifier
    ) {
        Column(Modifier.padding(horizontal = 12.dp, vertical = 10.dp)) {
            Text(value, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, fontFamily = FontFamily.Monospace, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
    }
}

/**
 * The bar over the picture: a small pill moved by its handle, which goes
 * to the nearest side when let go and fades after a few seconds without a
 * touch, so that it stays out of the way of the trackpad. Folded, it is
 * the handle with how the session is doing and the button that opens it;
 * open, control (ask, the code, or controlling), the keyboard and the mode
 * of the pointer while controlling, the whole picture while zoomed, and
 * the details. Everything else is in the details.
 */
@Composable
private fun Bar(state: HomeState, actions: StageActions, room: IntSize, barSize: IntSize) {
    val touch = rememberAppHaptics()
    val open = state.barExpanded
    var pokes by remember { mutableStateOf(0) }
    var awake by remember { mutableStateOf(true) }
    LaunchedEffect(pokes, open, state.controlAsking, state.controlling) {
        awake = true
        delay(3_500)
        awake = false
    }
    val alpha by animateFloatAsState(
        targetValue = if (awake || state.controlAsking) 1f else 0.38f,
        animationSpec = tween(if (awake) 150 else 900),
        label = "barAlpha"
    )
    val poke: () -> Unit = { pokes += 1 }
    Surface(
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surfaceContainerHighest.copy(alpha = 0.94f),
        contentColor = MaterialTheme.colorScheme.onSurface,
        shadowElevation = 4.dp,
        modifier = Modifier.graphicsLayer { this.alpha = alpha }
    ) {
        Row(
            modifier = Modifier.padding(3.dp).animateContentSize(),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Box(
                modifier = Modifier
                    .size(BAR_BUTTON)
                    .pointerInput(room, barSize) {
                        detectDragGestures(
                            onDragStart = {
                                poke()
                                touch.gestureStart()
                            },
                            onDragEnd = {
                                // To the nearest side, where it covers the least.
                                state.barX = if (state.barX < 0.5f) 0f else 1f
                                touch.gestureEnd()
                                actions.barMoved(state.barX, state.barY)
                                poke()
                            }
                        ) { change, delta ->
                            change.consume()
                            val spanX = (room.width - barSize.width).coerceAtLeast(1)
                            val spanY = (room.height - barSize.height).coerceAtLeast(1)
                            state.barX = (state.barX + delta.x / spanX).coerceIn(0f, 1f)
                            state.barY = (state.barY + delta.y / spanY).coerceIn(0f, 1f)
                        }
                    },
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    Icons.Filled.DragIndicator,
                    contentDescription = "Move the bar",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(18.dp)
                )
                Box(
                    Modifier
                        .align(Alignment.BottomEnd)
                        .padding(end = 5.dp, bottom = 5.dp)
                        .size(8.dp)
                        .background(levelColour(state.rxStats?.level ?: 1), CircleShape)
                )
            }
            if (open) {
                BarControl(state, actions, poke)
                if (state.inputLive) {
                    BarButton(Icons.Filled.Keyboard, "Keyboard", active = state.keyboardOpen) {
                        poke()
                        actions.toggleKeyboard()
                    }
                    BarButton(
                        if (state.pointer == Pointer.Trackpad) Icons.Filled.Mouse else Icons.Filled.TouchApp,
                        if (state.pointer == Pointer.Trackpad) "Pointer: touchpad" else "Pointer: the finger"
                    ) {
                        poke()
                        actions.togglePointer()
                    }
                }
                if (state.cells >= 2) {
                    BarButton(Icons.Rounded.ViewWeek, "The screens of the other device", active = state.cellPicker) {
                        poke()
                        actions.openCells()
                    }
                }
                if (state.zoom > 1f) {
                    BarButton(Icons.Rounded.FitScreen, "The whole picture") {
                        poke()
                        actions.zoomReset()
                    }
                }
                BarButton(Icons.Filled.Info, "Details") {
                    poke()
                    state.overlayOpen = true
                }
            }
            BarButton(
                if (open) Icons.Rounded.Close else Icons.Filled.Tune,
                if (open) "Fold the bar" else "Open the bar",
                active = !open
            ) {
                poke()
                state.barExpanded = !open
            }
        }
    }
}

/** Control in the bar: ask for it, the code while the request waits, or the mark of control. */
@Composable
private fun BarControl(state: HomeState, actions: StageActions, poke: () -> Unit) {
    val touch = rememberAppHaptics()
    val code = state.controlCode
    when {
        state.controlling -> Surface(
            onClick = {
                touch.tap()
                poke()
                state.overlayOpen = true
            },
            shape = CircleShape,
            color = MaterialTheme.colorScheme.error,
            contentColor = MaterialTheme.colorScheme.onError,
            modifier = Modifier.size(BAR_BUTTON)
        ) {
            Box(contentAlignment = Alignment.Center) {
                Icon(Icons.Rounded.Mouse, contentDescription = "You are controlling: details", modifier = Modifier.size(20.dp))
            }
        }
        state.controlAsking && code != null -> Surface(
            onClick = {
                touch.tap()
                poke()
                state.overlayOpen = true
            },
            shape = CircleShape,
            color = MaterialTheme.colorScheme.tertiaryContainer,
            contentColor = MaterialTheme.colorScheme.onTertiaryContainer,
            modifier = Modifier.height(BAR_BUTTON)
        ) {
            Row(Modifier.fillMaxHeight().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Rounded.HourglassTop, contentDescription = null, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(6.dp))
                Text("%03d".format(code), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, fontFamily = FontFamily.Monospace)
            }
        }
        state.controlPossible -> BarButton(Icons.Rounded.Mouse, "Ask for control") {
            touch.confirm()
            poke()
            actions.askControl()
        }
        else -> {}
    }
}

/** A round button of the bar; [active] fills it. */
@Composable
private fun BarButton(icon: ImageVector, label: String, active: Boolean = false, onClick: () -> Unit) {
    val touch = rememberAppHaptics()
    Surface(
        onClick = {
            touch.tap()
            onClick()
        },
        shape = CircleShape,
        color = if (active) MaterialTheme.colorScheme.primary else Color.Transparent,
        contentColor = if (active) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.size(BAR_BUTTON)
    ) {
        Box(contentAlignment = Alignment.Center) {
            Icon(icon, contentDescription = label, modifier = Modifier.size(20.dp))
        }
    }
}

/**
 * The row of keys above the soft keyboard: the modifiers, armed for the
 * next key (a tap arms, a second tap disarms), the keys a phone keyboard
 * does not have, and a few shortcuts. It scrolls sideways.
 */
@Composable
private fun KeysRow(state: HomeState, actions: StageActions) {
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.97f),
        contentColor = MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.fillMaxWidth()
    ) {
        Row(
            modifier = Modifier
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 8.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            ModifierKey("Ctrl", Vk.CONTROL, state, actions)
            ModifierKey("Alt", Vk.ALT, state, actions)
            ModifierKey("Shift", Vk.SHIFT, state, actions)
            ModifierKey("Super", Vk.WINDOWS, state, actions)
            RowKey("Esc") { actions.keyTap(Vk.ESCAPE) }
            RowKey("Tab") { actions.keyTap(Vk.TAB) }
            RowIconKey(Icons.AutoMirrored.Rounded.KeyboardArrowLeft, "Left") { actions.keyTap(Vk.LEFT) }
            RowIconKey(Icons.Rounded.KeyboardArrowUp, "Up") { actions.keyTap(Vk.UP) }
            RowIconKey(Icons.Rounded.KeyboardArrowDown, "Down") { actions.keyTap(Vk.DOWN) }
            RowIconKey(Icons.AutoMirrored.Rounded.KeyboardArrowRight, "Right") { actions.keyTap(Vk.RIGHT) }
            RowKey("Home") { actions.keyTap(Vk.HOME) }
            RowKey("End") { actions.keyTap(Vk.END) }
            RowKey("PgUp") { actions.keyTap(Vk.PAGE_UP) }
            RowKey("PgDn") { actions.keyTap(Vk.PAGE_DOWN) }
            RowKey("Del") { actions.keyTap(Vk.DELETE) }
            for (n in 1..12) RowKey("F$n") { actions.keyTap(Vk.F1 + n - 1) }
            RowKey("Copy", tonal = true) { actions.shortcut(Shortcut.COPY) }
            RowKey("Paste", tonal = true) { actions.shortcut(Shortcut.PASTE) }
            RowKey("Cut", tonal = true) { actions.shortcut(Shortcut.CUT) }
            RowKey("Undo", tonal = true) { actions.shortcut(Shortcut.UNDO) }
            RowKey("Select all", tonal = true) { actions.shortcut(Shortcut.SELECT_ALL) }
            RowKey("Alt+Tab", tonal = true) { actions.shortcut(Shortcut.SWITCH_WINDOW) }
        }
    }
}

@Composable
private fun ModifierKey(label: String, vk: Int, state: HomeState, actions: StageActions) {
    val touch = rememberAppHaptics()
    val on = vk in state.modifiers
    Surface(
        onClick = {
            touch.toggle(!on)
            actions.toggleModifier(vk)
        },
        shape = RoundedCornerShape(12.dp),
        color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceContainerHighest,
        contentColor = if (on) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.height(40.dp)
    ) {
        Box(Modifier.fillMaxHeight().padding(horizontal = 14.dp), contentAlignment = Alignment.Center) {
            Text(label, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold)
        }
    }
}

@Composable
private fun RowKey(label: String, tonal: Boolean = false, onClick: () -> Unit) {
    val touch = rememberAppHaptics()
    Surface(
        onClick = {
            touch.tap()
            onClick()
        },
        shape = RoundedCornerShape(12.dp),
        color = if (tonal) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainerHighest,
        contentColor = if (tonal) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.height(40.dp)
    ) {
        Box(Modifier.fillMaxHeight().padding(horizontal = 14.dp), contentAlignment = Alignment.Center) {
            Text(label, style = MaterialTheme.typography.labelLarge)
        }
    }
}

@Composable
private fun RowIconKey(icon: ImageVector, label: String, onClick: () -> Unit) {
    val touch = rememberAppHaptics()
    Surface(
        onClick = {
            touch.tap()
            onClick()
        },
        shape = RoundedCornerShape(12.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHighest,
        modifier = Modifier.size(width = 44.dp, height = 40.dp)
    ) {
        Box(contentAlignment = Alignment.Center) {
            Icon(icon, contentDescription = label, modifier = Modifier.size(22.dp))
        }
    }
}

private val BAND_HEIGHT = 24.dp
private val BAR_BUTTON = 38.dp
