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

import android.app.Activity
import android.graphics.Rect
import android.os.Build
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.view.inputmethod.InputMethodManager
import com.cuscus.wifiscreenstreaming.MainActivity
import com.cuscus.wifiscreenstreaming.core.InputMessage
import com.cuscus.wifiscreenstreaming.core.Vk
import com.cuscus.wifiscreenstreaming.ui.HomeState
import com.cuscus.wifiscreenstreaming.ui.Pointer
import kotlin.math.roundToInt

/** The shortcuts of the row of keys. */
enum class Shortcut { COPY, PASTE, CUT, UNDO, SELECT_ALL, SWITCH_WINDOW }

/*
 * Module: input (Android)
 *
 * The remote control of a session: the touch surface of the stage, a
 * mouse and a keyboard attached to this device, the soft keyboard and its
 * row of keys. It is attached only while the other device granted control
 * (CONTROL_STATE 1, section 29.2), and detached as soon as it is not:
 * every button and key held is let go, a captured mouse is set free, and
 * the soft keyboard closes. The touch surface and the zoom work on the
 * main thread; attach() and detach() may come from any thread.
 */
class RemoteControl(
    private val activity: Activity,
    private val state: HomeState,
    private val status: (String) -> Unit
) {

    private var sink: KeySink? = null
    private var layer: View? = null
    private var haptics: PadHaptics? = null
    val zoom = StageZoom(state)

    @Volatile
    private var sender: InputSender? = null
    private var pad: Trackpad? = null
    private var mouseButtons = 0

    @Volatile
    var expected = false
        private set

    fun useSink(view: KeySink) {
        sink = view
        view.onText = { value -> guard { typed(value) } }
        view.onBackspace = { guard { keyWithModifiers(Vk.BACK_SPACE) } }
        view.onKey = { event -> guard { onSoftKey(event) } }
        // Captured mouse events go to the focused view: the keyboard sink while it is open.
        view.setOnCapturedPointerListener { _, event -> onCaptured(event) }
    }

    /** The touch surface of the stage: the whole area of the picture, letterbox included. */
    fun useLayer(view: View) {
        layer = view
        haptics = PadHaptics(activity, view) { state.haptics }
        // Focusable for a mouse only: a touch must never take the focus from the
        // soft keyboard (KeySink), or the keyboard would close while typing.
        view.isFocusable = true
        view.isFocusableInTouchMode = false
        view.defaultFocusHighlightEnabled = false
        view.addOnLayoutChangeListener { v, _, _, _, _, _, _, _, _ ->
            zoom.viewW = v.width.toFloat()
            zoom.viewH = v.height.toFloat()
            exclude(v)
        }
        view.setOnCapturedPointerListener { _, event -> onCaptured(event) }
    }

    val active: Boolean get() = sender?.isRunning == true

    fun escape() {
        keyWithModifiers(Vk.ESCAPE)
    }

    fun askForVideo(wanted: Boolean) {
        sender?.wantsVideo(wanted)
    }

    fun attach(send: (InputMessage) -> Unit) {
        detach()
        val created = InputSender(send) { message ->
            activity.runOnUiThread { status(message) }
        }
        sender = created
        expected = true
        activity.runOnUiThread {
            if (sender !== created) return@runOnUiThread
            val settings = state.pad
            val made = Trackpad(Out(created), activity.resources.displayMetrics.density)
            made.settings = settings
            made.mode = settings.startMode
            made.picture = { zoom.picture() }
            made.pictureSize = state.video ?: (1920 to 1080)
            pad = made
            made.begin()
            state.inputLive = true
            state.modifiers = emptySet()
            state.pointer = if (made.mode == PointerMode.TRACKPAD) Pointer.Trackpad else Pointer.Tap
        }
    }

    fun detach() {
        val old = sender
        sender = null
        expected = false
        activity.runOnUiThread {
            pad?.cancel()
            pad = null
            mouseButtons = 0
            old?.stop()
            state.inputLive = false
            state.modifiers = emptySet()
            if (Build.VERSION.SDK_INT >= 26) layer?.let { if (it.hasPointerCapture()) it.releasePointerCapture() }
            hideKeyboard()
        }
    }

    /** The size of the picture changed (CONFIG): the speed of the pointer follows it. */
    fun pictureChanged() {
        pad?.pictureSize = state.video ?: return
    }

    fun settingsChanged() {
        pad?.settings = state.pad
    }

    fun explainDead() {
        val current = sender
        status(
            when {
                current == null -> "you are only watching: ask for control with the mouse button of the bar, and the person on the other device types the code shown here"
                else -> "remote control stopped: ${current.lastError ?: "the other device closed the channel"}"
            }
        )
    }

    // ------------------------------------------------------------ touch and mouse

    /** While only watching: two fingers zoom the picture here, one finger moves it while zoomed. */
    private val watchScale = ScaleGestureDetector(activity, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
        override fun onScale(detector: ScaleGestureDetector): Boolean {
            zoom.zoomBy(detector.scaleFactor, detector.focusX, detector.focusY)
            return true
        }

        override fun onScaleEnd(detector: ScaleGestureDetector) {
            if (zoom.end()) haptics?.feel(Feel.SNAP)
        }
    })
    private var watchX = 0f
    private var watchY = 0f

    fun onWatchTouch(event: MotionEvent) {
        if (pad != null) return
        watchScale.onTouchEvent(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                watchX = event.x
                watchY = event.y
            }
            MotionEvent.ACTION_MOVE -> {
                if (event.pointerCount == 1 && !watchScale.isInProgress) zoom.panBy(event.x - watchX, event.y - watchY)
                watchX = event.x
                watchY = event.y
            }
            MotionEvent.ACTION_POINTER_UP -> {
                // The finger that stays: its own position, so the picture does not jump.
                val stay = if (event.actionIndex == 0) 1 else 0
                watchX = event.getX(stay)
                watchY = event.getY(stay)
            }
        }
    }

    fun onTouch(view: View, event: MotionEvent): Boolean {
        val p = pad ?: return false
        if (PhysicalInput.fromMouse(event)) return onMouse(view, event)
        return p.onTouch(event)
    }

    fun onGeneric(view: View, event: MotionEvent): Boolean {
        val p = pad ?: return false
        return when (event.actionMasked) {
            MotionEvent.ACTION_SCROLL -> {
                wheel(event)
                true
            }
            MotionEvent.ACTION_HOVER_MOVE, MotionEvent.ACTION_HOVER_ENTER -> {
                if (p.mode == PointerMode.ABSOLUTE) p.hoverAt(event.x, event.y) else capture(view)
                true
            }
            else -> false
        }
    }

    private fun onMouse(view: View, event: MotionEvent): Boolean {
        val p = pad ?: return false
        if (p.mode == PointerMode.TRACKPAD) {
            // A mouse on the trackpad: captured, so that it moves the pointer of the other device only.
            capture(view)
        } else {
            p.hoverAt(event.x, event.y)
        }
        pressButtons(event.buttonState)
        if (event.actionMasked == MotionEvent.ACTION_CANCEL) pressButtons(0)
        return true
    }

    private fun capture(view: View) {
        if (Build.VERSION.SDK_INT < 26 || view.hasPointerCapture()) return
        if (!view.hasFocus() && sink?.hasFocus() != true) view.requestFocus()
        view.requestPointerCapture()
    }

    /** A captured mouse: relative motion, buttons and wheel, never seen by this device. */
    private fun onCaptured(event: MotionEvent): Boolean {
        val p = pad ?: return false
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                var dx = event.x
                var dy = event.y
                for (h in 0 until event.historySize) {
                    dx += event.getHistoricalX(h)
                    dy += event.getHistoricalY(h)
                }
                if (event.isFromSource(InputDevice.SOURCE_MOUSE_RELATIVE)) p.mouseBy(dx, dy)
            }
            MotionEvent.ACTION_SCROLL -> wheel(event)
        }
        pressButtons(event.buttonState)
        return true
    }

    private fun pressButtons(now: Int) {
        val s = sender ?: return
        PhysicalInput.buttons.forEach { flag ->
            val was = mouseButtons and flag != 0
            val isDown = now and flag != 0
            if (was == isDown) return@forEach
            val button = PhysicalInput.buttonOf(flag) ?: return@forEach
            s.button(button, isDown)
        }
        mouseButtons = now
    }

    /** A wheel, high resolution and both axes: Android gives notches, positive up and right. */
    private fun wheel(event: MotionEvent) {
        val v = -event.getAxisValue(MotionEvent.AXIS_VSCROLL)
        val h = event.getAxisValue(MotionEvent.AXIS_HSCROLL)
        sender?.scroll((v * 120f).roundToInt(), (h * 120f).roundToInt())
    }

    /** The edges where Android's back gesture would take the swipes of the trackpad. */
    private fun exclude(v: View) {
        if (Build.VERSION.SDK_INT < 29) return
        val d = activity.resources.displayMetrics.density
        val edge = (24 * d).roundToInt()
        // Android grants at most 200 dp of height per edge.
        val tall = (200 * d).roundToInt().coerceAtMost(v.height)
        val top = ((v.height - tall) / 2).coerceAtLeast(0)
        v.systemGestureExclusionRects = listOf(
            Rect(0, top, edge, top + tall),
            Rect(v.width - edge, top, v.width, top + tall)
        )
    }

    // ------------------------------------------------------------ the pointer mode and the zoom

    fun togglePointer() {
        val p = pad ?: return
        p.cancel()
        p.mode = if (p.mode == PointerMode.ABSOLUTE) PointerMode.TRACKPAD else PointerMode.ABSOLUTE
        state.pointer = if (p.mode == PointerMode.TRACKPAD) Pointer.Trackpad else Pointer.Tap
        if (p.mode == PointerMode.ABSOLUTE && Build.VERSION.SDK_INT >= 26) {
            layer?.let { if (it.hasPointerCapture()) it.releasePointerCapture() }
        }
        status(
            if (p.mode == PointerMode.ABSOLUTE) "pointer: the finger is the pointer"
            else "pointer: a touchpad"
        )
    }

    fun zoomReset() {
        zoom.reset()
        haptics?.feel(Feel.SNAP)
    }

    // ------------------------------------------------------------ keys

    /** A key of the row, with the modifiers armed there. */
    fun keyWithModifiers(vk: Int) {
        val s = sender ?: return
        val mods = state.modifiers
        for (m in mods) s.keyDown(m)
        s.key(vk)
        for (m in mods.reversed()) s.keyUp(m)
        if (mods.isNotEmpty()) state.modifiers = emptySet()
    }

    /** Arms or disarms a modifier of the row (Ctrl, Alt, Shift, Super) for the next key. */
    fun toggleModifier(vk: Int) {
        state.modifiers = if (vk in state.modifiers) state.modifiers - vk else state.modifiers + vk
    }

    fun shortcut(kind: Shortcut) {
        val s = sender ?: return
        when (kind) {
            Shortcut.COPY -> combo(s, Vk.CONTROL, Vk.LETTER_A + 2)
            Shortcut.PASTE -> combo(s, Vk.CONTROL, Vk.LETTER_A + 21)
            Shortcut.CUT -> combo(s, Vk.CONTROL, Vk.LETTER_A + 23)
            Shortcut.UNDO -> combo(s, Vk.CONTROL, Vk.LETTER_A + 25)
            Shortcut.SELECT_ALL -> combo(s, Vk.CONTROL, Vk.LETTER_A)
            Shortcut.SWITCH_WINDOW -> combo(s, Vk.ALT, Vk.TAB)
        }
    }

    private fun combo(s: InputSender, vararg keys: Int) {
        for (k in keys) s.keyDown(k)
        for (k in keys.reversed()) s.keyUp(k)
    }

    /**
     * Text from the soft keyboard. Without modifiers it goes as TEXT; with a
     * modifier armed, TEXT cannot carry it (section 33.6), so each character
     * that is a key of its own (a letter, a digit) goes as that key with the
     * modifiers, and the rest is dropped rather than typed without them.
     */
    private fun typed(value: String) {
        val s = sender ?: return
        val mods = state.modifiers
        if (mods.isEmpty()) {
            s.text(value)
            return
        }
        for (ch in value) {
            val vk = keyOfChar(ch) ?: continue
            keyWithModifiers(vk)
            // keyWithModifiers lets the modifiers go after the first key.
            break
        }
    }

    private fun keyOfChar(ch: Char): Int? = when (ch) {
        in 'a'..'z' -> Vk.LETTER_A + (ch - 'a')
        in 'A'..'Z' -> Vk.LETTER_A + (ch - 'A')
        in '0'..'9' -> Vk.DIGIT_0 + (ch - '0')
        ' ' -> Vk.SPACE
        else -> null
    }

    fun onPhysicalKey(event: KeyEvent): Boolean {
        val current = sender ?: return false
        if (!PhysicalInput.fromRealKeyboard(event)) return false

        when (event.keyCode) {
            KeyEvent.KEYCODE_BACK,
            KeyEvent.KEYCODE_HOME,
            KeyEvent.KEYCODE_APP_SWITCH,
            KeyEvent.KEYCODE_VOLUME_UP,
            KeyEvent.KEYCODE_VOLUME_DOWN,
            KeyEvent.KEYCODE_VOLUME_MUTE,
            KeyEvent.KEYCODE_POWER -> return false
        }

        val mapped = PhysicalInput.keyCodeOf(event.keyCode)
        if (mapped != null) {
            when (event.action) {
                KeyEvent.ACTION_DOWN -> if (event.repeatCount == 0) current.keyDown(mapped)
                KeyEvent.ACTION_UP -> current.keyUp(mapped)
                else -> return false
            }
            return true
        }

        if (event.action != KeyEvent.ACTION_DOWN) return event.action == KeyEvent.ACTION_UP
        val typed = printable(event) ?: return false
        current.text(typed)
        return true
    }

    private fun printable(event: KeyEvent): String? {
        val raw = event.unicodeChar
        if (raw == 0) return null

        val code = if (raw and android.view.KeyCharacterMap.COMBINING_ACCENT != 0) {
            raw and android.view.KeyCharacterMap.COMBINING_ACCENT_MASK
        } else {
            raw
        }

        if (code <= 0 || !Character.isValidCodePoint(code)) return null
        if (Character.getType(code) == Character.CONTROL.toInt()) return null
        return runCatching { String(Character.toChars(code)) }.getOrNull()
    }

    fun toggleKeyboard() {
        if (sink?.hasFocus() == true) hideKeyboard() else showKeyboard()
    }

    private fun showKeyboard() {
        val view = sink ?: return
        view.isFocusableInTouchMode = true
        view.requestFocus()
        val manager = activity.getSystemService(Activity.INPUT_METHOD_SERVICE) as InputMethodManager
        // No flag: SHOW_IMPLICIT is deprecated, and the keyboard opens on a tap of the person.
        manager.showSoftInput(view, 0)
        state.keyboardOpen = true
        state.barAtTop = true
        view.postDelayed({ (activity as? MainActivity)?.goFullScreen() }, 250)
    }

    private fun hideKeyboard() {
        val view = sink
        val manager = activity.getSystemService(Activity.INPUT_METHOD_SERVICE) as InputMethodManager
        if (view != null) {
            manager.hideSoftInputFromWindow(view.windowToken, 0)
            view.clearFocus()
        }
        state.keyboardOpen = false
        state.barAtTop = false
        state.modifiers = emptySet()
        (activity as? MainActivity)?.goFullScreen()
    }

    private inline fun guard(body: () -> Unit) {
        try {
            body()
        } catch (e: Exception) {
            status("key ignored: ${e.javaClass.simpleName}")
        }
    }

    /** A key of the soft keyboard: a whole press at its down (it repeats by sending downs again). */
    private fun onSoftKey(event: KeyEvent) {
        if (sender == null || event.action != KeyEvent.ACTION_DOWN) return
        val mapped = PhysicalInput.keyCodeOf(event.keyCode)
        if (mapped != null) {
            keyWithModifiers(mapped)
            return
        }
        printable(event)?.let { typed(it) }
    }

    /** The gestures of the touch surface, to the session, the zoom and the feel. */
    private inner class Out(private val s: InputSender) : PadOutput {
        override fun pointer(x: Float, y: Float) {
            s.moveTo(x, y)
            zoom.follow(x, y)
        }

        override fun button(button: Int, down: Boolean) = s.button(button, down)

        override fun scroll(vertical: Int, horizontal: Int) = s.scroll(vertical, horizontal)

        override fun key(vk: Int, down: Boolean) {
            if (down) s.keyDown(vk) else s.keyUp(vk)
        }

        override fun zoomBy(factor: Float, focusX: Float, focusY: Float) = zoom.zoomBy(factor, focusX, focusY)

        override fun zoomEnd() {
            if (zoom.end()) haptics?.feel(Feel.SNAP)
        }

        override fun feel(kind: Feel, strength: Float) {
            haptics?.feel(kind, strength)
        }
    }
}
