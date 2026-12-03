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

import android.graphics.RectF
import com.cuscus.wifiscreenstreaming.ui.HomeState
import kotlin.math.max
import kotlin.math.min

/*
 * Module: input/zoom (Android)
 *
 * The zoom of the picture on this device, which the other device never
 * sees: a factor from 1 (the whole picture fits) to 4, and a pan in pixels
 * of the stage. The stage draws the picture with them (StageScreen), and
 * the touch surface uses the same numbers to know where the picture is.
 * While zoomed, the view follows the pointer so that it never leaves it.
 * Main thread only.
 */
class StageZoom(private val state: HomeState) {

    /** The size of the area of the stage given to the picture, in pixels. */
    var viewW = 0f
    var viewH = 0f

    private fun fitted(): Pair<Float, Float>? {
        val v = state.video ?: return null
        if (viewW <= 0f || viewH <= 0f || v.first <= 0 || v.second <= 0) return null
        val s = min(viewW / v.first, viewH / v.second)
        return (v.first * s) to (v.second * s)
    }

    /** Where the picture is on the stage, in pixels. */
    fun picture(): RectF? {
        val (fw, fh) = fitted() ?: return null
        val w = fw * state.zoom
        val h = fh * state.zoom
        val cx = viewW / 2f + state.panX
        val cy = viewH / 2f + state.panY
        return RectF(cx - w / 2f, cy - h / 2f, cx + w / 2f, cy + h / 2f)
    }

    /** Zooms by [factor], keeping the point under ([fx], [fy]) where it is. */
    fun zoomBy(factor: Float, fx: Float, fy: Float) {
        val z0 = state.zoom
        val z1 = (z0 * factor).coerceIn(1f, MAX)
        if (z1 == z0) return
        val k = z1 / z0
        val cx0 = viewW / 2f + state.panX
        val cy0 = viewH / 2f + state.panY
        state.zoom = z1
        state.panX = fx - (fx - cx0) * k - viewW / 2f
        state.panY = fy - (fy - cy0) * k - viewH / 2f
        clamp()
    }

    /** The end of a pinch: close to 1 it snaps to the whole picture. True when it snapped. */
    fun end(): Boolean {
        if (state.zoom > 1f && state.zoom < SNAP) {
            reset()
            return true
        }
        return false
    }

    fun reset() {
        state.zoom = 1f
        state.panX = 0f
        state.panY = 0f
    }

    /** Moves the zoomed picture by [dx], [dy] pixels (while only watching). */
    fun panBy(dx: Float, dy: Float) {
        if (state.zoom <= 1f) return
        state.panX += dx
        state.panY += dy
        clamp()
    }

    /** Keeps the pointer, at [x], [y] from 0 to 1 across the picture, inside the view. */
    fun follow(x: Float, y: Float) {
        if (state.zoom <= 1f) return
        val r = picture() ?: return
        val px = r.left + x * r.width()
        val py = r.top + y * r.height()
        val mx = viewW * MARGIN
        val my = viewH * MARGIN
        if (px < mx) state.panX += mx - px
        if (px > viewW - mx) state.panX -= px - (viewW - mx)
        if (py < my) state.panY += my - py
        if (py > viewH - my) state.panY -= py - (viewH - my)
        clamp()
    }

    private fun clamp() {
        val (fw, fh) = fitted() ?: return
        val maxX = max(0f, (fw * state.zoom - viewW) / 2f)
        val maxY = max(0f, (fh * state.zoom - viewH) / 2f)
        state.panX = state.panX.coerceIn(-maxX, maxX)
        state.panY = state.panY.coerceIn(-maxY, maxY)
    }

    private companion object {
        const val MAX = 4f
        const val SNAP = 1.08f
        const val MARGIN = 0.15f
    }
}
