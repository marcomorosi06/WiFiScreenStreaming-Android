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

import com.cuscus.wifiscreenstreaming.core.InputMessage
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.math.abs
import kotlin.math.roundToInt

/*
 * Module: input/sender (Android)
 *
 * The queue between the gestures and the session while the other device
 * granted control. The viewer (Viewer.input) hands the messages to the
 * host only while control is granted.
 *
 * Motion is merged, never queued up: a pointer position replaces the one
 * still waiting, scrolls and relative moves add up within the limits of
 * section 33.1, and motion leaves at most once every 8 ms, about one per
 * record of the control channel (10 ms). Clicks and keys keep their order
 * with the motion around them, so a click always lands where the pointer
 * was when the finger tapped. Nothing here is logged: neither where the
 * pointer goes nor what is typed.
 */
class InputSender(
    private val send: (InputMessage) -> Unit,
    private val onError: (String) -> Unit
) {

    private val lock = ReentrantLock()
    private val ready = lock.newCondition()
    private val pending = ArrayDeque<InputMessage>()
    private val running = AtomicBoolean(true)
    private var lastMotion = 0L
    private var sent = 0L

    @Volatile
    var lastError: String? = null
        private set

    init {
        Thread {
            try {
                while (running.get()) {
                    val next = take() ?: continue
                    send(next)
                    sent++
                    if (sent == 1L) onError("input: first message sent, the other device should react")
                }
            } catch (e: InterruptedException) {
                // stopping
            } catch (e: Exception) {
                lastError = e.javaClass.simpleName
                if (running.get()) onError("input: channel down after $sent sent: $lastError")
            } finally {
                running.set(false)
            }
        }.also {
            it.isDaemon = true
            it.name = "wfss-input"
            it.start()
        }
    }

    val isRunning: Boolean get() = running.get()

    fun stop() {
        running.set(false)
        lock.withLock {
            pending.clear()
            ready.signalAll()
        }
    }

    /** The next message, waiting until motion may leave again; null to look again. */
    private fun take(): InputMessage? = lock.withLock {
        while (running.get() && pending.isEmpty()) ready.await(500, TimeUnit.MILLISECONDS)
        if (!running.get()) return@withLock null
        val head = pending.first()
        if (motion(head)) {
            val wait = MOTION_GAP_MS - (System.currentTimeMillis() - lastMotion)
            if (wait > 0) {
                ready.await(wait, TimeUnit.MILLISECONDS)
                return@withLock null
            }
            lastMotion = System.currentTimeMillis()
        }
        pending.removeFirst()
    }

    private fun submit(message: InputMessage) {
        if (!running.get()) return
        lock.withLock {
            val merged = pending.lastOrNull()?.let { merge(it, message) }
            if (merged != null) {
                pending[pending.size - 1] = merged
            } else {
                if (pending.size >= LIMIT) {
                    // Far behind: motion goes first, then the oldest of the rest.
                    val oldMotion = pending.indexOfFirst { motion(it) }
                    if (motion(message)) return@withLock
                    if (oldMotion >= 0) pending.removeAt(oldMotion) else pending.removeFirst()
                }
                pending.addLast(message)
            }
            ready.signalAll()
        }
    }

    private fun motion(m: InputMessage): Boolean =
        m is InputMessage.MoveAbsolute || m is InputMessage.MoveRelative || m is InputMessage.Scroll

    private fun merge(a: InputMessage, b: InputMessage): InputMessage? = when {
        a is InputMessage.MoveAbsolute && b is InputMessage.MoveAbsolute -> b
        a is InputMessage.MoveRelative && b is InputMessage.MoveRelative -> {
            val dx = a.dx + b.dx
            val dy = a.dy + b.dy
            if (abs(dx) <= 4096 && abs(dy) <= 4096) InputMessage.MoveRelative(dx, dy) else null
        }
        a is InputMessage.Scroll && b is InputMessage.Scroll -> {
            val v = a.vertical + b.vertical
            val h = a.horizontal + b.horizontal
            if (abs(v) <= 1920 && abs(h) <= 1920) InputMessage.Scroll(v, h) else null
        }
        else -> null
    }

    // ------------------------------------------------------------ messages

    fun wantsVideo(wanted: Boolean) = submit(InputMessage.Video(wanted))

    /** x and y from 0 to 1 across the picture: MOUSE_ABS from 0 to 65535 (section 33.3). */
    fun moveTo(x: Float, y: Float) = submit(
        InputMessage.MoveAbsolute(
            (x * 65535f).roundToInt().coerceIn(0, 65535),
            (y * 65535f).roundToInt().coerceIn(0, 65535)
        )
    )

    fun button(button: Int, down: Boolean) =
        submit(if (down) InputMessage.ButtonDown(button) else InputMessage.ButtonUp(button))

    /** In 1/120 of a notch, positive down and right. */
    fun scroll(vertical: Int, horizontal: Int) {
        if (vertical != 0 || horizontal != 0) {
            submit(InputMessage.Scroll(vertical.coerceIn(-1920, 1920), horizontal.coerceIn(-1920, 1920)))
        }
    }

    fun key(code: Int) {
        submit(InputMessage.KeyDown(code))
        submit(InputMessage.KeyUp(code))
    }

    fun keyDown(code: Int) = submit(InputMessage.KeyDown(code))

    fun keyUp(code: Int) = submit(InputMessage.KeyUp(code))

    fun text(value: String) {
        if (value.isNotEmpty()) submit(InputMessage.Text(value))
    }

    fun releaseAll() = submit(InputMessage.ReleaseAll)

    private companion object {
        const val MOTION_GAP_MS = 8L
        const val LIMIT = 256
    }
}
