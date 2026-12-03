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
package com.cuscus.wifiscreenstreaming.input

import android.content.SharedPreferences

/*
 * Module: input/settings (Android)
 *
 * How the touch surface of the stage behaves while this device controls
 * another one. Only the feel of the surface lives here: nothing in it
 * says what is typed or where the pointer goes, and it is kept in the
 * ordinary settings of the application.
 */

enum class PointerMode { ABSOLUTE, TRACKPAD }

/** What two fingers moving apart or together do. */
enum class Pinch {
    /** Zoom the picture on this device; the other screen does not change. */
    LOCAL_ZOOM,
    /** Ctrl and the wheel on the other device: the zoom of its applications. */
    REMOTE_ZOOM
}

/** What three and four fingers do, beyond the tap of three (middle click). */
enum class Gestures {
    OFF,
    /** Windows: task view, show the desktop, Alt+Tab, Ctrl+Win+arrows. */
    WINDOWS,
    /** GNOME: overview, Alt+Tab, Super+Page Up/Down. */
    GNOME,
    /** KDE Plasma: overview, show the desktop, Alt+Tab, Ctrl+Meta+arrows. */
    KDE,
    /** Three fingers drag with the left button held, as on macOS. */
    DRAG
}

data class PadSettings(
    val startMode: PointerMode = PointerMode.TRACKPAD,
    /** Multiplier of the speed of the pointer. */
    val sensitivity: Float = 1.0f,
    val acceleration: Boolean = true,
    val tapToClick: Boolean = true,
    /** Tap, then touch again and move: a drag, without a click before it. */
    val tapDrag: Boolean = true,
    /** During a drag the finger may lift and come back within 0.7 s. */
    val dragLock: Boolean = false,
    /** Content follows the fingers, as on phones. */
    val naturalScroll: Boolean = true,
    val scrollSpeed: Float = 1.0f,
    val inertia: Boolean = true,
    val pinch: Pinch = Pinch.LOCAL_ZOOM,
    val gestures: Gestures = Gestures.OFF
) {
    fun save(edit: SharedPreferences.Editor): SharedPreferences.Editor = edit
        .putString(KEY_MODE, startMode.name)
        .putFloat(KEY_SENSITIVITY, sensitivity)
        .putBoolean(KEY_ACCELERATION, acceleration)
        .putBoolean(KEY_TAP, tapToClick)
        .putBoolean(KEY_TAP_DRAG, tapDrag)
        .putBoolean(KEY_DRAG_LOCK, dragLock)
        .putBoolean(KEY_NATURAL, naturalScroll)
        .putFloat(KEY_SCROLL_SPEED, scrollSpeed)
        .putBoolean(KEY_INERTIA, inertia)
        .putString(KEY_PINCH, pinch.name)
        .putString(KEY_GESTURES, gestures.name)

    companion object {
        private const val KEY_MODE = "pad.mode"
        private const val KEY_SENSITIVITY = "pad.sensitivity"
        private const val KEY_ACCELERATION = "pad.acceleration"
        private const val KEY_TAP = "pad.tap"
        private const val KEY_TAP_DRAG = "pad.tapDrag"
        private const val KEY_DRAG_LOCK = "pad.dragLock"
        private const val KEY_NATURAL = "pad.natural"
        private const val KEY_SCROLL_SPEED = "pad.scrollSpeed"
        private const val KEY_INERTIA = "pad.inertia"
        private const val KEY_PINCH = "pad.pinch"
        private const val KEY_GESTURES = "pad.gestures"

        val SENSITIVITIES = listOf(0.6f, 1.0f, 1.4f, 2.0f)
        val SCROLL_SPEEDS = listOf(0.6f, 1.0f, 1.5f, 2.2f)

        fun load(p: SharedPreferences): PadSettings {
            val d = PadSettings()
            return PadSettings(
                startMode = enumOr(p.getString(KEY_MODE, null), d.startMode),
                sensitivity = p.getFloat(KEY_SENSITIVITY, d.sensitivity).coerceIn(0.3f, 3f),
                acceleration = p.getBoolean(KEY_ACCELERATION, d.acceleration),
                tapToClick = p.getBoolean(KEY_TAP, d.tapToClick),
                tapDrag = p.getBoolean(KEY_TAP_DRAG, d.tapDrag),
                dragLock = p.getBoolean(KEY_DRAG_LOCK, d.dragLock),
                naturalScroll = p.getBoolean(KEY_NATURAL, d.naturalScroll),
                scrollSpeed = p.getFloat(KEY_SCROLL_SPEED, d.scrollSpeed).coerceIn(0.3f, 3f),
                inertia = p.getBoolean(KEY_INERTIA, d.inertia),
                pinch = enumOr(p.getString(KEY_PINCH, null), d.pinch),
                gestures = enumOr(p.getString(KEY_GESTURES, null), d.gestures)
            )
        }

        private inline fun <reified E : Enum<E>> enumOr(name: String?, fallback: E): E =
            enumValues<E>().firstOrNull { it.name == name } ?: fallback
    }
}
