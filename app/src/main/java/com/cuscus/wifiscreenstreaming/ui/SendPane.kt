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
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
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
import androidx.compose.material.icons.rounded.Pin
import androidx.compose.material.icons.rounded.QrCode
import androidx.compose.material.icons.rounded.Replay
import androidx.compose.material.icons.rounded.PersonRemove
import androidx.compose.material3.IconButton
import com.cuscus.wifiscreenstreaming.core.WfssViewer
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/*
 * Module: ui/send (Android)
 *
 * The sending half of the home screen: sharing this device's screen as T
 * of WFSS.
 *  - Before: what will happen, the sound, one large button. Android's own
 *    dialog asks what to share; nothing is captured until a paired device
 *    watches.
 *  - During: who is watching (by the names given to the pairs here) and a
 *    way to remove each one, what is being sent, the pairing window of
 *    WFAS v3 (a code or a PIN), the requests that are paused, and a clear
 *    way to stop.
 * The questions of the host (QuestionDialog) are drawn over every screen
 * by the activity.
 */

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
                Step(2, Icons.Rounded.Lock, "Only paired devices can watch", "Each one as you decided for it: never, ask every time, or always.")
                Step(3, Icons.Rounded.VisibilityOff, "Nothing is captured yet", "Only while a device watches.")
                Step(4, Icons.Rounded.Notifications, "A notification stays up", "The whole time, with a button to stop.")
            }
        }

        Panel {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Overline("What to send")
                val canSound = Build.VERSION.SDK_INT >= 29
                ToggleTile(
                    icon = Icons.Rounded.GraphicEq,
                    title = "Sound",
                    detail = when {
                        !canSound -> "Needs Android 10"
                        state.txSound -> "What this device plays, encrypted like the picture"
                        else -> "Picture only"
                    },
                    checked = state.txSound && canSound,
                    enabled = canSound,
                    onChange = { actions.setting("txSound", it) },
                    modifier = Modifier.fillMaxWidth()
                )
                AnimatedVisibility(
                    visible = state.txSound && canSound,
                    enter = expandVertically(Motion.defaultSpatial()) + fadeIn(),
                    exit = shrinkVertically(Motion.defaultSpatial()) + fadeOut()
                ) {
                    ToggleTile(
                        icon = Icons.AutoMirrored.Rounded.VolumeOff,
                        title = "Silence this device",
                        detail = if (state.muteWhileSending) "Its speakers stay silent while the sound is sent" else "It plays the sound too",
                        checked = state.muteWhileSending,
                        onChange = { actions.setting("muteWhileSending", it) },
                        modifier = Modifier.fillMaxWidth()
                    )
                }
                Text(
                    "Nobody can control this device: watching only.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 4.dp)
                )
            }
        }

        Note(state.castNote)

        BigButton(
            text = "Start sharing",
            icon = Icons.Rounded.Cast,
            enabled = state.protocolError == null,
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

private const val WAVE_MS = 1500

@Composable
private fun SendLive(state: HomeState, actions: HomeActions) {
    val touch = rememberAppHaptics()
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        ViewerCard(state, actions)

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

        // Where the sound is, in words: ready, being sent, or why not.
        AnimatedVisibility(
            visible = state.castSound.isNotEmpty(),
            enter = expandVertically(Motion.defaultSpatial()) + fadeIn(),
            exit = shrinkVertically(Motion.defaultSpatial()) + fadeOut()
        ) {
            Panel(color = MaterialTheme.colorScheme.surfaceContainerHigh, corner = 20.dp) {
                InfoRow(Icons.Rounded.GraphicEq, "Sound", state.castSound, modifier = Modifier.padding(14.dp))
            }
        }

        PausedCard(state, actions)

        PairingCard(state, actions)

        NetworkCard(state)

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
private fun ViewerCard(state: HomeState, actions: HomeActions) {
    val watching = state.admitted
    val tone = toneOf(if (watching.isNotEmpty()) Hue.Green else Hue.Teal)
    val rise = Motion.defaultSpatial<IntOffset>()
    Panel(color = tone.container) {
        Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Beacon(tone, active = watching.isNotEmpty())
                Column(
                    Modifier
                        .weight(1f)
                        .padding(start = 16.dp)
                ) {
                    AnimatedContent(
                        targetState = watching.size,
                        transitionSpec = {
                            (slideInVertically(rise) { it / 2 } + fadeIn()) togetherWith
                                (slideOutVertically(rise) { -it / 2 } + fadeOut()) using SizeTransform(clip = false)
                        },
                        label = "viewer"
                    ) { count ->
                        Column {
                            Text(
                                when (count) {
                                    0 -> "Nobody is watching"
                                    1 -> "One device is watching"
                                    else -> "$count devices are watching"
                                },
                                style = MaterialTheme.typography.titleLarge,
                                fontWeight = FontWeight.SemiBold,
                                color = tone.onContainer
                            )
                            Text(
                                if (count == 0) "Nothing is captured until a paired device watches." else "Encrypted. They can watch, nothing else.",
                                style = MaterialTheme.typography.bodySmall,
                                color = tone.onContainer.copy(alpha = 0.8f)
                            )
                        }
                    }
                }
            }
            for (v in state.viewers) ViewerRow(v, tone) { actions.kick(it) }
        }
    }
}

@Composable
private fun ViewerRow(v: WfssViewer, tone: Tone, onKick: (WfssViewer) -> Unit) {
    val touch = rememberAppHaptics()
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(
                v.name.ifEmpty { "(no name)" } + if (v.guest) "  (guest, declared, not verified)" else "",
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.SemiBold,
                color = tone.onContainer
            )
            Text(
                listOfNotNull(
                    if (v.admitted) "watching" else "asking",
                    if (v.audio) "with sound" else null,
                    v.address.ifEmpty { null }
                ).joinToString("  "),
                style = MaterialTheme.typography.bodySmall,
                fontFamily = FontFamily.Monospace,
                color = tone.onContainer.copy(alpha = 0.8f)
            )
        }
        IconButton(onClick = { touch.reject(); onKick(v) }) {
            Icon(Icons.Rounded.PersonRemove, contentDescription = "Remove ${v.name}", tint = tone.onContainer)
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
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        StatTile(Icons.Rounded.AspectRatio, "${stats.width}x${stats.height}", "picture", Modifier.weight(1.4f))
        StatTile(Icons.Rounded.Speed, "${stats.fps}", "fps", Modifier.weight(1f))
        StatTile(Icons.Rounded.NetworkCheck, "%.1f".format(stats.mbps), "Mbps", Modifier.weight(1f))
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

/** The requests of a pair that are paused after several noes (section 40.1), with the way to accept them again. */
@Composable
private fun PausedCard(state: HomeState, actions: HomeActions) {
    val now = System.currentTimeMillis()
    val list = state.paused.filterValues { it > now }
    if (list.isEmpty()) return
    val touch = rememberAppHaptics()
    Panel(color = MaterialTheme.colorScheme.surfaceContainerHigh) {
        Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Overline("Paused requests")
            for ((pair, until) in list) {
                val name = state.pairs.firstOrNull { it.id == pair }?.name?.ifEmpty { null } ?: "a device"
                val minutes = ((until - now) / 60_000L) + 1
                Text(
                    "The requests of $name are paused for about $minutes min.",
                    style = MaterialTheme.typography.bodyMedium
                )
                TextButton(onClick = { touch.confirm(); actions.reaccept(pair) }) {
                    Icon(Icons.Rounded.Replay, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("accept the requests of $name again")
                }
            }
        }
    }
}

/** Whether this device is on a local network, where the paired devices find it. */
@Composable
private fun NetworkCard(state: HomeState) {
    Panel {
        Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Overline("On this network")
            if (state.castAddresses.isEmpty()) {
                InfoRow(Icons.Rounded.WifiOff, "No local network right now", "Join a WiFi network, or turn on the hotspot or USB tethering.")
            } else {
                // The addresses are for those who dig: Settings > Diagnostics, Events.
                InfoRow(
                    Icons.Rounded.Lan,
                    "Ready on the local network",
                    "Your paired devices find this one by themselves."
                )
            }
        }
    }
}

/** Pairing: the offer (a code or a PIN), then the window while it is open. */
@Composable
private fun PairingCard(state: HomeState, actions: HomeActions) {
    val touch = rememberAppHaptics()
    val window = state.window
    val violet = toneOf(Hue.Violet)
    val pop = Motion.defaultSpatial<Float>()
    val back by animateColorAsState(
        if (window == null) MaterialTheme.colorScheme.surfaceContainerLow else violet.container,
        Motion.defaultEffects(),
        label = "pairBack"
    )
    Panel(color = back) {
        AnimatedContent(
            targetState = window,
            transitionSpec = {
                (fadeIn(Motion.defaultEffects()) + scaleIn(pop, initialScale = 0.92f)) togetherWith
                    fadeOut(Motion.fastEffects()) using SizeTransform(clip = false)
            },
            label = "pairing"
        ) { shown ->
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                if (shown == null) {
                    InfoRow(
                        Icons.Rounded.Key,
                        "Pair a device",
                        "This device shows a code or a PIN for two minutes; the other one types it. " +
                            "A code is the stronger way; a PIN is shorter, and then both screens show six digits to compare."
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        BigButton(
                            text = "Show a code",
                            icon = Icons.Rounded.QrCode,
                            container = MaterialTheme.colorScheme.secondaryContainer,
                            content = MaterialTheme.colorScheme.onSecondaryContainer,
                            enabled = state.protocolReady,
                            onClick = {
                                touch.confirm()
                                actions.openPairing(false)
                            },
                            modifier = Modifier.weight(1f)
                        )
                        BigButton(
                            text = "Show a PIN",
                            icon = Icons.Rounded.Pin,
                            container = MaterialTheme.colorScheme.secondaryContainer,
                            content = MaterialTheme.colorScheme.onSecondaryContainer,
                            enabled = state.protocolReady,
                            onClick = {
                                touch.confirm()
                                actions.openPairing(true)
                            },
                            modifier = Modifier.weight(1f)
                        )
                    }
                } else {
                    WindowContent(shown, violet)
                    Countdown(shown.closesAt, violet)
                    ClosePairing(violet) {
                        touch.tap()
                        actions.closePairing()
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
