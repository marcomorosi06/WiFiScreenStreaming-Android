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
 * With One each (state.crop) the factor 1 fits the own cell instead of the
 * whole picture, and the pan is measured from the centre of that cell; the
 * picture placed here is still the whole one, so every position on it is
 * a position on the picture of CONFIG.
 * Main thread only.
 */
class StageZoom(private val state: HomeState) {

    /** The size of the area of the stage given to the picture, in pixels. */
    var viewW = 0f
    var viewH = 0f

    /** The size of the whole picture at factor 1, when the part shown ([crop]) fits the stage. */
    private fun fitted(crop: FloatArray = state.crop): Pair<Float, Float>? {
        val v = state.video ?: return null
        if (viewW <= 0f || viewH <= 0f || v.first <= 0 || v.second <= 0) return null
        val cw = v.first * (crop[2] - crop[0])
        val ch = v.second * (crop[3] - crop[1])
        if (cw <= 0f || ch <= 0f) return null
        val s = min(viewW / cw, viewH / ch)
        return (v.first * s) to (v.second * s)
    }

    /** Where the whole picture is on the stage, in pixels. */
    fun picture(): RectF? {
        val crop = state.crop
        val (fw, fh) = fitted(crop) ?: return null
        val w = fw * state.zoom
        val h = fh * state.zoom
        // The centre of the part shown sits at the centre of the stage, moved by the pan.
        val left = viewW / 2f + state.panX - (crop[0] + crop[2]) / 2f * w
        val top = viewH / 2f + state.panY - (crop[1] + crop[3]) / 2f * h
        return RectF(left, top, left + w, top + h)
    }

    /** Where the part shown is on the stage, in pixels: the whole picture, or the own cell. */
    fun shown(): RectF? {
        val crop = state.crop
        val r = picture() ?: return null
        return RectF(r.left + crop[0] * r.width(), r.top + crop[1] * r.height(), r.left + crop[2] * r.width(), r.top + crop[3] * r.height())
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
        val crop = state.crop
        val (fw, fh) = fitted(crop) ?: return
        val maxX = max(0f, (fw * (crop[2] - crop[0]) * state.zoom - viewW) / 2f)
        val maxY = max(0f, (fh * (crop[3] - crop[1]) * state.zoom - viewH) / 2f)
        state.panX = state.panX.coerceIn(-maxX, maxX)
        state.panY = state.panY.coerceIn(-maxY, maxY)
    }

    private companion object {
        const val MAX = 4f
        const val SNAP = 1.08f
        const val MARGIN = 0.15f
    }
}
