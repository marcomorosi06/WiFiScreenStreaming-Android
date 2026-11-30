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
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.cuscus.wifiscreenstreaming.core.WfssProfile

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
                        detail = "WFAS, on the local network only. It is not encrypted by its protocol.",
                        checked = state.sound,
                        onChange = { actions.setting("sound", it) },
                        place = Place.First
                    )
                    ChoiceRow(
                        icon = Icons.Rounded.Speed,
                        title = "When the network is tight",
                        detail = "What matters most. The other device may keep its own choice.",
                        options = listOf(Option("", "Its choice", detail = "Whatever the transmitter is set to.")) + profileOptions().map { it.copy(detail = it.detail?.replaceFirstChar { c -> c.uppercase() }) },
                        selected = state.rxProfile,
                        onChange = { actions.setting("rxProfile", it) },
                        place = Place.Middle
                    )
                    SwitchRow(
                        icon = Icons.Rounded.Insights,
                        title = "Show the numbers",
                        detail = "Frame rate, delay and loss, over the video. Useful when something feels off, noise the rest of the time.",
                        checked = state.debug,
                        onChange = actions.debug,
                        place = Place.Last
                    )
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
                    ChoiceRow(
                        icon = Icons.Rounded.People,
                        title = "Devices that never paired",
                        detail = "Paired devices can always watch. Nobody can control this device.",
                        options = watchOptions(),
                        selected = state.txWatch,
                        enabled = !locked,
                        onChange = { actions.setting("txWatch", it) },
                        place = Place.First
                    )
                    ChoiceRow(
                        icon = Icons.Rounded.Tune,
                        title = "Profile",
                        detail = WfssProfile.named(state.txProfile).hint.replaceFirstChar { it.uppercase() } + ".",
                        options = profileOptions().map { it.copy(detail = null) },
                        selected = state.txProfile,
                        enabled = !locked,
                        segmented = true,
                        onChange = { actions.setting("txProfile", it) },
                        place = Place.Middle
                    )
                    SwitchRow(
                        icon = Icons.Rounded.GraphicEq,
                        title = "Send the sound",
                        detail = "What this device plays, while somebody watches (Android 10 and later). Not encrypted, by WFAS.",
                        checked = state.txSound,
                        enabled = !locked && Build.VERSION.SDK_INT >= 29,
                        onChange = { actions.setting("txSound", it) },
                        place = Place.Middle
                    )
                    SwitchRow(
                        icon = Icons.Rounded.Speaker,
                        title = "Sound for every WiFi Audio Streaming client",
                        detail = "Off: only the device watching gets the sound. On: any WFAS client of the network can listen.",
                        checked = state.txSoundOpen,
                        enabled = !locked && state.txSound,
                        onChange = { actions.setting("txSoundOpen", it) },
                        place = Place.Middle
                    )
                    SwitchRow(
                        icon = Icons.Rounded.HighQuality,
                        title = "H.265",
                        detail = "Less bandwidth for the same picture, where both devices have it.",
                        checked = state.txHevc,
                        enabled = !locked,
                        onChange = { actions.setting("txHevc", it) },
                        place = Place.Last
                    )
                }
            }

            item(key = "sound") {
                Section(Icons.Rounded.Equalizer, "Sound, both ways", Hue.Amber) {
                    SwitchRow(
                        icon = Icons.Rounded.Compress,
                        title = "Compressed sound",
                        detail = "Opus between two WiFi Screen Streaming apps that agree on it, watching or sharing. Off: always plain PCM.",
                        checked = !state.neverCompress,
                        enabled = !locked,
                        onChange = { actions.setting("neverCompress", !it) },
                        place = Place.Single
                    )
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
                        place = Place.Single
                    )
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
                "Empty: the model of this device. The name travels on the local network when you share or watch.",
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
            InfoRow(Icons.Rounded.Block, "No log", "Nothing about what you watch or share is written anywhere.", container = tone.accent, content = tone.container)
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
            for ((what, present) in state.stored) {
                Row(verticalAlignment = Alignment.Top) {
                    Icon(
                        if (present) Icons.Rounded.CheckCircle else Icons.Rounded.RadioButtonUnchecked,
                        contentDescription = if (present) "stored" else "not stored yet",
                        tint = if (present) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline,
                        modifier = Modifier.size(18.dp)
                    )
                    Spacer(Modifier.width(10.dp))
                    Text(what, style = MaterialTheme.typography.bodySmall)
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
                "The key of this device, every paired device and the settings.",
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
