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
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ProvidableCompositionLocal
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalView

/*
 * Module: ui/haptics (Android)
 *
 * Every kick under the finger goes through here, named by what it means
 * rather than by how it feels: a tap, a toggle, a step of a selector, a
 * yes, a no, something that needs attention. Each one tries the most precise
 * constant the Android version has and falls back to older ones. They go
 * through the view, so they follow the system's own touch feedback setting
 * as well as this application's switch; nothing here vibrates on its own.
 */

val LocalHapticsEnabled: ProvidableCompositionLocal<Boolean> = compositionLocalOf { true }

@Immutable
class AppHaptics(
    private val view: View,
    private val enabled: Boolean
) {

    private fun fire(vararg constants: Int) {
        if (!enabled) return
        for (constant in constants) {
            if (view.performHapticFeedback(constant)) return
        }
    }

    private fun sdk(min: Int, constant: Int): IntArray =
        if (Build.VERSION.SDK_INT >= min) intArrayOf(constant) else IntArray(0)

    private fun chain(vararg groups: IntArray): IntArray =
        groups.fold(IntArray(0)) { acc, g -> acc + g }

    fun tap() = fire(
        HapticFeedbackConstants.KEYBOARD_TAP,
        HapticFeedbackConstants.VIRTUAL_KEY
    )

    fun tick() = fire(
        *chain(
            sdk(34, HapticFeedbackConstants.SEGMENT_TICK),
            intArrayOf(HapticFeedbackConstants.CLOCK_TICK),
            intArrayOf(HapticFeedbackConstants.KEYBOARD_TAP),
            intArrayOf(HapticFeedbackConstants.VIRTUAL_KEY)
        )
    )

    fun toggle(on: Boolean) = fire(
        *chain(
            sdk(34, if (on) HapticFeedbackConstants.TOGGLE_ON else HapticFeedbackConstants.TOGGLE_OFF),
            sdk(30, if (on) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.CLOCK_TICK),
            intArrayOf(HapticFeedbackConstants.KEYBOARD_TAP),
            intArrayOf(HapticFeedbackConstants.VIRTUAL_KEY)
        )
    )

    fun confirm() = fire(
        *chain(
            sdk(30, HapticFeedbackConstants.CONFIRM),
            intArrayOf(HapticFeedbackConstants.LONG_PRESS),
            intArrayOf(HapticFeedbackConstants.VIRTUAL_KEY)
        )
    )

    fun reject() = fire(
        *chain(
            sdk(30, HapticFeedbackConstants.REJECT),
            intArrayOf(HapticFeedbackConstants.LONG_PRESS),
            intArrayOf(HapticFeedbackConstants.VIRTUAL_KEY)
        )
    )

    fun press() = fire(
        HapticFeedbackConstants.VIRTUAL_KEY,
        HapticFeedbackConstants.KEYBOARD_TAP
    )

    fun longPress() = fire(
        HapticFeedbackConstants.LONG_PRESS,
        HapticFeedbackConstants.VIRTUAL_KEY
    )

    fun gestureStart() = fire(
        *chain(
            sdk(30, HapticFeedbackConstants.GESTURE_START),
            intArrayOf(HapticFeedbackConstants.CLOCK_TICK),
            intArrayOf(HapticFeedbackConstants.VIRTUAL_KEY)
        )
    )

    fun gestureEnd() = fire(
        *chain(
            sdk(30, HapticFeedbackConstants.GESTURE_END),
            intArrayOf(HapticFeedbackConstants.CLOCK_TICK),
            intArrayOf(HapticFeedbackConstants.VIRTUAL_KEY)
        )
    )

    /** One step of a selector: the mode switch, a choice among a few values. */
    fun segment() = fire(
        *chain(
            sdk(34, HapticFeedbackConstants.SEGMENT_FREQUENT_TICK),
            intArrayOf(HapticFeedbackConstants.CLOCK_TICK),
            intArrayOf(HapticFeedbackConstants.KEYBOARD_TAP)
        )
    )

    /** Something went the way it should: a session opened, a device paired. */
    fun success() = confirm()

    /** Something did not work: a connection failed or was lost. */
    fun failure() = reject()

    /** Somebody asks something of this device: a request to watch, a code to compare. */
    fun attention() = fire(
        *chain(
            sdk(30, HapticFeedbackConstants.GESTURE_START),
            intArrayOf(HapticFeedbackConstants.LONG_PRESS),
            intArrayOf(HapticFeedbackConstants.VIRTUAL_KEY)
        )
    )
}

@Composable
fun rememberAppHaptics(): AppHaptics {
    val view = LocalView.current
    val enabled = LocalHapticsEnabled.current
    return remember(view, enabled) { AppHaptics(view, enabled) }
}
