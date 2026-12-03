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
package com.cuscus.wifiscreenstreaming.core

/*
 * Module: core/input
 *
 * The input of R as the windows of each system give it, and the key codes
 * of the protocol: KEY carries a usage of the USB HID keyboard page
 * (section 33.4), which T turns into an evdev code for the RemoteDesktop
 * portal. The table here maps the virtual keys of the windows (the AWT
 * numbering, which the Android app maps to as well) to those usages, and
 * evdev codes back to virtual keys for the systems that inject with them.
 */

object Vk {
    const val BACK_SPACE = 8
    const val TAB = 9
    const val ENTER = 10
    const val ESCAPE = 27
    const val PAGE_UP = 33
    const val PAGE_DOWN = 34
    const val END = 35
    const val HOME = 36
    const val LEFT = 37
    const val UP = 38
    const val RIGHT = 39
    const val DOWN = 40
    const val DELETE = 127
    const val INSERT = 155
    const val SHIFT = 16
    const val CONTROL = 17
    const val ALT = 18
    const val ALT_GRAPH = 65406
    const val WINDOWS = 524
    const val CONTEXT_MENU = 525
    const val CAPS_LOCK = 20
    const val NUM_LOCK = 144
    const val SCROLL_LOCK = 145
    const val PAUSE = 19
    const val PRINTSCREEN = 154
    const val SPACE = 32
    const val DIGIT_0 = 48
    const val LETTER_A = 65
    const val F1 = 112
    const val NUMPAD_0 = 96
    const val MULTIPLY = 106
    const val ADD = 107
    const val SUBTRACT = 109
    const val DECIMAL = 110
    const val DIVIDE = 111
    const val COMMA = 44
    const val MINUS = 45
    const val PERIOD = 46
    const val SLASH = 47
    const val SEMICOLON = 59
    const val EQUALS = 61
    const val OPEN_BRACKET = 91
    const val BACK_SLASH = 92
    const val CLOSE_BRACKET = 93
    const val BACK_QUOTE = 192
    const val QUOTE = 222
}

const val BUTTON_LEFT = 1
const val BUTTON_MIDDLE = 2
const val BUTTON_RIGHT = 3
const val BUTTON_BACK = 4
const val BUTTON_FORWARD = 5

/** Limit of a TEXT, bytes (section 33.6). */
const val MAX_TEXT_BYTES = 4096

/** What the viewer of R sends while it controls. */
sealed class InputMessage {
    data class Video(val wanted: Boolean) : InputMessage()

    /** 0 to 65535 on the picture of CONFIG (section 33.3). */
    data class MoveAbsolute(val x: Int, val y: Int) : InputMessage()
    data class MoveRelative(val dx: Int, val dy: Int) : InputMessage()
    data class ButtonDown(val button: Int) : InputMessage()
    data class ButtonUp(val button: Int) : InputMessage()

    /** In 1/120 of a notch, positive down and right (section 33.1). */
    data class Scroll(val vertical: Int, val horizontal: Int) : InputMessage()
    data class KeyDown(val keyCode: Int) : InputMessage()
    data class KeyUp(val keyCode: Int) : InputMessage()
    data class Text(val value: String) : InputMessage()
    object ReleaseAll : InputMessage()
}

/** USB HID usages of the keyboard page (section 33.4) and evdev codes. */
object HidKeys {

    private val vkToHid: Map<Int, Int> by lazy {
        val m = HashMap<Int, Int>()
        for (i in 0 until 26) m[Vk.LETTER_A + i] = 0x04 + i
        for (i in 1..9) m[Vk.DIGIT_0 + i] = 0x1E + i - 1
        m[Vk.DIGIT_0] = 0x27
        m[Vk.ENTER] = 0x28
        m[Vk.ESCAPE] = 0x29
        m[Vk.BACK_SPACE] = 0x2A
        m[Vk.TAB] = 0x2B
        m[Vk.SPACE] = 0x2C
        m[Vk.MINUS] = 0x2D
        m[Vk.EQUALS] = 0x2E
        m[Vk.OPEN_BRACKET] = 0x2F
        m[Vk.CLOSE_BRACKET] = 0x30
        m[Vk.BACK_SLASH] = 0x31
        m[Vk.SEMICOLON] = 0x33
        m[Vk.QUOTE] = 0x34
        m[Vk.BACK_QUOTE] = 0x35
        m[Vk.COMMA] = 0x36
        m[Vk.PERIOD] = 0x37
        m[Vk.SLASH] = 0x38
        m[Vk.CAPS_LOCK] = 0x39
        for (i in 0 until 12) m[Vk.F1 + i] = 0x3A + i
        m[Vk.PRINTSCREEN] = 0x46
        m[Vk.SCROLL_LOCK] = 0x47
        m[Vk.PAUSE] = 0x48
        m[Vk.INSERT] = 0x49
        m[Vk.HOME] = 0x4A
        m[Vk.PAGE_UP] = 0x4B
        m[Vk.DELETE] = 0x4C
        m[Vk.END] = 0x4D
        m[Vk.PAGE_DOWN] = 0x4E
        m[Vk.RIGHT] = 0x4F
        m[Vk.LEFT] = 0x50
        m[Vk.DOWN] = 0x51
        m[Vk.UP] = 0x52
        m[Vk.NUM_LOCK] = 0x53
        m[Vk.DIVIDE] = 0x54
        m[Vk.MULTIPLY] = 0x55
        m[Vk.SUBTRACT] = 0x56
        m[Vk.ADD] = 0x57
        for (i in 1..9) m[Vk.NUMPAD_0 + i] = 0x59 + i - 1
        m[Vk.NUMPAD_0] = 0x62
        m[Vk.DECIMAL] = 0x63
        m[Vk.CONTEXT_MENU] = 0x65
        m[Vk.CONTROL] = 0xE0
        m[Vk.SHIFT] = 0xE1
        m[Vk.ALT] = 0xE2
        m[Vk.WINDOWS] = 0xE3
        m[Vk.ALT_GRAPH] = 0xE6
        m
    }

    /** Usage to evdev, the table of the specification (wfss-wire hid.rs). */
    private val hidToEvdev: Map<Int, Int> by lazy {
        val letters = intArrayOf(30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44)
        val m = HashMap<Int, Int>()
        for (i in letters.indices) m[0x04 + i] = letters[i]
        val rest = intArrayOf(
            0x1E, 2, 0x1F, 3, 0x20, 4, 0x21, 5, 0x22, 6, 0x23, 7, 0x24, 8, 0x25, 9, 0x26, 10, 0x27, 11,
            0x28, 28, 0x29, 1, 0x2A, 14, 0x2B, 15, 0x2C, 57, 0x2D, 12, 0x2E, 13, 0x2F, 26, 0x30, 27, 0x31, 43,
            0x32, 43, 0x33, 39, 0x34, 40, 0x35, 41, 0x36, 51, 0x37, 52, 0x38, 53, 0x39, 58, 0x3A, 59, 0x3B, 60,
            0x3C, 61, 0x3D, 62, 0x3E, 63, 0x3F, 64, 0x40, 65, 0x41, 66, 0x42, 67, 0x43, 68, 0x44, 87, 0x45, 88,
            0x46, 99, 0x47, 70, 0x48, 119, 0x49, 110, 0x4A, 102, 0x4B, 104, 0x4C, 111, 0x4D, 107, 0x4E, 109,
            0x4F, 106, 0x50, 105, 0x51, 108, 0x52, 103, 0x53, 69, 0x54, 98, 0x55, 55, 0x56, 74, 0x57, 78,
            0x58, 96, 0x59, 79, 0x5A, 80, 0x5B, 81, 0x5C, 75, 0x5D, 76, 0x5E, 77, 0x5F, 71, 0x60, 72, 0x61, 73,
            0x62, 82, 0x63, 83, 0x64, 86, 0x65, 127, 0xE0, 29, 0xE1, 42, 0xE2, 56, 0xE3, 125, 0xE4, 97,
            0xE5, 54, 0xE6, 100, 0xE7, 126
        )
        var i = 0
        while (i < rest.size) {
            m[rest[i]] = rest[i + 1]
            i += 2
        }
        m
    }

    private val evdevToVk: Map<Int, Int> by lazy {
        val m = HashMap<Int, Int>()
        for ((vk, usage) in vkToHid) {
            val ev = hidToEvdev[usage] ?: continue
            if (!m.containsKey(ev)) m[ev] = vk
        }
        m
    }

    /** The usage of a virtual key, or null for a key the protocol does not carry. */
    fun usageOf(vk: Int): Int? = vkToHid[vk]

    /** The virtual key of an evdev code, for systems that inject virtual keys. */
    fun vkOfEvdev(evdev: Int): Int? = evdevToVk[evdev]

    /** evdev BTN_LEFT, BTN_RIGHT, BTN_MIDDLE, BTN_SIDE, BTN_EXTRA to buttons 1 to 5. */
    fun buttonOfEvdev(evdev: Int): Int? = when (evdev) {
        0x110 -> BUTTON_LEFT
        0x111 -> BUTTON_RIGHT
        0x112 -> BUTTON_MIDDLE
        0x113 -> 4
        0x114 -> 5
        else -> null
    }
}
