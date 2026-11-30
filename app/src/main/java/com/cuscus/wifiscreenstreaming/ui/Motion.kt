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

import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.spring
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ProvidableCompositionLocal
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.compositionLocalOf

/*
 * Module: ui/motion (Android)
 *
 * The springs of the whole interface, from the Material 3 Expressive motion
 * tokens. Two families, as the guidelines ask:
 *  - spatial: position, size, shape. In the expressive scheme they overshoot
 *    a little (fast about 9 percent, default and slow about 1.5 percent);
 *  - effects: colour and opacity. Critically damped: an alpha never goes
 *    past its end value.
 * Three speeds each: fast for small controls, default for cards and panels,
 * slow for what covers the whole screen.
 *
 * Calm motion (a setting, and always on when Android's animations are off)
 * swaps the spatial springs for the standard scheme's, which do not bounce,
 * and lets the decorations that turn and breathe slow almost to a stop.
 */

/** True when the person asked for fewer bounces, or Android has its animations off. */
val LocalCalmMotion: ProvidableCompositionLocal<Boolean> = compositionLocalOf { false }

object Motion {

    // Expressive spatial tokens: damping ratio and stiffness.
    private const val FAST_DAMPING = 0.6f
    private const val FAST_STIFFNESS = 800f
    private const val DEFAULT_DAMPING = 0.8f
    private const val DEFAULT_STIFFNESS = 380f
    private const val SLOW_DAMPING = 0.8f
    private const val SLOW_STIFFNESS = 200f

    // Standard spatial tokens, used for calm motion.
    private const val CALM_DAMPING = 0.9f
    private const val CALM_FAST_STIFFNESS = 1400f
    private const val CALM_DEFAULT_STIFFNESS = 700f
    private const val CALM_SLOW_STIFFNESS = 300f

    // Effects tokens: the same in both schemes.
    private const val EFFECTS_FAST_STIFFNESS = 3800f
    private const val EFFECTS_DEFAULT_STIFFNESS = 1600f
    private const val EFFECTS_SLOW_STIFFNESS = 800f

    @Composable
    @ReadOnlyComposable
    fun <T> fastSpatial(): FiniteAnimationSpec<T> = if (LocalCalmMotion.current) {
        spring(dampingRatio = CALM_DAMPING, stiffness = CALM_FAST_STIFFNESS)
    } else {
        spring(dampingRatio = FAST_DAMPING, stiffness = FAST_STIFFNESS)
    }

    @Composable
    @ReadOnlyComposable
    fun <T> defaultSpatial(): FiniteAnimationSpec<T> = if (LocalCalmMotion.current) {
        spring(dampingRatio = CALM_DAMPING, stiffness = CALM_DEFAULT_STIFFNESS)
    } else {
        spring(dampingRatio = DEFAULT_DAMPING, stiffness = DEFAULT_STIFFNESS)
    }

    @Composable
    @ReadOnlyComposable
    fun <T> slowSpatial(): FiniteAnimationSpec<T> = if (LocalCalmMotion.current) {
        spring(dampingRatio = CALM_DAMPING, stiffness = CALM_SLOW_STIFFNESS)
    } else {
        spring(dampingRatio = SLOW_DAMPING, stiffness = SLOW_STIFFNESS)
    }

    fun <T> fastEffects(): FiniteAnimationSpec<T> = spring(dampingRatio = 1f, stiffness = EFFECTS_FAST_STIFFNESS)

    fun <T> defaultEffects(): FiniteAnimationSpec<T> = spring(dampingRatio = 1f, stiffness = EFFECTS_DEFAULT_STIFFNESS)

    fun <T> slowEffects(): FiniteAnimationSpec<T> = spring(dampingRatio = 1f, stiffness = EFFECTS_SLOW_STIFFNESS)

    /**
     * How much of their speed the endless decorations keep (spinning shapes,
     * breathing, sonar waves): all of it normally, a tenth with calm motion.
     */
    @Composable
    @ReadOnlyComposable
    fun ambient(): Float = if (LocalCalmMotion.current) 0.1f else 1f
}
