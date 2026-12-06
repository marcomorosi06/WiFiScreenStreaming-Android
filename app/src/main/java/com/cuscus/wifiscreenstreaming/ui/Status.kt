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

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Cast
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.DesktopWindows
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.GppMaybe
import androidx.compose.material.icons.rounded.HowToReg
import androidx.compose.material.icons.rounded.Key
import androidx.compose.material.icons.rounded.Link
import androidx.compose.material.icons.rounded.LinkOff
import androidx.compose.material.icons.rounded.Sensors
import androidx.compose.material.icons.rounded.StopCircle
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.WifiFind
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.graphics.shapes.RoundedPolygon

/*
 * Module: ui/status (Android)
 *
 * What the big shape at the top of the home screen says. Every state has
 * its own shape, icon, colour and way of moving, so it can be read at a
 * glance and without colour too (the shape and the icon differ as well):
 *
 *   receiving                         sending
 *   Ready       cookie, slow turn     Off        six-sided cookie
 *   Searching   sun, turning          Ready      rays, slow turn
 *   Connecting  clover, fast turn     Pairing    eight-leaf clover
 *   Pairing     eight-leaf clover     Asked      gem, waiting
 *   Connected   twelve-sided cookie   Watched    flower, breathing
 *   Not verif.  pentagon
 *   Failed      boom, a shake
 *   Lost        ghost, floating
 *   Ended       square, still
 *
 * Tapping the shape never changes it: it only answers with a small pulse.
 */

/** How a state moves while it is on screen. */
enum class Motif { Still, Turn, Spin, Breathe, Float, Shake }

/** A family of colours: the shape, the icon on it, and a strong accent for rings and dots. */
@Immutable
data class Tone(val container: Color, val onContainer: Color, val accent: Color)

/** The colour families. Ready and Searching follow the theme; the others keep their hue. */
enum class Hue { Primary, Tertiary, Amber, Violet, Green, Pink, Red, Orange, Neutral, Teal }

@Immutable
data class Status(
    val key: String,
    val label: String,
    val shape: RoundedPolygon,
    val icon: ImageVector,
    val hue: Hue,
    val motif: Motif
)

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
object Statuses {

    // Receiving another screen.
    val Ready = Status("rx-ready", "Ready", MaterialShapes.Cookie9Sided, Icons.Rounded.DesktopWindows, Hue.Primary, Motif.Turn)
    val Searching = Status("rx-search", "Searching", MaterialShapes.Sunny, Icons.Rounded.WifiFind, Hue.Tertiary, Motif.Turn)
    val Connecting = Status("rx-link", "Connecting", MaterialShapes.Clover4Leaf, Icons.Rounded.Link, Hue.Amber, Motif.Spin)
    val Pairing = Status("rx-pair", "Pairing", MaterialShapes.Clover8Leaf, Icons.Rounded.Key, Hue.Violet, Motif.Spin)
    val Connected = Status("rx-live", "Connected", MaterialShapes.Cookie12Sided, Icons.Rounded.CheckCircle, Hue.Green, Motif.Breathe)
    val Refused = Status("rx-refused", "Refused", MaterialShapes.Pentagon, Icons.Rounded.GppMaybe, Hue.Pink, Motif.Still)
    val Failed = Status("rx-failed", "Not connected", MaterialShapes.Boom, Icons.Rounded.ErrorOutline, Hue.Red, Motif.Shake)
    val Lost = Status("rx-lost", "Connection lost", MaterialShapes.Ghostish, Icons.Rounded.LinkOff, Hue.Orange, Motif.Float)
    val Ended = Status("rx-ended", "Ended", MaterialShapes.Square, Icons.Rounded.StopCircle, Hue.Neutral, Motif.Still)

    // Sharing this screen.
    val SendOff = Status("tx-off", "Not sharing", MaterialShapes.Cookie6Sided, Icons.Rounded.Cast, Hue.Primary, Motif.Turn)
    val SendReady = Status("tx-ready", "Sharing", MaterialShapes.VerySunny, Icons.Rounded.Sensors, Hue.Teal, Motif.Turn)
    val SendPairing = Status("tx-pair", "Pairing", MaterialShapes.Clover8Leaf, Icons.Rounded.Key, Hue.Violet, Motif.Spin)
    val SendAsked = Status("tx-asked", "Someone is asking", MaterialShapes.Gem, Icons.Rounded.HowToReg, Hue.Amber, Motif.Breathe)
    val SendWatched = Status("tx-live", "Being watched", MaterialShapes.Flower, Icons.Rounded.Visibility, Hue.Green, Motif.Breathe)

    /** The receiving side, from what the session is doing. */
    fun receive(state: HomeState): Status = when {
        state.clientPairing != null || state.pairWay != null -> Pairing
        else -> when (state.phase) {
            Phase.Idle -> Ready
            Phase.Looking -> Searching
            Phase.Linking -> Connecting
            Phase.Live -> Connected
            Phase.Failed -> Failed
            Phase.Refused -> Refused
            Phase.Lost -> Lost
            Phase.Closed -> Ended
        }
    }

    /** The sending side, from what the sharing service shows. */
    fun send(state: HomeState): Status = when {
        !state.castRunning -> SendOff
        state.question != null -> SendAsked
        state.window != null -> SendPairing
        state.admitted.isNotEmpty() -> SendWatched
        else -> SendReady
    }

    fun of(state: HomeState): Status = if (state.mode == Mode.Send) send(state) else receive(state)
}

/**
 * The colours of a family in the current theme. The fixed hues lean a tenth
 * of the way towards the theme's primary colour, so they sit well with the
 * wallpaper palette too.
 */
@Composable
fun toneOf(hue: Hue): Tone {
    val scheme = MaterialTheme.colorScheme
    val dark = scheme.background.luminance() < 0.5f
    fun fixed(light: Tone, night: Tone): Tone {
        val base = if (dark) night else light
        return Tone(
            container = lerp(base.container, scheme.primary, 0.10f),
            onContainer = base.onContainer,
            accent = lerp(base.accent, scheme.primary, 0.10f)
        )
    }
    return when (hue) {
        Hue.Primary -> Tone(scheme.primaryContainer, scheme.onPrimaryContainer, scheme.primary)
        Hue.Tertiary -> Tone(scheme.tertiaryContainer, scheme.onTertiaryContainer, scheme.tertiary)
        Hue.Red -> Tone(scheme.errorContainer, scheme.onErrorContainer, scheme.error)
        Hue.Neutral -> Tone(scheme.surfaceContainerHighest, scheme.onSurface, scheme.outline)
        Hue.Amber -> fixed(
            Tone(Color(0xFFFFE08B), Color(0xFF3A2C00), Color(0xFF7A5900)),
            Tone(Color(0xFF5A4300), Color(0xFFFFE08B), Color(0xFFF2C14A))
        )
        Hue.Violet -> fixed(
            Tone(Color(0xFFEADDFF), Color(0xFF21005D), Color(0xFF6750A4)),
            Tone(Color(0xFF4F378B), Color(0xFFEADDFF), Color(0xFFD0BCFF))
        )
        Hue.Green -> fixed(
            Tone(Color(0xFFB7F2C2), Color(0xFF00210B), Color(0xFF1E6C35)),
            Tone(Color(0xFF005226), Color(0xFFB7F2C2), Color(0xFF8BD89A))
        )
        Hue.Pink -> fixed(
            Tone(Color(0xFFFFD8E8), Color(0xFF3B0727), Color(0xFF8E4A6D)),
            Tone(Color(0xFF71335A), Color(0xFFFFD8E8), Color(0xFFFFAFD6))
        )
        Hue.Orange -> fixed(
            Tone(Color(0xFFFFDBC9), Color(0xFF341100), Color(0xFF9A4500)),
            Tone(Color(0xFF763300), Color(0xFFFFDBC9), Color(0xFFFFB68E))
        )
        Hue.Teal -> fixed(
            Tone(Color(0xFFB8EAFF), Color(0xFF001F29), Color(0xFF00677F)),
            Tone(Color(0xFF004E60), Color(0xFFB8EAFF), Color(0xFF5FD4FD))
        )
    }
}
