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

import android.content.Context
import android.media.AudioAttributes
import android.os.Build
import android.os.SystemClock
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.view.HapticFeedbackConstants
import android.view.View

/** What the finger should feel on the touch surface. */
enum class Feel {
    /** Left click: one crisp click. */
    CLICK,
    /** Right click: two light ticks, close together. */
    SECONDARY,
    /** Middle click: one firm tick. */
    MIDDLE,
    /** A button held for a drag: a short rise and a click, like gripping. */
    GRAB,
    /** The held button let go: a short fall. */
    DROP,
    /** One notch of scrolling: a faint tick, like the wheel of a mouse. */
    DETENT,
    /** A gesture of three or four fingers was recognised. */
    GESTURE,
    /** The zoom of the picture came back to the whole screen. */
    SNAP
}

/*
 * Module: input/haptics (Android)
 *
 * The feel of the touch surface. Where the vibrator has the primitives of
 * Android 11 (click, tick, low tick, quick rise and fall) they are composed
 * into short, light effects; elsewhere the constants of the view stand in.
 * The effects are marked as touch feedback, so Android's own setting for it
 * applies, and nothing vibrates when the switch of this application is off.
 * Scroll ticks are spaced at least 40 ms apart and fade at speed, so that a
 * long scroll purrs instead of buzzing.
 */
class PadHaptics(context: Context, private val view: View, private val enabled: () -> Boolean) {

    private val vibrator: Vibrator? = runCatching {
        if (Build.VERSION.SDK_INT >= 31) {
            (context.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager)?.defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            context.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
        }
    }.getOrNull()?.takeIf { it.hasVibrator() }

    /**
     * True when [check] says the vibrator can play its primitives (Android 11
     * and later). The constants are written at each call, not passed through
     * an Int parameter: lint wants the named primitives there (WrongConstant).
     */
    private fun supports(check: (Vibrator) -> Boolean): Boolean {
        if (Build.VERSION.SDK_INT < 30) return false
        val v = vibrator ?: return false
        return runCatching { check(v) }.getOrDefault(false)
    }

    private val composed: Boolean = supports {
        Build.VERSION.SDK_INT >= 30 && it.areAllPrimitivesSupported(
            VibrationEffect.Composition.PRIMITIVE_CLICK,
            VibrationEffect.Composition.PRIMITIVE_TICK
        )
    }

    private val lowTick: Boolean = composed && supports {
        Build.VERSION.SDK_INT >= 31 && it.areAllPrimitivesSupported(VibrationEffect.Composition.PRIMITIVE_LOW_TICK)
    }

    private val rise: Boolean = composed && supports {
        Build.VERSION.SDK_INT >= 30 && it.areAllPrimitivesSupported(
            VibrationEffect.Composition.PRIMITIVE_QUICK_RISE,
            VibrationEffect.Composition.PRIMITIVE_QUICK_FALL
        )
    }

    private var lastDetent = 0L

    /** [strength] from 0 to 1 scales the scroll ticks; the other feelings ignore it. */
    fun feel(kind: Feel, strength: Float = 1f) {
        if (!enabled()) return
        if (kind == Feel.DETENT) {
            val now = SystemClock.uptimeMillis()
            if (now - lastDetent < 40) return
            lastDetent = now
        }
        if (composed && compose(kind, strength.coerceIn(0f, 1f))) return
        fallback(kind)
    }

    private fun compose(kind: Feel, strength: Float): Boolean {
        if (Build.VERSION.SDK_INT < 30) return false
        val v = vibrator ?: return false
        val c = VibrationEffect.startComposition()
        when (kind) {
            Feel.CLICK -> c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, 0.55f)
            Feel.SECONDARY -> {
                c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, 0.6f)
                c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, 0.45f, 55)
            }
            Feel.MIDDLE -> c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, 0.8f)
            Feel.GRAB -> {
                if (rise) c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_QUICK_RISE, 0.3f)
                c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, 0.7f)
            }
            Feel.DROP -> {
                if (rise) {
                    c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_QUICK_FALL, 0.35f)
                } else {
                    c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, 0.4f)
                }
            }
            Feel.DETENT -> {
                val scale = 0.08f + 0.22f * strength
                if (lowTick && Build.VERSION.SDK_INT >= 31) {
                    c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_LOW_TICK, scale)
                } else {
                    c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, scale * 0.7f)
                }
            }
            Feel.GESTURE -> {
                c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, 0.5f)
                c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, 0.5f, 35)
            }
            Feel.SNAP -> c.addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, 0.55f)
        }
        return runCatching {
            val effect = c.compose()
            if (Build.VERSION.SDK_INT >= 33) {
                v.vibrate(effect, VibrationAttributes.createForUsage(VibrationAttributes.USAGE_TOUCH))
            } else {
                @Suppress("DEPRECATION")
                v.vibrate(
                    effect,
                    AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION).build()
                )
            }
            true
        }.getOrDefault(false)
    }

    private fun fallback(kind: Feel) {
        val constant = when (kind) {
            Feel.CLICK -> HapticFeedbackConstants.CONTEXT_CLICK
            Feel.SECONDARY -> HapticFeedbackConstants.LONG_PRESS
            Feel.MIDDLE -> HapticFeedbackConstants.CONTEXT_CLICK
            Feel.GRAB -> HapticFeedbackConstants.LONG_PRESS
            Feel.DROP -> HapticFeedbackConstants.CLOCK_TICK
            Feel.DETENT -> HapticFeedbackConstants.CLOCK_TICK
            Feel.GESTURE -> HapticFeedbackConstants.VIRTUAL_KEY
            Feel.SNAP -> HapticFeedbackConstants.CLOCK_TICK
        }
        view.performHapticFeedback(constant)
    }
}
