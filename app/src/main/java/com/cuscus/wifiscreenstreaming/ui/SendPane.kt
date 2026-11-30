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

import android.os.Build
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AspectRatio
import androidx.compose.material.icons.rounded.Cast
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.GppMaybe
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.HighQuality
import androidx.compose.material.icons.rounded.HourglassEmpty
import androidx.compose.material.icons.rounded.HowToReg
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Key
import androidx.compose.material.icons.rounded.Lan
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Movie
import androidx.compose.material.icons.rounded.NetworkCheck
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.Public
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material.icons.rounded.StopCircle
import androidx.compose.material.icons.rounded.Timer
import androidx.compose.material.icons.rounded.VerifiedUser
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material.icons.rounded.Warning
import androidx.compose.material.icons.rounded.WifiOff
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.cuscus.wifiscreenstreaming.PairRequest
import com.cuscus.wifiscreenstreaming.WatchRequest
import com.cuscus.wifiscreenstreaming.core.WfssProfile
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/*
 * Module: ui/send (Android)
 *
 * The sending half of the home screen: sharing this device's screen.
 *  - Before: what will happen, who may watch, sound and codec, one large
 *    button. Android's own dialog asks what to share; nothing is captured
 *    until a device connects.
 *  - During: who is watching and whether it is paired, what is being sent,
 *    where to connect from, the pairing (a PIN shown once, then a code to
 *    compare), and a clear way to stop.
 *  - The two questions sharing may ask (a device that never paired wants
 *    to watch; a device that typed the PIN wants to be remembered). Each says
 *    who asks and what a yes allows, puts No first, and takes no yes in its
 *    first moment on screen.
 */

/** The value of "who may watch", with its meaning, shared with the settings. */
fun watchOptions(): List<Option<String>> = listOf(
    Option("paired", "Paired devices only", Icons.Rounded.Lock, "Nobody else can watch, ever."),
    Option("ask", "Ask me", Icons.Rounded.HowToReg, "Others after you say yes here, one at a time, never while a PIN is on screen."),
    Option("open", "Anyone on this network", Icons.Rounded.Public, "Without asking. Not recommended.", risky = true)
)

/** The three profiles, shared with the settings. */
fun profileOptions(): List<Option<String>> = WfssProfile.entries.map { Option(it.key, it.label, detail = it.hint) }

@Composable
fun SendPane(state: HomeState, actions: HomeActions) {
    val rise = Motion.defaultSpatial<IntOffset>()
    AnimatedContent(
        targetState = state.castRunning,
        transitionSpec = {
            (fadeIn(Motion.defaultEffects()) + slideInVertically(rise) { it / 6 }) togetherWith
                (fadeOut(Motion.fastEffects()) + slideOutVertically(rise) { -it / 8 }) using
                SizeTransform(clip = false)
        },
        label = "send"
    ) { running ->
        if (running) SendLive(state, actions) else SendIntro(state, actions)
    }
}

// ----------------------------------------------------------------------
// Before sharing
// ----------------------------------------------------------------------

@Composable
private fun SendIntro(state: HomeState, actions: HomeActions) {
    val touch = rememberAppHaptics()
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Panel {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Overline("What happens")
                Step(1, Icons.Rounded.Cast, "Android asks what to share", "The whole screen or a single app, in its own dialog.")
                Step(2, Icons.Rounded.VisibilityOff, "Nothing is captured yet", "Only once a device connects, and only while it watches.")
                Step(3, Icons.Rounded.Notifications, "A notification stays up", "The whole time, with a button to stop.")
            }
        }

        Panel {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Overline("Who may watch")
                ChoiceList(
                    options = watchOptions(),
                    selected = state.txWatch,
                    onChange = { actions.setting("txWatch", it) }
                )
                Text(
                    "Nobody can control this device: watching only.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 4.dp)
                )
            }
        }

        Panel {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Overline("What to send")
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    val canSound = Build.VERSION.SDK_INT >= 29
                    ToggleTile(
                        icon = Icons.Rounded.GraphicEq,
                        title = "Sound",
                        detail = when {
                            !canSound -> "Needs Android 10"
                            state.txSound -> "What this device plays. Not encrypted by WFAS."
                            else -> "Picture only"
                        },
                        checked = state.txSound && canSound,
                        enabled = canSound,
                        onChange = { actions.setting("txSound", it) },
                        modifier = Modifier.weight(1f)
                    )
                    ToggleTile(
                        icon = Icons.Rounded.HighQuality,
                        title = "H.265",
                        detail = if (state.txHevc) "Less bandwidth, where both devices have it" else "H.264, works everywhere",
                        checked = state.txHevc,
                        onChange = { actions.setting("txHevc", it) },
                        modifier = Modifier.weight(1f)
                    )
                }
                Text("When the network is tight", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(start = 4.dp, top = 4.dp))
                SegmentedChoice(
                    options = profileOptions().map { it.copy(detail = null) },
                    selected = state.txProfile,
                    onChange = { actions.setting("txProfile", it) }
                )
                AnimatedContent(
                    targetState = WfssProfile.named(state.txProfile).hint,
                    transitionSpec = { fadeIn(Motion.defaultEffects()) togetherWith fadeOut(Motion.fastEffects()) using SizeTransform(clip = false) },
                    label = "profileHint"
                ) { hint ->
                    Text(
                        hint.replaceFirstChar { it.uppercase() } + ".",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = 4.dp)
                    )
                }
            }
        }

        Note(state.castNote)

        BigButton(
            text = "Start sharing",
            icon = Icons.Rounded.Cast,
            onClick = {
                touch.confirm()
                actions.share()
            }
        )
    }
}

/** One numbered step: the number sits on a cookie, the icon tells what it is about. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Step(number: Int, icon: ImageVector, title: String, detail: String) {
    val appear = remember { Animatable(0f) }
    val spring = Motion.defaultSpatial<Float>()
    LaunchedEffect(Unit) {
        delay(70L * number)
        appear.animateTo(1f, spring)
    }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.graphicsLayer {
            alpha = appear.value.coerceIn(0f, 1f)
            translationX = (1f - appear.value) * 40f
        }
    ) {
        Box(contentAlignment = Alignment.Center) {
            ShapeIcon(
                icon,
                MaterialTheme.colorScheme.secondaryContainer,
                MaterialTheme.colorScheme.onSecondaryContainer,
                shape = MaterialShapes.Cookie6Sided,
                size = 44.dp
            )
            Box(
                modifier = Modifier
                    .size(18.dp)
                    .align(Alignment.BottomEnd)
                    .background(MaterialTheme.colorScheme.secondary, CircleShape),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    "$number",
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.Black,
                    color = MaterialTheme.colorScheme.onSecondary
                )
            }
        }
        Column(Modifier.padding(start = 14.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun Note(text: String) {
    AnimatedVisibility(
        visible = text.isNotBlank(),
        enter = expandVertically(Motion.defaultSpatial()) + fadeIn(),
        exit = shrinkVertically(Motion.defaultSpatial()) + fadeOut()
    ) {
        Panel(color = MaterialTheme.colorScheme.surfaceContainerHigh, corner = 20.dp) {
            Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Rounded.Info, contentDescription = null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(20.dp))
                Spacer(Modifier.width(10.dp))
                Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

// ----------------------------------------------------------------------
// While sharing
// ----------------------------------------------------------------------

private enum class PairStage { None, Pin, Code }

private const val WAVE_MS = 1500

@Composable
private fun SendLive(state: HomeState, actions: HomeActions) {
    val touch = rememberAppHaptics()
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        ViewerCard(state)

        // The last numbers stay while the grid folds away.
        var shown by remember { mutableStateOf<CastStats?>(null) }
        LaunchedEffect(state.castLive) { state.castLive?.let { shown = it } }
        AnimatedVisibility(
            visible = state.castLive != null,
            enter = expandVertically(Motion.defaultSpatial()) + fadeIn(),
            exit = shrinkVertically(Motion.defaultSpatial()) + fadeOut()
        ) {
            shown?.let { StatsGrid(it) }
        }

        ConnectCard(state)

        PairingCard(state, actions)

        Note(state.castNote)

        BigButton(
            text = "Stop sharing",
            icon = Icons.Rounded.StopCircle,
            container = MaterialTheme.colorScheme.errorContainer,
            content = MaterialTheme.colorScheme.onErrorContainer,
            onClick = {
                touch.reject()
                actions.stopShare()
            }
        )
    }
}

/** Who is watching, with rings that spread out from the middle while somebody is. */
@Composable
private fun ViewerCard(state: HomeState) {
    val viewer = state.castViewer
    val tone = toneOf(if (viewer != null) Hue.Green else Hue.Teal)
    val rise = Motion.defaultSpatial<IntOffset>()
    Panel(color = tone.container) {
        Row(Modifier.padding(18.dp), verticalAlignment = Alignment.CenterVertically) {
            Beacon(tone, active = viewer != null)
            Column(
                Modifier
                    .weight(1f)
                    .padding(start = 16.dp)
            ) {
                AnimatedContent(
                    targetState = viewer,
                    transitionSpec = {
                        (slideInVertically(rise) { it / 2 } + fadeIn()) togetherWith
                            (slideOutVertically(rise) { -it / 2 } + fadeOut()) using SizeTransform(clip = false)
                    },
                    label = "viewer"
                ) { name ->
                    Column {
                        Text(
                            name ?: "Nobody is watching",
                            style = MaterialTheme.typography.titleLarge,
                            fontWeight = FontWeight.SemiBold,
                            color = tone.onContainer
                        )
                        Text(
                            if (name == null) {
                                "Nothing is captured until a device connects."
                            } else {
                                "Watching this screen. It cannot control anything."
                            },
                            style = MaterialTheme.typography.bodySmall,
                            color = tone.onContainer.copy(alpha = 0.8f)
                        )
                    }
                }
                AnimatedVisibility(visible = viewer != null) {
                    TrustChip(state.castViewerVerified)
                }
            }
        }
    }
}

@Composable
private fun TrustChip(verified: Boolean) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        shape = CircleShape,
        color = if (verified) scheme.tertiaryContainer else scheme.errorContainer,
        contentColor = if (verified) scheme.onTertiaryContainer else scheme.onErrorContainer,
        modifier = Modifier.padding(top = 8.dp)
    ) {
        Row(Modifier.padding(horizontal = 10.dp, vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(if (verified) Icons.Rounded.VerifiedUser else Icons.Rounded.GppMaybe, contentDescription = null, modifier = Modifier.size(16.dp))
            Spacer(Modifier.width(6.dp))
            Text(if (verified) "Paired, verified" else "Not paired", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold)
        }
    }
}

/** A shape in the middle and rings that leave it: broadcasting. Rings only while somebody watches. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Beacon(tone: Tone, active: Boolean) {
    val ambient = Motion.ambient()
    val waves = remember { List(3) { Animatable(0f) } }
    LaunchedEffect(active, ambient) {
        if (!active || ambient < 1f) {
            waves.forEach { it.snapTo(0f) }
            return@LaunchedEffect
        }
        // Three rings, a third of a period apart, each leaving the middle again and again.
        waves.forEachIndexed { index, wave ->
            launch {
                delay(WAVE_MS / 3L * index)
                while (true) {
                    wave.snapTo(0f)
                    wave.animateTo(1f, tween(WAVE_MS, easing = LinearEasing))
                }
            }
        }
    }
    Box(Modifier.size(72.dp), contentAlignment = Alignment.Center) {
        waves.forEach { wave ->
            Box(
                modifier = Modifier
                    .size(72.dp)
                    .graphicsLayer {
                        val v = wave.value
                        val grow = 0.45f + 0.55f * v
                        scaleX = grow
                        scaleY = grow
                        alpha = if (v == 0f) 0f else (1f - v) * 0.7f
                    }
                    .border(2.dp, tone.accent, CircleShape)
            )
        }
        ShapeIcon(
            if (active) Icons.Rounded.Visibility else Icons.Rounded.HourglassEmpty,
            tone.accent,
            tone.container,
            shape = if (active) MaterialShapes.Flower else MaterialShapes.VerySunny,
            size = 48.dp,
            iconSize = 24.dp
        )
    }
}

/** What is being sent, one tile per number; numbers roll when they change. */
@Composable
private fun StatsGrid(stats: CastStats) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            StatTile(Icons.Rounded.AspectRatio, "${stats.width}x${stats.height}", "picture", Modifier.weight(1.4f))
            StatTile(Icons.Rounded.Speed, "${stats.fps}", "fps", Modifier.weight(1f))
            StatTile(Icons.Rounded.Movie, stats.codec, "codec", Modifier.weight(1f))
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            StatTile(Icons.Rounded.NetworkCheck, "%.1f".format(stats.mbps), "Mbps", Modifier.weight(1f))
            StatTile(Icons.Rounded.Timer, "${stats.rttMs}", "ms round trip", Modifier.weight(1f))
        }
        AnimatedVisibility(visible = stats.starved) {
            Panel(color = MaterialTheme.colorScheme.errorContainer, corner = 18.dp) {
                Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Rounded.Warning, contentDescription = null, tint = MaterialTheme.colorScheme.onErrorContainer, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(
                        "The network is too slow for this picture: it is being lowered.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onErrorContainer
                    )
                }
            }
        }
    }
}

@Composable
private fun StatTile(icon: ImageVector, value: String, label: String, modifier: Modifier = Modifier) {
    val roll = Motion.fastSpatial<IntOffset>()
    Surface(shape = RoundedCornerShape(20.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = modifier) {
        Column(Modifier.padding(horizontal = 14.dp, vertical = 12.dp)) {
            Icon(icon, contentDescription = null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(18.dp))
            Spacer(Modifier.height(6.dp))
            AnimatedContent(
                targetState = value,
                transitionSpec = {
                    (slideInVertically(roll) { it } + fadeIn(Motion.fastEffects())) togetherWith
                        (slideOutVertically(roll) { -it } + fadeOut(Motion.fastEffects())) using SizeTransform(clip = true)
                },
                label = "stat"
            ) { shown ->
                Text(shown, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, fontFamily = FontFamily.Monospace, maxLines = 1)
            }
            Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
    }
}

/** Where the other device connects to. */
@Composable
private fun ConnectCard(state: HomeState) {
    Panel {
        Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Overline("Connect from the other device")
            if (state.castAddresses.isEmpty()) {
                InfoRow(Icons.Rounded.WifiOff, "No local network right now", "Join a WiFi network, or turn on USB tethering.")
            } else {
                state.castAddresses.forEach { address ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        ShapeIcon(Icons.Rounded.Lan, MaterialTheme.colorScheme.secondaryContainer, MaterialTheme.colorScheme.onSecondaryContainer, size = 36.dp, iconSize = 18.dp)
                        Spacer(Modifier.width(12.dp))
                        Text(
                            "$address:${state.castPort}",
                            style = MaterialTheme.typography.titleMedium,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.SemiBold
                        )
                    }
                }
                Text(
                    "Or let it find this device by itself: it is announced on the local network while sharing.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
        }
    }
}

/** Pairing, in three steps that replace each other: offer, PIN, code to compare. */
@Composable
private fun PairingCard(state: HomeState, actions: HomeActions) {
    val touch = rememberAppHaptics()
    val stage = when {
        state.castSas != null -> PairStage.Code
        state.castPin != null -> PairStage.Pin
        else -> PairStage.None
    }
    val violet = toneOf(Hue.Violet)
    val pop = Motion.defaultSpatial<Float>()
    val back by animateColorAsState(
        if (stage == PairStage.None) MaterialTheme.colorScheme.surfaceContainerLow else violet.container,
        Motion.defaultEffects(),
        label = "pairBack"
    )
    Panel(color = back) {
        AnimatedContent(
            targetState = stage,
            transitionSpec = {
                (fadeIn(Motion.defaultEffects()) + scaleIn(pop, initialScale = 0.92f)) togetherWith
                    fadeOut(Motion.fastEffects()) using SizeTransform(clip = false)
            },
            label = "pairing"
        ) { shown ->
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                when (shown) {
                    PairStage.None -> {
                        InfoRow(
                            Icons.Rounded.Key,
                            "Pair a device",
                            "It types a PIN shown here once. After that it can watch whenever you share, without asking."
                        )
                        BigButton(
                            text = "Show a PIN",
                            icon = Icons.Rounded.Key,
                            container = MaterialTheme.colorScheme.secondaryContainer,
                            content = MaterialTheme.colorScheme.onSecondaryContainer,
                            onClick = {
                                touch.confirm()
                                actions.openPairing()
                            }
                        )
                    }
                    PairStage.Pin -> {
                        Overline("Type this PIN on the other device", color = violet.onContainer)
                        CodeTiles(
                            code = state.castPin ?: "",
                            group = 4,
                            container = violet.accent,
                            content = violet.container,
                            modifier = Modifier.fillMaxWidth()
                        )
                        Countdown(state.castPinClosesAt, violet)
                        Text(
                            "While the PIN is on screen nobody who has not paired can watch, and this screen is hidden from screenshots.",
                            style = MaterialTheme.typography.bodySmall,
                            color = violet.onContainer.copy(alpha = 0.85f)
                        )
                        ClosePairing(violet) {
                            touch.tap()
                            actions.closePairing()
                        }
                    }
                    PairStage.Code -> {
                        Overline("Compare this code", color = violet.onContainer)
                        CodeTiles(
                            code = state.castSas ?: "",
                            group = 3,
                            container = violet.accent,
                            content = violet.container,
                            modifier = Modifier.fillMaxWidth(),
                            tile = 40.dp
                        )
                        Text(
                            "The device that typed the PIN shows the same number. If it does not, someone is in the middle: answer No to the question that follows.",
                            style = MaterialTheme.typography.bodySmall,
                            color = violet.onContainer.copy(alpha = 0.85f)
                        )
                        ClosePairing(violet) {
                            touch.tap()
                            actions.closePairing()
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ClosePairing(tone: Tone, onClick: () -> Unit) {
    TextButton(onClick = onClick) {
        Icon(Icons.Rounded.Close, contentDescription = null, tint = tone.onContainer, modifier = Modifier.size(18.dp))
        Spacer(Modifier.width(6.dp))
        Text("Close pairing", color = tone.onContainer)
    }
}

/** How long the PIN stays: a bar that empties and the time left, once a second. */
@Composable
private fun Countdown(closesAt: Long, tone: Tone) {
    if (closesAt <= 0L) return
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(closesAt) {
        while (true) {
            now = System.currentTimeMillis()
            if (now >= closesAt) break
            delay(1000)
        }
    }
    val total = remember(closesAt) { (closesAt - System.currentTimeMillis()).coerceAtLeast(1L) }
    val left = (closesAt - now).coerceAtLeast(0L)
    val fraction by animateFloatAsState((left.toFloat() / total).coerceIn(0f, 1f), tween(1000, easing = LinearEasing), label = "pinLeft")
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(8.dp)
                .clip(CircleShape)
                .background(tone.onContainer.copy(alpha = 0.15f))
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(8.dp)
                    .graphicsLayer {
                        scaleX = fraction
                        transformOrigin = TransformOrigin(0f, 0.5f)
                    }
                    .clip(CircleShape)
                    .background(tone.accent)
            )
        }
        val seconds = left / 1000
        Text(
            "Closes by itself in %d:%02d".format(seconds / 60, seconds % 60),
            style = MaterialTheme.typography.labelMedium,
            color = tone.onContainer
        )
    }
}

// ----------------------------------------------------------------------
// The questions of sharing
// ----------------------------------------------------------------------

@Composable
fun WatchDialog(request: WatchRequest, onAnswer: (Boolean) -> Unit) {
    val touch = rememberAppHaptics()
    val amber = toneOf(Hue.Amber)
    AskDialog(
        status = Statuses.SendAsked,
        title = "Let a device watch this screen?",
        detail = "${request.name} at ${request.address} never paired with this device.",
        onDismiss = { touch.reject(); onAnswer(false) }
    ) {
        CodeTiles(request.sas, 3, amber.accent, amber.container, Modifier.fillMaxWidth())
        Text(
            "The same number must be on that device. A yes lets it see this screen for this session only; it cannot control anything.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        AnswerRow(
            key = request.id,
            no = "No",
            yes = "Let it watch",
            onNo = { touch.reject(); onAnswer(false) },
            onYes = { touch.confirm(); onAnswer(true) }
        )
    }
}

@Composable
fun DeviceDialog(request: PairRequest, onAnswer: (Boolean) -> Unit) {
    val touch = rememberAppHaptics()
    val violet = toneOf(Hue.Violet)
    AskDialog(
        status = Statuses.SendPairing,
        title = "Pair with this device?",
        detail = "${request.name} typed the PIN.",
        onDismiss = { touch.reject(); onAnswer(false) }
    ) {
        CodeTiles(request.sas, 3, violet.accent, violet.container, Modifier.fillMaxWidth())
        Text(
            "The same code must be on the other device. If it is not, someone is in the middle: say No. A yes lets it watch this screen whenever it is shared.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        AnswerRow(
            key = request.id,
            no = "No",
            yes = "Pair",
            onNo = { touch.reject(); onAnswer(false) },
            onYes = { touch.success(); onAnswer(true) }
        )
    }
}

/** No first and always ready; yes after the reading time. */
@Composable
fun AnswerRow(key: Any, no: String, yes: String, onNo: () -> Unit, onYes: () -> Unit, yesColor: Color = MaterialTheme.colorScheme.primary, onYesColor: Color = MaterialTheme.colorScheme.onPrimary) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        BigButton(
            text = no,
            icon = Icons.Rounded.Close,
            onClick = onNo,
            container = MaterialTheme.colorScheme.secondaryContainer,
            content = MaterialTheme.colorScheme.onSecondaryContainer,
            modifier = Modifier.weight(1f)
        )
        ReadyButton(
            text = yes,
            key = key,
            onClick = onYes,
            container = yesColor,
            content = onYesColor,
            modifier = Modifier.weight(1f)
        )
    }
}
