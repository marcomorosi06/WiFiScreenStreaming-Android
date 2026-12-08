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

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.Animation
import androidx.compose.material.icons.rounded.Badge
import androidx.compose.material.icons.rounded.Block
import androidx.compose.material.icons.rounded.BugReport
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.Compress
import androidx.compose.material.icons.rounded.DeleteForever
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Equalizer
import androidx.compose.material.icons.rounded.Gavel
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.HighQuality
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Insights
import androidx.compose.material.icons.rounded.Lan
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Memory
import androidx.compose.material.icons.rounded.Mouse
import androidx.compose.material.icons.rounded.Palette
import androidx.compose.material.icons.rounded.People
import androidx.compose.material.icons.rounded.PhoneAndroid
import androidx.compose.material.icons.rounded.RadioButtonUnchecked
import androidx.compose.material.icons.rounded.Shield
import androidx.compose.material.icons.rounded.Speaker
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.Upload
import androidx.compose.material.icons.rounded.Vibration
import androidx.compose.material.icons.rounded.Wallpaper
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.TextButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material.icons.rounded.TouchApp
import androidx.compose.material.icons.rounded.Bolt
import androidx.compose.material.icons.rounded.AdsClick
import androidx.compose.material.icons.rounded.PanTool
import androidx.compose.material.icons.rounded.SwapVert
import androidx.compose.material.icons.rounded.UnfoldMore
import androidx.compose.material.icons.rounded.Waves
import androidx.compose.material.icons.rounded.ZoomIn
import androidx.compose.material.icons.rounded.Gesture
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import com.cuscus.wifiscreenstreaming.input.PadSettings
import com.cuscus.wifiscreenstreaming.input.PointerMode
import com.cuscus.wifiscreenstreaming.input.Pinch
import com.cuscus.wifiscreenstreaming.input.Gestures
import androidx.compose.runtime.Composable
import androidx.compose.foundation.layout.height
import androidx.compose.animation.animateContentSize
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.cuscus.wifiscreenstreaming.core.WfssPair

/*
 * Module: ui/settings (Android)
 *
 * The settings, as a page of their own: a section for each part of the
 * application, each with its icon and colour, and the rows of a section in
 * one connected group (large outer corners, small inner ones). A whole row
 * is the target of its switch. Every row says what the setting does and,
 * where it matters, what it lets through.
 *
 * What is written here goes to the preferences "wss" through the activity,
 * and nowhere else. The privacy section lists what this application keeps.
 */

/** Where a row sits in its group: it decides the corners. */
enum class Place { Single, First, Middle, Last }

private fun place(index: Int, count: Int): Place = when {
    count <= 1 -> Place.Single
    index == 0 -> Place.First
    index == count - 1 -> Place.Last
    else -> Place.Middle
}

private fun Place.shape(): Shape {
    val outer = 26.dp
    val inner = 6.dp
    return when (this) {
        Place.Single -> RoundedCornerShape(outer)
        Place.First -> RoundedCornerShape(topStart = outer, topEnd = outer, bottomStart = inner, bottomEnd = inner)
        Place.Middle -> RoundedCornerShape(inner)
        Place.Last -> RoundedCornerShape(topStart = inner, topEnd = inner, bottomStart = outer, bottomEnd = outer)
    }
}

@Composable
fun SettingsScreen(state: HomeState, actions: HomeActions) {
    val touch = rememberAppHaptics()
    val list = rememberLazyListState()
    val scrolled by remember { derivedStateOf { list.firstVisibleItemIndex > 0 || list.firstVisibleItemScrollOffset > 80 } }
    val barColor by animateColorAsState(
        if (scrolled) MaterialTheme.colorScheme.surfaceContainer else MaterialTheme.colorScheme.background,
        Motion.defaultEffects(),
        label = "bar"
    )
    val titleIn by animateFloatAsState(if (scrolled) 1f else 0f, Motion.defaultSpatial(), label = "barTitle")
    val locked = state.castRunning

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
    ) {
        // The bar: Back, and the title once the large one has scrolled away.
        Surface(color = barColor, modifier = Modifier.fillMaxWidth()) {
            Row(
                modifier = Modifier
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                FilledTonalIconButton(onClick = { touch.tap(); actions.settings(false) }) {
                    Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "Back")
                }
                Spacer(Modifier.width(12.dp))
                Text(
                    "Settings",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.graphicsLayer {
                        alpha = titleIn.coerceIn(0f, 1f)
                        translationY = (1f - titleIn) * 24f
                    }
                )
            }
        }

        LazyColumn(
            state = list,
            modifier = Modifier
                .fillMaxSize()
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal)),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 40.dp)
        ) {
            item(key = "title") {
                Column(Modifier.padding(start = 8.dp, top = 4.dp, bottom = 8.dp)) {
                    Text("Settings", style = MaterialTheme.typography.displaySmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        "Everything here stays on this device.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }

            item(key = "look") {
                Section(Icons.Rounded.Palette, "Appearance", Hue.Primary) {
                    val canDynamic = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
                    SwitchRow(
                        icon = Icons.Rounded.Wallpaper,
                        title = "Wallpaper colours",
                        detail = if (canDynamic) {
                            "Take the palette from your Android wallpaper instead of the one drawn for this app."
                        } else {
                            "Your Android version cannot do this: it needs Android 12."
                        },
                        checked = state.dynamicColour && canDynamic,
                        enabled = canDynamic,
                        onChange = actions.dynamicColour,
                        place = Place.First
                    )
                    SwitchRow(
                        icon = Icons.Rounded.Animation,
                        title = "Calmer motion",
                        detail = if (state.systemCalm) {
                            "On, because Android's animations are turned off."
                        } else {
                            "Fewer bounces, and shapes that barely turn or breathe."
                        },
                        checked = state.calm,
                        enabled = !state.systemCalm,
                        onChange = { actions.setting("calmMotion", it) },
                        place = Place.Last
                    )
                }
            }

            item(key = "feel") {
                Section(Icons.Rounded.Vibration, "Feel", Hue.Pink) {
                    SwitchRow(
                        icon = Icons.Rounded.Vibration,
                        title = "Haptics",
                        detail = "A small kick under your finger when something happens: taps, switches, " +
                            "connecting, pairing, refusing. Android's own touch feedback setting is respected too.",
                        checked = state.haptics,
                        onChange = actions.haptics,
                        place = Place.Single
                    )
                }
            }

            item(key = "receive") {
                Section(Icons.Rounded.Download, "Receiving", Hue.Teal) {
                    SwitchRow(
                        icon = Icons.Rounded.GraphicEq,
                        title = "Play the sound",
                        detail = "Opus, encrypted and authenticated like the picture (WFSS).",
                        checked = state.sound,
                        onChange = { actions.setting("sound", it) },
                        place = Place.First
                    )
                    SwitchRow(
                        icon = Icons.Rounded.Mouse,
                        title = "Ask for control by itself",
                        detail = if (state.wantsInput) {
                            "When the picture opens, and again when a grant expires. For a computer of yours that lets this device in " +
                                "without confirmation: then you control it at once. Never asked again after a no or Stop and revoke."
                        } else {
                            "Turn on Control under How to watch first."
                        },
                        checked = state.controlByItself,
                        enabled = state.wantsInput || state.controlByItself,
                        onChange = { actions.setting("controlByItself", it) },
                        place = Place.Middle
                    )
                    SwitchRow(
                        icon = Icons.Rounded.Insights,
                        title = "Show the numbers",
                        detail = "Delay and loss, over the video. Useful when something feels off, noise the rest of the time.",
                        checked = state.debug,
                        onChange = actions.debug,
                        place = Place.Last
                    )
                }
            }

            item(key = "trackpad") {
                Section(Icons.Rounded.TouchApp, "Trackpad", Hue.Teal) {
                    TrackpadSettings(state, actions)
                }
            }

            item(key = "send") {
                Section(Icons.Rounded.Upload, "Sending", Hue.Green) {
                    AnimatedVisibility(
                        visible = locked,
                        enter = expandVertically(Motion.defaultSpatial()) + fadeIn(),
                        exit = shrinkVertically(Motion.defaultSpatial()) + fadeOut()
                    ) {
                        Surface(
                            shape = RoundedCornerShape(20.dp),
                            color = MaterialTheme.colorScheme.tertiaryContainer,
                            contentColor = MaterialTheme.colorScheme.onTertiaryContainer,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(bottom = 8.dp)
                        ) {
                            Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
                                Icon(Icons.Rounded.Lock, contentDescription = null, modifier = Modifier.size(20.dp))
                                Spacer(Modifier.width(10.dp))
                                Text("This screen is being shared: stop sharing to change these.", style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                    SwitchRow(
                        icon = Icons.Rounded.GraphicEq,
                        title = "Send the sound",
                        detail = "What this device plays, while somebody watches (Android 10 and later). Encrypted like the picture.",
                        checked = state.txSound,
                        enabled = !locked && Build.VERSION.SDK_INT >= 29,
                        onChange = { actions.setting("txSound", it) },
                        place = Place.Single
                    )
                }
            }

            item(key = "pairs") {
                Section(Icons.Rounded.People, "Paired devices", Hue.Violet) {
                    Pairs(state, actions)
                }
            }

            item(key = "device") {
                Section(Icons.Rounded.PhoneAndroid, "This device", Hue.Tertiary) {
                    NameRow(state.deviceName, enabled = !locked) { actions.setting("name", it) }
                }
            }

            item(key = "privacy") {
                Section(Icons.Rounded.Shield, "Privacy", Hue.Violet) {
                    Promise()
                    Stored(state)
                    EraseRow(onErase = actions.eraseAll)
                }
            }

            item(key = "diagnostics") {
                Section(Icons.Rounded.BugReport, "Diagnostics", Hue.Orange) {
                    SwitchRow(
                        icon = Icons.Rounded.Terminal,
                        title = "Technical log",
                        detail = "For finding out why something does not work, watching or sharing. Each second, each part " +
                            "says what it did: frames, sizes, timings, losses, codec names, local addresses. Never the picture, " +
                            "the sound, keys, PINs or codes. Only to logcat, the system's log in memory that a computer reads " +
                            "over USB (adb logcat -s WFSS); never to a file. Off by default.",
                        checked = state.techLog,
                        onChange = actions.techLog,
                        place = Place.First
                    )
                    EventsRow(state.events)
                }
            }

            item(key = "about") {
                Section(Icons.Rounded.Info, "About", Hue.Neutral) {
                    About()
                }
            }
        }
    }
}

/**
 * What happened in this run (the events of the host and of the sharing),
 * newest last: folded under one line, and selectable to copy. In memory
 * only, gone when the app closes. The home screens never show these.
 */
@Composable
private fun EventsRow(events: List<String>) {
    val touch = rememberAppHaptics()
    var shown by remember { mutableStateOf(false) }
    Surface(
        onClick = { touch.tap(); shown = !shown },
        shape = Place.Last.shape(),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(Modifier.padding(16.dp).animateContentSize(Motion.defaultSpatial())) {
            Text("Events", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            Text(
                if (shown) "Newest last. Long-press to select and copy. Kept in memory only."
                else "${events.size} in this run: keys, connections, sound, errors",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            if (shown) {
                Spacer(Modifier.height(10.dp))
                androidx.compose.foundation.text.selection.SelectionContainer {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        if (events.isEmpty()) Text("Nothing yet.", style = MaterialTheme.typography.bodySmall)
                        for (line in events.takeLast(80)) {
                            Text(line, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }
        }
    }
}

/** A section: its icon on a shape of its colour, its name, and its rows. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Section(icon: ImageVector, title: String, hue: Hue, rows: @Composable () -> Unit) {
    val tone = toneOf(hue)
    Column(Modifier.padding(top = 22.dp)) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .padding(start = 6.dp, bottom = 10.dp)
                .semantics { heading() }
        ) {
            ShapeIcon(icon, tone.container, tone.onContainer, shape = MaterialShapes.Cookie6Sided, size = 36.dp, iconSize = 18.dp)
            Spacer(Modifier.width(12.dp))
            Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.onSurface)
        }
        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) { rows() }
    }
}

/**
 * How the stage feels while this device controls another one: folded
 * under one line, as most people never need to change it.
 */
@Composable
private fun TrackpadSettings(state: HomeState, actions: HomeActions) {
    val touch = rememberAppHaptics()
    var shown by remember { mutableStateOf(false) }
    val pad = state.pad
    val set: (PadSettings) -> Unit = { actions.setting("pad", it) }
    Surface(
        onClick = {
            touch.tap()
            shown = !shown
        },
        shape = (if (shown) Place.First else Place.Single).shape(),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = Modifier.fillMaxWidth()
    ) {
        Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("How the screen feels while you control", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Text(
                    (if (pad.startMode == PointerMode.TRACKPAD) "Touchpad" else "Direct touch") +
                        ", tap to click " + (if (pad.tapToClick) "on" else "off") +
                        ", " + (if (pad.naturalScroll) "natural" else "classic") + " scrolling",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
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
        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
            ChoiceRow(
                icon = Icons.Rounded.TouchApp,
                title = "Start as",
                detail = "The bar switches between the two at any time.",
                options = listOf(
                    Option(PointerMode.TRACKPAD, "Touchpad"),
                    Option(PointerMode.ABSOLUTE, "Direct touch")
                ),
                selected = pad.startMode,
                onChange = { set(pad.copy(startMode = it)) },
                place = Place.Middle,
                segmented = true
            )
            ChoiceRow(
                icon = Icons.Rounded.Speed,
                title = "Pointer speed",
                detail = "How far the pointer goes for the same movement of the finger.",
                options = PadSettings.SENSITIVITIES.zip(listOf("Slow", "Normal", "Fast", "Faster")) { v, l -> Option(v, l) },
                selected = pad.sensitivity,
                onChange = { set(pad.copy(sensitivity = it)) },
                place = Place.Middle,
                segmented = true
            )
            SwitchRow(
                icon = Icons.Rounded.Bolt,
                title = "Acceleration",
                detail = "Slow movements are precise, fast ones cross the screen.",
                checked = pad.acceleration,
                onChange = { set(pad.copy(acceleration = it)) },
                place = Place.Middle
            )
            SwitchRow(
                icon = Icons.Rounded.AdsClick,
                title = "Tap to click",
                detail = "One finger: left click. Two: right click. Three: middle click.",
                checked = pad.tapToClick,
                onChange = { set(pad.copy(tapToClick = it)) },
                place = Place.Middle
            )
            SwitchRow(
                icon = Icons.Rounded.PanTool,
                title = "Tap and drag",
                detail = "Tap, then touch again and move: a drag. A click waits a moment for the second touch.",
                checked = pad.tapDrag,
                onChange = { set(pad.copy(tapDrag = it)) },
                place = Place.Middle
            )
            SwitchRow(
                icon = Icons.Rounded.Lock,
                title = "Drag lock",
                detail = "During a drag the finger may lift and come back within 0.7 s.",
                checked = pad.dragLock,
                onChange = { set(pad.copy(dragLock = it)) },
                place = Place.Middle
            )
            SwitchRow(
                icon = Icons.Rounded.SwapVert,
                title = "Natural scrolling",
                detail = "The content follows the fingers, as on a phone.",
                checked = pad.naturalScroll,
                onChange = { set(pad.copy(naturalScroll = it)) },
                place = Place.Middle
            )
            ChoiceRow(
                icon = Icons.Rounded.UnfoldMore,
                title = "Scrolling speed",
                detail = "Two fingers, up and down or sideways.",
                options = PadSettings.SCROLL_SPEEDS.zip(listOf("Slow", "Normal", "Fast", "Faster")) { v, l -> Option(v, l) },
                selected = pad.scrollSpeed,
                onChange = { set(pad.copy(scrollSpeed = it)) },
                place = Place.Middle,
                segmented = true
            )
            SwitchRow(
                icon = Icons.Rounded.Waves,
                title = "Inertia",
                detail = "A flick keeps scrolling and slows down; a touch stops it.",
                checked = pad.inertia,
                onChange = { set(pad.copy(inertia = it)) },
                place = Place.Middle
            )
            ChoiceRow(
                icon = Icons.Rounded.ZoomIn,
                title = "Two fingers apart",
                detail = "Zoom the picture on this phone, or Ctrl and the wheel on the other device.",
                options = listOf(
                    Option(Pinch.LOCAL_ZOOM, "Zoom here"),
                    Option(Pinch.REMOTE_ZOOM, "Zoom there")
                ),
                selected = pad.pinch,
                onChange = { set(pad.copy(pinch = it)) },
                place = Place.Middle,
                segmented = true
            )
            ChoiceRow(
                icon = Icons.Rounded.Gesture,
                title = "Three and four fingers",
                detail = "Three fingers sideways switch windows; up and down, and four fingers, follow the desktop.",
                options = listOf(
                    Option(Gestures.OFF, "Off", detail = "A tap of three fingers is still the middle click."),
                    Option(Gestures.WINDOWS, "Windows", detail = "Task view, show the desktop, desktops with Ctrl+Win+arrows."),
                    Option(Gestures.GNOME, "GNOME", detail = "Overview, workspaces with Super+Page Up and Page Down."),
                    Option(Gestures.KDE, "KDE Plasma", detail = "Overview, show the desktop, desktops with Ctrl+Meta+arrows."),
                    Option(Gestures.DRAG, "Three-finger drag", detail = "Three fingers drag with the left button held, as on a Mac.")
                ),
                selected = pad.gestures,
                onChange = { set(pad.copy(gestures = it)) },
                place = Place.Last
            )
        }
    }
}

/** A setting that is on or off. The whole row toggles it. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun SwitchRow(
    icon: ImageVector,
    title: String,
    detail: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit,
    place: Place,
    enabled: Boolean = true
) {
    val touch = rememberAppHaptics()
    val interaction = remember { MutableInteractionSource() }
    val scale by rememberPressScale(interaction, 0.98f)
    val scheme = MaterialTheme.colorScheme
    val turn by animateFloatAsState(if (checked) 90f else 0f, Motion.fastSpatial(), label = "rowTurn")
    Surface(
        checked = checked,
        onCheckedChange = { on ->
            touch.toggle(on)
            onChange(on)
        },
        enabled = enabled,
        interactionSource = interaction,
        shape = place.shape(),
        color = scheme.surfaceContainerHigh,
        modifier = Modifier
            .fillMaxWidth()
            .semantics { role = Role.Switch }
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
                alpha = if (enabled) 1f else 0.6f
            }
    ) {
        Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(
                modifier = Modifier
                    .size(40.dp)
                    .graphicsLayer { rotationZ = turn }
                    .background(
                        if (checked) scheme.primary else scheme.surfaceContainerHighest,
                        PolygonShape(MaterialShapes.Cookie4Sided)
                    ),
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    icon,
                    contentDescription = null,
                    tint = if (checked) scheme.onPrimary else scheme.onSurfaceVariant,
                    modifier = Modifier
                        .size(20.dp)
                        .graphicsLayer { rotationZ = -turn }
                )
            }
            Column(
                Modifier
                    .weight(1f)
                    .padding(horizontal = 14.dp)
            ) {
                Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Text(detail, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
            }
            // The row is the target: the switch only shows the state.
            Switch(
                checked = checked,
                onCheckedChange = null,
                enabled = enabled,
                thumbContent = if (checked) {
                    { Icon(Icons.Rounded.Check, contentDescription = null, modifier = Modifier.size(SwitchDefaults.IconSize)) }
                } else {
                    null
                }
            )
        }
    }
}

/** A setting with a few values: a column of connected rows, or a row of segments for short ones. */
@Composable
private fun <T> ChoiceRow(
    icon: ImageVector,
    title: String,
    detail: String,
    options: List<Option<T>>,
    selected: T,
    onChange: (T) -> Unit,
    place: Place,
    enabled: Boolean = true,
    segmented: Boolean = false
) {
    Surface(shape = place.shape(), color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            InfoRow(
                icon,
                title,
                detail,
                container = MaterialTheme.colorScheme.surfaceContainerHighest,
                content = MaterialTheme.colorScheme.onSurfaceVariant
            )
            if (segmented) {
                SegmentedChoice(options, selected, onChange, enabled = enabled)
            } else {
                ChoiceList(options, selected, onChange, enabled = enabled)
            }
        }
    }
}

@Composable
private fun NameRow(value: String, enabled: Boolean, onChange: (String) -> Unit) {
    var text by remember { mutableStateOf(value) }
    Surface(shape = Place.Single.shape(), color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            InfoRow(
                Icons.Rounded.Badge,
                "Name shown to other devices",
                "Empty: the model of this device. It is declared to the other device when pairing (at most 32 bytes); each side then names the pair as it likes.",
                container = MaterialTheme.colorScheme.surfaceContainerHighest,
                content = MaterialTheme.colorScheme.onSurfaceVariant
            )
            OutlinedTextField(
                value = text,
                onValueChange = {
                    text = it.take(64)
                    onChange(text)
                },
                enabled = enabled,
                singleLine = true,
                placeholder = { Text(Build.MODEL ?: "Android") },
                shape = RoundedCornerShape(18.dp),
                modifier = Modifier.fillMaxWidth()
            )
        }
    }
}

/** What this application promises, in three lines. */
@Composable
private fun Promise() {
    val tone = toneOf(Hue.Violet)
    Surface(shape = Place.First.shape(), color = tone.container, contentColor = tone.onContainer, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            InfoRow(Icons.Rounded.Lan, "Local network only", "Never the Internet. No name is ever looked up.", container = tone.accent, content = tone.container)
            InfoRow(Icons.Rounded.Block, "No log", "Nothing about what you watch or share is written anywhere. On disk only the pairs and their settings, encrypted.", container = tone.accent, content = tone.container)
            InfoRow(Icons.Rounded.Memory, "Memory only", "Screen, sound and input pass through memory and are gone when a session ends.", container = tone.accent, content = tone.container)
        }
    }
}

/** What is on this device's storage, item by item. */
@Composable
private fun Stored(state: HomeState) {
    Surface(shape = Place.Middle.shape(), color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Overline("Stored on this device")
            for ((path, what, present) in state.stored) {
                Row(verticalAlignment = Alignment.Top) {
                    Icon(
                        if (present) Icons.Rounded.CheckCircle else Icons.Rounded.RadioButtonUnchecked,
                        contentDescription = if (present) "stored" else "not stored yet",
                        tint = if (present) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline,
                        modifier = Modifier.size(18.dp)
                    )
                    Spacer(Modifier.width(10.dp))
                    Column {
                        Text(what.replaceFirstChar { it.uppercase() } + ".", style = MaterialTheme.typography.bodySmall)
                        Text(path, style = MaterialTheme.typography.labelSmall, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            Row(verticalAlignment = Alignment.Top) {
                Icon(Icons.Rounded.CheckCircle, contentDescription = "stored", tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(10.dp))
                Text("The settings on this page.", style = MaterialTheme.typography.bodySmall)
            }
            Text(
                "All of it is excluded from every backup and device transfer.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
    }
}

/** Erasing everything: a row that opens a confirmation, whose yes waits a moment. */
@Composable
private fun EraseRow(onErase: () -> Unit) {
    var confirm by remember { mutableStateOf(false) }
    val touch = rememberAppHaptics()
    val scheme = MaterialTheme.colorScheme
    val back by animateColorAsState(if (confirm) scheme.errorContainer else scheme.surfaceContainerHigh, Motion.defaultEffects(), label = "eraseBack")
    Surface(
        onClick = {
            touch.tap()
            confirm = !confirm
        },
        shape = Place.Last.shape(),
        color = back,
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            InfoRow(
                Icons.Rounded.DeleteForever,
                "Erase everything",
                "The archive of WFSS (every paired device), its key and the settings.",
                container = scheme.error,
                content = scheme.onError,
                end = {
                    val turn by animateFloatAsState(if (confirm) 90f else 0f, Motion.fastSpatial(), label = "eraseChevron")
                    Icon(
                        Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                        contentDescription = null,
                        modifier = Modifier.graphicsLayer { rotationZ = turn }
                    )
                }
            )
            AnimatedVisibility(
                visible = confirm,
                enter = expandVertically(Motion.defaultSpatial()) + fadeIn(),
                exit = shrinkVertically(Motion.defaultSpatial()) + fadeOut()
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(
                        "Every device will have to pair again. This cannot be undone.",
                        style = MaterialTheme.typography.bodySmall,
                        color = scheme.onErrorContainer
                    )
                    AnswerRow(
                        key = confirm,
                        no = "Keep everything",
                        yes = "Erase now",
                        yesColor = scheme.error,
                        onYesColor = scheme.onError,
                        onNo = {
                            touch.tap()
                            confirm = false
                        },
                        onYes = {
                            touch.failure()
                            confirm = false
                            onErase()
                        }
                    )
                }
            }
        }
    }
}

@Composable
private fun About() {
    val context = LocalContext.current
    val version = remember { versionOf(context) }
    var licences by remember { mutableStateOf(false) }
    val touch = rememberAppHaptics()
    Surface(shape = Place.First.shape(), color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = Modifier.fillMaxWidth()) {
        InfoRow(
            Icons.Rounded.Info,
            "WiFi Screen Streaming",
            "Version $version. Free software under the EUPL 1.2.",
            modifier = Modifier.padding(16.dp),
            container = MaterialTheme.colorScheme.surfaceContainerHighest,
            content = MaterialTheme.colorScheme.onSurfaceVariant
        )
    }
    Surface(
        onClick = { touch.tap(); licences = true },
        shape = Place.Last.shape(),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = Modifier.fillMaxWidth()
    ) {
        InfoRow(
            Icons.Rounded.Gavel,
            "Open-source licences",
            "This application and the libraries it is built with.",
            modifier = Modifier.padding(16.dp),
            container = MaterialTheme.colorScheme.surfaceContainerHighest,
            content = MaterialTheme.colorScheme.onSurfaceVariant,
            end = { Icon(Icons.AutoMirrored.Rounded.KeyboardArrowRight, contentDescription = null) }
        )
    }
    if (licences) LicensesDialog(onClose = { licences = false })
}

private fun versionOf(context: Context): String = runCatching {
    val info = if (Build.VERSION.SDK_INT >= 33) {
        context.packageManager.getPackageInfo(context.packageName, PackageManager.PackageInfoFlags.of(0))
    } else {
        @Suppress("DEPRECATION")
        context.packageManager.getPackageInfo(context.packageName, 0)
    }
    info.versionName ?: "?"
}.getOrDefault("?")

/** The pairs of WFAS v3: their names here, their codes, what each may do, and a way to remove them. */
@Composable
private fun Pairs(state: HomeState, actions: HomeActions) {
    if (state.pairs.isEmpty()) {
        Surface(shape = Place.Single.shape(), color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = Modifier.fillMaxWidth()) {
            Text(
                "No paired device yet. Pair from Receive (type a code or a PIN) or from Send (show one).",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(16.dp)
            )
        }
        return
    }
    state.pairs.forEachIndexed { index, pair ->
        PairRow(pair, place(index, state.pairs.size), actions)
    }
}

@Composable
private fun PairRow(pair: WfssPair, place: Place, actions: HomeActions) {
    var open by remember { mutableStateOf(false) }
    var name by remember(pair.id, pair.name) { mutableStateOf(pair.name) }
    var always by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf(false) }
    val touch = rememberAppHaptics()
    val scheme = MaterialTheme.colorScheme
    val blocked = pair.suspect || pair.blockedAsWatcher || pair.blockedAsSharer
    Surface(
        onClick = { touch.tap(); open = !open },
        shape = place.shape(),
        color = if (blocked) scheme.errorContainer else scheme.surfaceContainerHigh,
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            InfoRow(
                Icons.Rounded.Badge,
                pair.name.ifEmpty { "(no name)" },
                "code of the pair ${pair.code}" + (if (blocked) "  ALARM: remove it and pair again" else ""),
                container = scheme.surfaceContainerHighest,
                content = scheme.onSurfaceVariant
            )
            AnimatedVisibility(
                visible = open,
                enter = expandVertically(Motion.defaultSpatial()) + fadeIn(),
                exit = shrinkVertically(Motion.defaultSpatial()) + fadeOut()
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    OutlinedTextField(
                        value = name,
                        onValueChange = { name = it.take(64) },
                        singleLine = true,
                        label = { Text("Name on this device") },
                        shape = RoundedCornerShape(18.dp),
                        modifier = Modifier.fillMaxWidth()
                    )
                    TextButton(
                        onClick = { touch.confirm(); actions.rename(pair, name) },
                        enabled = name.isNotBlank() && name != pair.name
                    ) { Text("Rename") }
                    Text("May watch this screen", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    SegmentedChoice(
                        options = listOf(Option(0, "Never"), Option(1, "Ask"), Option(2, "Always")),
                        selected = pair.screen,
                        onChange = { v -> if (v == 2) always = true else actions.screenPermission(pair, v) }
                    )
                    Text(
                        "Control: never. This device grants no control to anybody. To control a computer of yours without a " +
                            "question there, allow this device on that computer: its Devices page, Control, Without confirmation.",
                        style = MaterialTheme.typography.bodySmall,
                        color = scheme.onSurfaceVariant
                    )
                    TextButton(onClick = { touch.reject(); removing = true }) {
                        Icon(Icons.Rounded.DeleteForever, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Remove this pair")
                    }
                }
            }
        }
    }
    if (always) {
        AskDialog(
            status = Statuses.SendAsked,
            title = "Watch without asking?",
            detail = "${pair.name.ifEmpty { "This device" }} will be able to watch without asking you, as long as that device is in the right hands. " +
                "You will always see the indicator of the app.",
            onDismiss = { always = false }
        ) {
            AnswerRow(
                key = "always-${pair.id}",
                no = "Cancel",
                yes = "Always",
                onNo = { touch.tap(); always = false },
                onYes = { touch.confirm(); always = false; actions.screenPermission(pair, 2) }
            )
        }
    }
    if (removing) {
        AskDialog(
            status = Statuses.Ended,
            title = "Remove this pair?",
            detail = "${pair.name.ifEmpty { "The device" }} will no longer be able to watch this device, nor this device it. To use it again you will pair again.",
            onDismiss = { removing = false }
        ) {
            AnswerRow(
                key = "remove-${pair.id}",
                no = "Keep it",
                yes = "Remove",
                onNo = { touch.tap(); removing = false },
                onYes = { touch.failure(); removing = false; actions.remove(pair) }
            )
        }
    }
}
