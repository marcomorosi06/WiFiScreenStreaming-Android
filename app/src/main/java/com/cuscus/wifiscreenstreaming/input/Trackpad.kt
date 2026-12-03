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
import android.os.Handler
import android.os.Looper
import android.view.Choreographer
import android.view.MotionEvent
import com.cuscus.wifiscreenstreaming.core.BUTTON_LEFT
import com.cuscus.wifiscreenstreaming.core.BUTTON_MIDDLE
import com.cuscus.wifiscreenstreaming.core.BUTTON_RIGHT
import com.cuscus.wifiscreenstreaming.core.Vk
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.ln
import kotlin.math.max

/** Where the gestures of the touch surface go. Every call is on the main thread. */
interface PadOutput {
    /** The pointer at x, y, each from 0 to 1 across the picture (MOUSE_ABS, section 33.3). */
    fun pointer(x: Float, y: Float)
    fun button(button: Int, down: Boolean)
    /** In 1/120 of a notch, positive down and right (section 33.1). */
    fun scroll(vertical: Int, horizontal: Int)
    fun key(vk: Int, down: Boolean)
    /** Zoom the picture on this device by [factor] around a point of the touch surface. */
    fun zoomBy(factor: Float, focusX: Float, focusY: Float)
    /** A zoom gesture ended. */
    fun zoomEnd()
    fun feel(kind: Feel, strength: Float = 1f)
}

/*
 * Module: input/trackpad (Android)
 *
 * The touch surface of the stage as a precision touchpad. One finger moves
 * the pointer with acceleration; a tap of one, two or three fingers clicks
 * left, right or middle; tap and touch again to drag; hold one finger to
 * drag; two fingers scroll smoothly on both axes, with inertia, or pinch to
 * zoom; three and four fingers make the gestures of the desktop when they
 * are turned on. In the direct mode the finger is the pointer instead.
 *
 * The pointer is kept here, from 0 to 1 across the picture, and sent as
 * MOUSE_ABS: this device always knows where it is, so the zoomed picture
 * can follow it, and the other device's own acceleration never adds to
 * this one. Lifting or adding a finger never moves the pointer: every
 * motion is measured only on the fingers present in two events in a row.
 *
 * Nothing here keeps what is typed or where the pointer went beyond the
 * gesture in progress; cancel() releases every button and key it holds.
 */
class Trackpad(private val out: PadOutput, private val density: Float) {

    var settings = PadSettings()
    var mode = PointerMode.TRACKPAD

    /** The rectangle of the picture on the touch surface, for the direct mode. */
    var picture: () -> RectF? = { null }

    /** The size of the picture in its own pixels, for the speed of the pointer. */
    var pictureSize: Pair<Int, Int> = 1920 to 1080

    private enum class Phase { NONE, ONE, POINT, HOLD, AFTER, TWO, SCROLL, PINCH, HOLD2, MANY, SWIPE, DRAG3, IGNORED }

    private val handler = Handler(Looper.getMainLooper())

    private var phase = Phase.NONE
    private val last = HashMap<Int, FloatArray>()
    private val start = HashMap<Int, FloatArray>()
    private var startCx = 0f
    private var startCy = 0f
    private var gestureAt = 0L
    private var lastMoveAt = 0L
    private var most = 0
    private var travel = 0f
    private var moved = false

    private var px = 0.5f
    private var py = 0.5f
    private var speed = 0f

    private val buttons = HashSet<Int>()
    private val held = LinkedHashSet<Int>()

    private var tapUpPending = false
    private var secondTouch = false
    private var dragLocked = false

    private var scrollV = 0f
    private var scrollH = 0f
    private var detentAcc = 0f
    private var axis = 0
    private var velV = 0f
    private var velH = 0f
    private var flingV = 0f
    private var flingH = 0f
    private var flingAt = 0L

    private var startDist = 0f
    private var prevDist = 0f
    private var pinchLog = 0f

    private var altHeld = false
    private var swipeSteps = false
    private var swipeAcc = 0f

    private val slop: Float get() = 8f * density

    private val holdCheck = Runnable { onHold() }
    private val hold2Check = Runnable { onHold2() }
    private val tapUp = Runnable {
        if (tapUpPending) {
            tapUpPending = false
            release(BUTTON_LEFT)
        }
    }
    private val lockEnd = Runnable {
        if (dragLocked) {
            dragLocked = false
            release(BUTTON_LEFT)
            out.feel(Feel.DROP)
        }
    }

    // ------------------------------------------------------------ inertia

    private var inertiaOn = false
    private var inertiaAt = 0L
    private var inertiaStarted = 0L

    private val frame = object : Choreographer.FrameCallback {
        override fun doFrame(frameTimeNanos: Long) {
            if (!inertiaOn) return
            val dt = if (inertiaAt == 0L) 16f else ((frameTimeNanos - inertiaAt) / 1_000_000f).coerceIn(1f, 50f)
            inertiaAt = frameTimeNanos
            emitScroll(velV * dt, velH * dt, inertial = true)
            val k = exp(-dt / INERTIA_MS)
            velV *= k
            velH *= k
            val elapsed = (frameTimeNanos - inertiaStarted) / 1_000_000L
            if (abs(velV) + abs(velH) < INERTIA_STOP || elapsed > 3_000L) {
                inertiaOn = false
                return
            }
            Choreographer.getInstance().postFrameCallback(this)
        }
    }

    private fun startInertia(v: Float, h: Float) {
        if (!settings.inertia || abs(v) + abs(h) < INERTIA_START) return
        velV = v
        velH = h
        inertiaOn = true
        inertiaAt = 0L
        inertiaStarted = System.nanoTime()
        Choreographer.getInstance().postFrameCallback(frame)
    }

    private fun stopInertia() {
        if (!inertiaOn) return
        inertiaOn = false
        Choreographer.getInstance().removeFrameCallback(frame)
    }

    // ------------------------------------------------------------ entry points

    /** At the start of a grant: the pointer at the centre, so both sides agree on where it is. */
    fun begin() {
        px = 0.5f
        py = 0.5f
        if (mode == PointerMode.TRACKPAD) out.pointer(px, py)
    }

    fun onTouch(e: MotionEvent): Boolean {
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> down(e)
            MotionEvent.ACTION_POINTER_DOWN -> pointerDown(e)
            MotionEvent.ACTION_MOVE -> move(e)
            MotionEvent.ACTION_POINTER_UP -> pointerUp(e)
            MotionEvent.ACTION_UP -> up(e)
            MotionEvent.ACTION_CANCEL -> cancel()
        }
        return true
    }

    /** A mouse hovering over the surface, in its coordinates. */
    fun hoverAt(x: Float, y: Float) = pointAt(x, y)

    /** A captured mouse: [dx], [dy] are its own counts. */
    fun mouseBy(dx: Float, dy: Float) {
        val (w, h) = pictureSize
        px = (px + dx * settings.sensitivity / w.coerceAtLeast(1)).coerceIn(0f, 1f)
        py = (py + dy * settings.sensitivity / h.coerceAtLeast(1)).coerceIn(0f, 1f)
        out.pointer(px, py)
    }

    /** Where the pointer is, from 0 to 1 across the picture. */
    val pointerX: Float get() = px
    val pointerY: Float get() = py

    /** Releases every button and key held, stops every timer and the inertia. */
    fun cancel() {
        handler.removeCallbacks(holdCheck)
        handler.removeCallbacks(hold2Check)
        handler.removeCallbacks(tapUp)
        handler.removeCallbacks(lockEnd)
        stopInertia()
        if (phase == Phase.PINCH) out.zoomEnd()
        tapUpPending = false
        secondTouch = false
        dragLocked = false
        endSwipe()
        for (b in buttons.toList()) release(b)
        for (k in held.toList()) keyUp(k)
        phase = Phase.NONE
        last.clear()
        start.clear()
    }

    // ------------------------------------------------------------ the gesture

    private fun down(e: MotionEvent) {
        stopInertia()
        handler.removeCallbacks(holdCheck)
        handler.removeCallbacks(hold2Check)
        last.clear()
        start.clear()
        record(e)
        gestureAt = e.eventTime
        lastMoveAt = e.eventTime
        most = 1
        travel = 0f
        moved = false
        speed = 0f
        if (dragLocked) {
            // The finger came back in time: the drag goes on.
            handler.removeCallbacks(lockEnd)
            dragLocked = false
            phase = Phase.HOLD
            return
        }
        secondTouch = tapUpPending
        if (secondTouch) handler.removeCallbacks(tapUp)
        phase = Phase.ONE
        if (mode == PointerMode.ABSOLUTE) pointAt(e.getX(0), e.getY(0))
        handler.postDelayed(holdCheck, HOLD_MS)
    }

    private fun pointerDown(e: MotionEvent) {
        record(e)
        val count = e.pointerCount
        most = max(most, count)
        handler.removeCallbacks(holdCheck)
        if (tapUpPending) {
            tapUpPending = false
            secondTouch = false
            release(BUTTON_LEFT)
        }
        when (phase) {
            // A finger more never breaks a drag or a held button.
            Phase.HOLD, Phase.HOLD2, Phase.DRAG3, Phase.IGNORED, Phase.SWIPE, Phase.SCROLL, Phase.PINCH -> return
            else -> {}
        }
        if (count >= 5) {
            // A palm, or the whole hand: nothing until every finger is up.
            handler.removeCallbacks(hold2Check)
            for (b in buttons.toList()) release(b)
            phase = Phase.IGNORED
            return
        }
        if (mode == PointerMode.ABSOLUTE) release(BUTTON_LEFT)
        if (count == 2) {
            phase = Phase.TWO
            resetStarts()
            startDist = spread(e)
            prevDist = startDist
            handler.postDelayed(hold2Check, HOLD2_MS)
        } else {
            handler.removeCallbacks(hold2Check)
            phase = Phase.MANY
            resetStarts()
        }
    }

    private fun move(e: MotionEvent) {
        var sx = 0f
        var sy = 0f
        var n = 0
        for (i in 0 until e.pointerCount) {
            val prev = last[e.getPointerId(i)] ?: continue
            sx += e.getX(i) - prev[0]
            sy += e.getY(i) - prev[1]
            n++
        }
        val dx = if (n > 0) sx / n else 0f
        val dy = if (n > 0) sy / n else 0f
        val dt = (e.eventTime - lastMoveAt).coerceAtLeast(1L)
        lastMoveAt = e.eventTime
        for (i in 0 until e.pointerCount) {
            val s = start[e.getPointerId(i)] ?: continue
            travel = max(travel, hypot(e.getX(i) - s[0], e.getY(i) - s[1]))
        }
        record(e)
        if (travel > slop) moved = true

        when (phase) {
            Phase.ONE -> if (travel > slop) {
                handler.removeCallbacks(holdCheck)
                if (secondTouch && tapUpPending && settings.tapDrag && mode == PointerMode.TRACKPAD) {
                    // Tap and touch again: the left button of the tap stays down for the drag.
                    tapUpPending = false
                    secondTouch = false
                    phase = Phase.HOLD
                    out.feel(Feel.GRAB)
                } else {
                    if (tapUpPending) {
                        tapUpPending = false
                        secondTouch = false
                        release(BUTTON_LEFT)
                    }
                    phase = Phase.POINT
                    // Direct mode: dragging on the picture drags with the left button.
                    if (mode == PointerMode.ABSOLUTE) press(BUTTON_LEFT)
                }
                pointerBy(dx, dy, dt, e)
            }
            Phase.POINT, Phase.HOLD, Phase.HOLD2, Phase.DRAG3 -> pointerBy(dx, dy, dt, e)
            Phase.AFTER -> if (travel > slop) {
                phase = Phase.POINT
                pointerBy(dx, dy, dt, e)
            }
            Phase.TWO -> decideTwo(e, dx, dy, dt)
            Phase.SCROLL -> scrollBy(dx, dy, dt)
            Phase.PINCH -> pinch(e)
            Phase.MANY -> decideMany(e, dx, dy, dt)
            Phase.SWIPE -> swipeBy(dx)
            Phase.NONE, Phase.IGNORED -> {}
        }
    }

    private fun pointerUp(e: MotionEvent) {
        val gone = e.getPointerId(e.actionIndex)
        last.remove(gone)
        start.remove(gone)
        val left = e.pointerCount - 1
        when (phase) {
            Phase.SCROLL -> if (left < 2) {
                flingV = velV
                flingH = velH
                flingAt = e.eventTime
                toAfter()
            }
            Phase.PINCH -> if (left < 2) {
                out.zoomEnd()
                toAfter()
            }
            Phase.TWO -> if (left < 2) {
                handler.removeCallbacks(hold2Check)
                toAfter()
            }
            Phase.MANY -> if (left < 2) toAfter()
            else -> {}
        }
    }

    private fun up(e: MotionEvent) {
        handler.removeCallbacks(holdCheck)
        handler.removeCallbacks(hold2Check)
        val duration = e.eventTime - gestureAt
        when (phase) {
            Phase.ONE -> oneUp(duration)
            Phase.TWO, Phase.MANY, Phase.AFTER -> {
                if (!moved && settings.tapToClick && most >= 2 && duration <= MULTI_TAP_MS) {
                    if (most == 2) {
                        click(BUTTON_RIGHT)
                        out.feel(Feel.SECONDARY)
                    } else {
                        click(BUTTON_MIDDLE)
                        out.feel(Feel.MIDDLE)
                    }
                } else if (phase == Phase.AFTER && e.eventTime - flingAt < 80L) {
                    startInertia(flingV, flingH)
                }
            }
            Phase.SCROLL -> if (e.eventTime - lastMoveAt < 60L) startInertia(velV, velH)
            Phase.PINCH -> out.zoomEnd()
            Phase.HOLD -> if (mode == PointerMode.TRACKPAD && settings.dragLock) {
                dragLocked = true
                handler.postDelayed(lockEnd, LOCK_MS)
            } else {
                release(BUTTON_LEFT)
                out.feel(Feel.DROP)
            }
            Phase.POINT -> if (mode == PointerMode.ABSOLUTE) release(BUTTON_LEFT)
            Phase.HOLD2 -> release(BUTTON_RIGHT)
            Phase.DRAG3 -> {
                release(BUTTON_LEFT)
                out.feel(Feel.DROP)
            }
            Phase.SWIPE -> endSwipe()
            Phase.NONE, Phase.IGNORED -> {}
        }
        phase = Phase.NONE
        secondTouch = false
        last.clear()
        start.clear()
    }

    private fun oneUp(duration: Long) {
        if (secondTouch && tapUpPending) {
            // The second tap: the first click ends here, and a second follows (a double click).
            tapUpPending = false
            release(BUTTON_LEFT)
            if (duration <= TAP_MS) {
                click(BUTTON_LEFT)
                out.feel(Feel.CLICK)
            }
            return
        }
        if (!settings.tapToClick || duration > TAP_MS) return
        if (mode == PointerMode.TRACKPAD && settings.tapDrag) {
            // Down now, up a moment later unless the finger comes back to drag.
            press(BUTTON_LEFT)
            tapUpPending = true
            handler.postDelayed(tapUp, DOUBLE_MS)
        } else {
            click(BUTTON_LEFT)
        }
        out.feel(Feel.CLICK)
    }

    private fun onHold() {
        if (phase != Phase.ONE || moved) return
        if (mode == PointerMode.ABSOLUTE) {
            // Direct mode: holding is the right click, as on touch screens.
            click(BUTTON_RIGHT)
            out.feel(Feel.SECONDARY)
            phase = Phase.IGNORED
            return
        }
        if (tapUpPending) {
            tapUpPending = false
            secondTouch = false
        } else {
            press(BUTTON_LEFT)
        }
        phase = Phase.HOLD
        out.feel(Feel.GRAB)
    }

    private fun onHold2() {
        if (phase != Phase.TWO || moved) return
        press(BUTTON_RIGHT)
        phase = Phase.HOLD2
        out.feel(Feel.SECONDARY)
    }

    private fun toAfter() {
        phase = Phase.AFTER
        resetStarts()
        travel = 0f
    }

    // ------------------------------------------------------------ pointer

    private fun pointerBy(dx: Float, dy: Float, dt: Long, e: MotionEvent) {
        if (mode == PointerMode.ABSOLUTE) {
            pointAt(e.getX(0), e.getY(0))
            return
        }
        val ddx = dx / density
        val ddy = dy / density
        val v = hypot(ddx, ddy) / dt
        speed = if (speed == 0f) v else speed * 0.5f + v * 0.5f
        val gain = settings.sensitivity * if (settings.acceleration) accel(speed) else 1.6f
        val (w, h) = pictureSize
        px = (px + ddx * gain / w.coerceAtLeast(1)).coerceIn(0f, 1f)
        py = (py + ddy * gain / h.coerceAtLeast(1)).coerceIn(0f, 1f)
        out.pointer(px, py)
    }

    /** Pixels of the picture per dp of the finger, from the speed in dp per ms. */
    private fun accel(v: Float): Float {
        val t = ((v - 0.05f) / (1.2f - 0.05f)).coerceIn(0f, 1f)
        val s = t * t * (3f - 2f * t)
        return 0.8f + 2.4f * s
    }

    private fun pointAt(x: Float, y: Float) {
        val r = picture() ?: return
        if (r.width() <= 0f || r.height() <= 0f) return
        px = ((x - r.left) / r.width()).coerceIn(0f, 1f)
        py = ((y - r.top) / r.height()).coerceIn(0f, 1f)
        out.pointer(px, py)
    }

    // ------------------------------------------------------------ two fingers

    private fun decideTwo(e: MotionEvent, dx: Float, dy: Float, dt: Long) {
        if (e.pointerCount < 2) return
        val spreadNow = spread(e)
        val changed = abs(spreadNow - startDist)
        val (cx, cy) = centroid(e)
        val shifted = hypot(cx - startCx, cy - startCy)
        if (changed > 2.5f * slop && changed > shifted) {
            handler.removeCallbacks(hold2Check)
            phase = Phase.PINCH
            prevDist = spreadNow
            pinchLog = 0f
        } else if (shifted > slop) {
            handler.removeCallbacks(hold2Check)
            phase = Phase.SCROLL
            val ax = abs(cx - startCx)
            val ay = abs(cy - startCy)
            axis = when {
                ay > 1.6f * ax -> 1
                ax > 1.6f * ay -> 2
                else -> 0
            }
            scrollV = 0f
            scrollH = 0f
            velV = 0f
            velH = 0f
            detentAcc = 0f
            scrollBy(dx, dy, dt)
        }
    }

    private fun scrollBy(dx: Float, dy: Float, dt: Long) {
        val k = SCROLL_UNITS_PER_DP * settings.scrollSpeed / density
        val sign = if (settings.naturalScroll) -1f else 1f
        var uv = sign * dy * k
        var uh = sign * dx * k
        when (axis) {
            1 -> uh = 0f
            2 -> uv = 0f
        }
        velV = velV * 0.4f + (uv / dt) * 0.6f
        velH = velH * 0.4f + (uh / dt) * 0.6f
        emitScroll(uv, uh, inertial = false)
    }

    private fun emitScroll(uv: Float, uh: Float, inertial: Boolean) {
        scrollV += uv
        scrollH += uh
        val v = scrollV.toInt()
        val h = scrollH.toInt()
        scrollV -= v
        scrollH -= h
        if (v != 0 || h != 0) out.scroll(v.coerceIn(-1920, 1920), h.coerceIn(-1920, 1920))
        detentAcc += abs(uv) + abs(uh)
        if (detentAcc >= 120f) {
            detentAcc %= 120f
            val strength = if (inertial) ((abs(velV) + abs(velH)) / 3f).coerceIn(0f, 1f) * 0.6f else 1f
            out.feel(Feel.DETENT, strength)
        }
    }

    private fun pinch(e: MotionEvent) {
        if (e.pointerCount < 2) return
        val spreadNow = spread(e)
        if (prevDist <= 0f || spreadNow <= 0f) {
            prevDist = spreadNow
            return
        }
        val factor = spreadNow / prevDist
        prevDist = spreadNow
        if (settings.pinch == Pinch.LOCAL_ZOOM) {
            val (cx, cy) = centroid(e)
            out.zoomBy(factor, cx, cy)
            return
        }
        // Ctrl and the wheel on the other device, one notch per 12% of spread.
        pinchLog += ln(factor)
        while (pinchLog > PINCH_STEP) {
            remoteZoom(true)
            pinchLog -= PINCH_STEP
        }
        while (pinchLog < -PINCH_STEP) {
            remoteZoom(false)
            pinchLog += PINCH_STEP
        }
    }

    private fun remoteZoom(closer: Boolean) {
        keyDown(Vk.CONTROL)
        out.scroll(if (closer) -120 else 120, 0)
        keyUp(Vk.CONTROL)
        out.feel(Feel.DETENT, 0.8f)
    }

    // ------------------------------------------------------------ three and four fingers

    private fun decideMany(e: MotionEvent, dx: Float, dy: Float, dt: Long) {
        val (cx, cy) = centroid(e)
        val tx = cx - startCx
        val ty = cy - startCy
        val shifted = hypot(tx, ty)
        if (settings.gestures == Gestures.DRAG) {
            if (e.pointerCount == 3 && shifted > slop) {
                phase = Phase.DRAG3
                press(BUTTON_LEFT)
                out.feel(Feel.GRAB)
                pointerBy(dx, dy, dt, e)
            }
            return
        }
        if (settings.gestures == Gestures.OFF || shifted < SWIPE_DP * density) return
        val fingers = e.pointerCount
        phase = Phase.SWIPE
        swipeSteps = false
        swipeAcc = 0f
        out.feel(Feel.GESTURE)
        if (abs(tx) > abs(ty)) sideways(tx > 0, fingers) else upDown(ty < 0)
    }

    private fun sideways(right: Boolean, fingers: Int) {
        if (fingers == 3) {
            // The switcher of the windows: Alt held while the fingers stay, Tab at every step.
            keyDown(Vk.ALT)
            altHeld = true
            swipeSteps = true
            tab(right)
            return
        }
        when (settings.gestures) {
            Gestures.WINDOWS -> combo(Vk.CONTROL, Vk.WINDOWS, if (right) Vk.RIGHT else Vk.LEFT)
            Gestures.GNOME -> combo(Vk.WINDOWS, if (right) Vk.PAGE_DOWN else Vk.PAGE_UP)
            Gestures.KDE -> combo(Vk.CONTROL, Vk.WINDOWS, if (right) Vk.RIGHT else Vk.LEFT)
            else -> {}
        }
    }

    private fun upDown(up: Boolean) {
        when (settings.gestures) {
            Gestures.WINDOWS -> if (up) combo(Vk.WINDOWS, Vk.TAB) else combo(Vk.WINDOWS, KEY_D)
            Gestures.GNOME -> if (up) combo(Vk.WINDOWS)
            Gestures.KDE -> if (up) combo(Vk.WINDOWS, KEY_W) else combo(Vk.WINDOWS, KEY_D)
            else -> {}
        }
    }

    private fun swipeBy(dx: Float) {
        if (!swipeSteps) return
        swipeAcc += dx / density
        while (swipeAcc > SWIPE_STEP_DP) {
            tab(true)
            swipeAcc -= SWIPE_STEP_DP
        }
        while (swipeAcc < -SWIPE_STEP_DP) {
            tab(false)
            swipeAcc += SWIPE_STEP_DP
        }
    }

    private fun tab(forward: Boolean) {
        if (forward) {
            combo(Vk.TAB)
        } else {
            keyDown(Vk.SHIFT)
            combo(Vk.TAB)
            keyUp(Vk.SHIFT)
        }
        out.feel(Feel.DETENT, 1f)
    }

    private fun endSwipe() {
        if (altHeld) {
            keyUp(Vk.ALT)
            altHeld = false
        }
        swipeSteps = false
    }

    // ------------------------------------------------------------ buttons and keys

    private fun press(button: Int) {
        if (buttons.add(button)) out.button(button, true)
    }

    private fun release(button: Int) {
        if (buttons.remove(button)) out.button(button, false)
    }

    private fun click(button: Int) {
        release(button)
        out.button(button, true)
        out.button(button, false)
    }

    private fun keyDown(vk: Int) {
        if (held.add(vk)) out.key(vk, true)
    }

    private fun keyUp(vk: Int) {
        if (held.remove(vk)) out.key(vk, false)
    }

    private fun combo(vararg keys: Int) {
        for (k in keys) keyDown(k)
        for (k in keys.reversed()) keyUp(k)
    }

    // ------------------------------------------------------------ geometry

    private fun record(e: MotionEvent) {
        for (i in 0 until e.pointerCount) {
            val id = e.getPointerId(i)
            val here = floatArrayOf(e.getX(i), e.getY(i))
            last[id] = here
            if (!start.containsKey(id)) start[id] = here.copyOf()
        }
    }

    private fun resetStarts() {
        start.clear()
        var cx = 0f
        var cy = 0f
        for ((id, pos) in last) {
            start[id] = pos.copyOf()
            cx += pos[0]
            cy += pos[1]
        }
        if (last.isNotEmpty()) {
            startCx = cx / last.size
            startCy = cy / last.size
        }
        travel = 0f
    }

    private fun spread(e: MotionEvent): Float =
        if (e.pointerCount < 2) 0f else hypot(e.getX(0) - e.getX(1), e.getY(0) - e.getY(1))

    private fun centroid(e: MotionEvent): Pair<Float, Float> {
        var cx = 0f
        var cy = 0f
        for (i in 0 until e.pointerCount) {
            cx += e.getX(i)
            cy += e.getY(i)
        }
        val n = e.pointerCount.coerceAtLeast(1)
        return (cx / n) to (cy / n)
    }

    private companion object {
        const val TAP_MS = 180L
        const val MULTI_TAP_MS = 250L
        const val HOLD_MS = 400L
        const val HOLD2_MS = 550L
        const val DOUBLE_MS = 220L
        const val LOCK_MS = 700L
        const val INERTIA_MS = 325f
        const val INERTIA_START = 0.25f
        const val INERTIA_STOP = 0.03f
        /** 1/120 of a notch per dp of the fingers: a notch every 24 dp at speed 1. */
        const val SCROLL_UNITS_PER_DP = 5f
        const val PINCH_STEP = 0.12f
        const val SWIPE_DP = 28f
        const val SWIPE_STEP_DP = 60f
        const val KEY_D = Vk.LETTER_A + 3
        const val KEY_W = Vk.LETTER_A + 22
    }
}
