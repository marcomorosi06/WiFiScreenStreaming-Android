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
package com.cuscus.wifiscreenstreaming

import android.view.Surface
import com.cuscus.wifiscreenstreaming.core.HidKeys
import com.cuscus.wifiscreenstreaming.core.InputMessage
import com.cuscus.wifiscreenstreaming.core.SyncedSound
import com.cuscus.wifiscreenstreaming.core.Wfss
import com.cuscus.wifiscreenstreaming.core.WfssDescriptor
import com.cuscus.wifiscreenstreaming.core.WfssEvent
import com.cuscus.wifiscreenstreaming.core.playoutNowUs
import com.cuscus.wifiscreenstreaming.media.AndroidCodecs
import com.cuscus.wifiscreenstreaming.media.AudioTrackSink
import com.cuscus.wifiscreenstreaming.media.CodecOpusDecoder
import com.cuscus.wifiscreenstreaming.media.SurfaceDecoder

/*
 * Module: app/receiver (Android)
 *
 * This device as R, watching one paired device. The native host finds it
 * with the probes of WFAS v3, runs the handshake, the session and the
 * media, and checks every frame before the decoder (section 24.5); this
 * class shows the pictures on the stage, plays the sound and, while the
 * other device granted control, sends the input of the person.
 *
 * The decoders are those of MediaCodec, in the media process of the
 * system: the isolation of the platform (section 36).
 */
class Viewer(
    private val surface: () -> Surface?,
    private val ui: Ui,
    /** Keeps the Wi-Fi radio out of power save while a session runs. */
    private val awake: WifiAwake? = null,
    /**
     * Ask for control by itself: when the picture opens with control
     * possible, and again after a grant expired (state 4). Never after a no,
     * Stop and revoke or a permission lowered, which wait for the person.
     */
    private val askByItself: () -> Boolean = { false }
) : ProtocolRx {

    /** What the person asked for this session. */
    class Wishes(
        val sound: Boolean,
        val control: Boolean,
        val maxWidth: Int,
        val maxHeight: Int,
        /** Milliseconds of sound kept ready before the speakers. */
        val soundDelay: Int = 80
    )

    interface Ui {
        fun status(text: String)
        fun note(text: String)

        /** The session is open (or waits for the yes of the person on T). */
        fun opened(waiting: Boolean, controlPossible: Boolean)
        fun shape(shape: WfssDescriptor)

        /** state is CONTROL_STATE (section 29.2); code is the code of a request while it waits. */
        fun control(state: Int, code: Int?, asking: Boolean)
        fun quality(level: Int, lossPermille: Int, rttMs: Int)

        /** The session has no picture: why, for the stage. */
        fun noPicture(why: String)

        /** While controlling, the picture is late: commands are paused (section 35). */
        fun videoLate(late: Boolean)

        /** The session is over: lost when it ended without the person asking. */
        fun closed(lost: Boolean, reason: String)
    }

    private val lock = Any()

    @Volatile
    private var watched: Int = -1

    override val pair: Int get() = watched

    @Volatile
    private var running = false

    private var decoder: SurfaceDecoder? = null
    private var shape: WfssDescriptor? = null
    private var opus: CodecOpusDecoder? = null
    private var speaker: AudioTrackSink? = null
    private var sound: SyncedSound? = null
    private var audioChannels = 2
    private val pcm = ShortArray(5760 * 2)

    @Volatile
    private var muted = false

    @Volatile
    private var controlPossible = false

    @Volatile
    var controlling = false
        private set

    @Volatile
    private var asked = false

    /** Milliseconds of sound kept ready before the speakers, for this session. */
    @Volatile
    private var soundDelay = 80

    val isRunning: Boolean get() = running

    val rendered: Long get() = decoder?.rendered ?: 0L

    /** Asks the host for a session with this pair (a gesture of the person, section 17.1). */
    fun start(pair: Int, wishes: Wishes): Boolean {
        val host = Protocol.host ?: return false
        synchronized(lock) {
            if (running) return false
            watched = pair
            running = true
            asked = false
            lastFrameAt = 0L
            late = false
            soundDelay = wishes.soundDelay.coerceIn(20, 500)
            muted = false
            controlPossible = false
            controlling = false
        }
        Protocol.rx = this
        val h265 = AndroidCodecs.decoders() and Wfss.codecBit(Wfss.CODEC_H265) != 0
        val sound = wishes.sound && AndroidCodecs.opusDecoder
        if (wishes.sound && !sound) ui.note("sound: this device has no Opus decoder")
        host.watch(
            pair,
            video = true,
            audio = sound,
            control = wishes.control,
            h265 = h265,
            maxWidth = wishes.maxWidth.coerceIn(16, 8192),
            maxHeight = wishes.maxHeight.coerceIn(16, 8192),
            maxFps = 0
        )
        awake?.hold()
        return true
    }

    /** Stops watching: asked by the person. */
    fun stop() {
        if (!running) return
        Protocol.host?.stopWatching(pair)
        end(lost = false, reason = "")
    }

    fun mute(on: Boolean) {
        muted = on
    }

    /** Whether anybody is looking: when nobody is, the other device stops capturing. */
    fun wantPicture(on: Boolean) {
        if (running) Protocol.host?.videoWanted(pair, on)
    }

    /** Asks the other device for control: its person types the code shown here (section 31.2). */
    fun requestControl() {
        if (!running || !controlPossible) return
        asked = true
        Protocol.host?.requestControl(pair)
    }

    fun releaseControl() {
        if (!running) return
        asked = false
        Protocol.host?.releaseControl(pair)
    }

    /** When the last complete frame arrived (uptime, ms), for the pause of section 35. */
    @Volatile
    private var lastFrameAt = 0L

    @Volatile
    private var late = false

    /**
     * Section 35, video behind or stopped: the picture shown is more than
     * 500 ms behind the newest frame, or no frame came for 500 ms. Commands
     * would land on a screen the person no longer sees.
     */
    private fun behind(): Boolean {
        val at = lastFrameAt
        if (at == 0L) return false
        if (android.os.SystemClock.uptimeMillis() - at > LATE_MS) return true
        return (decoder?.lagMs() ?: 0L) > LATE_MS
    }

    /** The input of the person, only while control is granted. */
    fun input(message: InputMessage) {
        if (!running || !controlling) return
        val host = Protocol.host ?: return
        val command = message !is InputMessage.Video && message !is InputMessage.ReleaseAll
        if (command) {
            if (behind()) {
                // Once: everything held is let go, then every command is dropped until the picture catches up.
                if (!late) {
                    late = true
                    host.input(pair, Wfss.INPUT_RELEASE_ALL, 0, 0)
                    ui.videoLate(true)
                }
                return
            }
            if (late) {
                late = false
                ui.videoLate(false)
            }
        }
        when (message) {
            is InputMessage.MoveAbsolute -> host.input(pair, Wfss.INPUT_ABS, message.x, message.y)
            is InputMessage.MoveRelative -> host.input(pair, Wfss.INPUT_REL, message.dx, message.dy)
            is InputMessage.ButtonDown -> host.input(pair, Wfss.INPUT_BUTTON, message.button, 1)
            is InputMessage.ButtonUp -> host.input(pair, Wfss.INPUT_BUTTON, message.button, 0)
            // SCROLL is in 1/120 of a notch, positive down (section 33.1).
            is InputMessage.Scroll -> host.input(pair, Wfss.INPUT_SCROLL, message.vertical, message.horizontal)
            is InputMessage.KeyDown -> HidKeys.usageOf(message.keyCode)?.let { host.input(pair, Wfss.INPUT_KEY, it, 1) }
            is InputMessage.KeyUp -> HidKeys.usageOf(message.keyCode)?.let { host.input(pair, Wfss.INPUT_KEY, it, 0) }
            is InputMessage.Text -> host.text(pair, message.value)
            InputMessage.ReleaseAll -> host.input(pair, Wfss.INPUT_RELEASE_ALL, 0, 0)
            is InputMessage.Video -> host.videoWanted(pair, message.wanted)
        }
    }

    /** The surface of the stage was destroyed: the decoder must not go on drawing into it. */
    fun surfaceLost() {
        decoder?.surfaceLost()
        // The next keyframe opens the decoder on the new surface.
        if (running) Protocol.host?.decoderError(pair)
    }

    // ------------------------------------------------------- host events

    override fun onWatch(e: WfssEvent.Watch) {
        if (!running || e.pair != pair) return
        when (e.state) {
            Wfss.WATCH_LOOKING -> ui.status("looking for it on this network")
            Wfss.WATCH_RETRYING -> ui.status("trying again in ${e.value / 1000 + 1} s")
            Wfss.WATCH_WAITING -> {
                ui.status("waiting for the person on the other device to say yes")
                // The flows come with WAITING; the OPEN after the yes carries 0xFF.
                open(waiting = true, flows = e.a)
            }
            Wfss.WATCH_OPEN -> {
                ui.status("watching")
                open(waiting = false, flows = e.a)
            }
            Wfss.WATCH_REFUSED -> ui.status("the other device said no")
            Wfss.WATCH_FIREWALL -> ui.note("nothing came from the other device for 12 s: a firewall may block UDP 14115")
            Wfss.WATCH_THROUGH_ANOTHER -> ui.note("the other device was reached through another of its addresses")
            Wfss.WATCH_ENDED -> end(lost = true, reason = Wfss.endText(e.a, e.b))
            Wfss.WATCH_CLOSED -> end(lost = e.a != 1, reason = Wfss.closeText(e.a, e.b))
        }
    }

    private fun open(waiting: Boolean, flows: Int) {
        if (flows != 0xFF) {
            controlPossible = flows and 4 != 0
            // Bit 0 of the flows: the other device sends a picture in this
            // session. Without it no CONFIG ever comes: say why, rather than
            // wait for a first picture that cannot arrive.
            if (flows and 1 == 0) {
                ui.noPicture(
                    "the other device sends no picture in this session: it could not capture its screen " +
                        "(look at its window or notification)" + if (flows and 2 != 0) ", only the sound" else ""
                )
            }
        }
        synchronized(lock) {
            if (decoder == null) {
                decoder = SurfaceDecoder(surface, { s -> ui.shape(s) }, { n -> ui.note(n) })
            }
        }
        ui.opened(waiting, controlPossible)
        // A request only after the yes of the other side (VIEW_STATE 1, section 30.6).
        if (!waiting && controlPossible && askByItself()) askLater(AUTO_ASK_AT_OPEN_MS)
    }

    override fun onVideoConfig(e: WfssEvent.VideoConfig) {
        val d = synchronized(lock) { decoder } ?: return
        val next = WfssDescriptor(e.codec, e.rotation, e.width, e.height)
        if (!next.same(shape)) {
            shape = next
            runCatching { d.configure(next, null) }.onFailure {
                ui.note("decoder: ${it.message}")
                Protocol.host?.decoderError(pair)
            }
        }
    }

    override fun onVideoFrame(e: WfssEvent.VideoFrame) {
        lastFrameAt = android.os.SystemClock.uptimeMillis()
        if (late && !behind()) {
            late = false
            ui.videoLate(false)
        }
        val d = synchronized(lock) { decoder } ?: return e.data.fill(0)
        // A keyframe after the decoder was lost (the surface went) opens it again.
        if (e.key) shape?.let { s -> runCatching { d.configure(s, null) } }
        val ok = runCatching { d.frame(e.data, 0, e.data.size, e.captureUs, e.key, false, true) }.getOrDefault(false)
        if (ok) {
            Protocol.host?.decoded(pair, e.data.size)
        } else {
            Protocol.host?.decoderError(pair)
        }
        e.data.fill(0)
    }

    override fun onAudioParams(e: WfssEvent.AudioParams) {
        synchronized(lock) {
            if (opus != null && audioChannels == e.channels) return
            opus?.close()
            sound?.close() ?: speaker?.close()
            audioChannels = e.channels
            opus = CodecOpusDecoder().takeIf { it.open(48000, e.channels) }
            speaker = AudioTrackSink(soundDelay) { ui.note(it) }.takeIf { it.open(48000, e.channels) }
            // Always synchronised with the other devices watching (core/WfssPlayout.kt).
            sound = speaker?.let { SyncedSound(it, e.channels, 48000, soundDelay, it.aheadUs) }
            if (opus == null) ui.note("sound: the Opus decoder of this device did not open")
        }
    }

    override fun onAudioFrame(e: WfssEvent.AudioFrame) {
        val arrived = playoutNowUs()
        val (d, so) = synchronized(lock) { opus to sound }
        if (d == null || so == null || muted) {
            e.opus.fill(0)
            return
        }
        val frames = d.decode(e.opus, 0, e.opus.size, pcm)
        if (frames > 0) so.push(e.captureUs, arrived, pcm, frames)
        e.opus.fill(0)
    }

    override fun onControl(e: WfssEvent.Control) {
        controlling = e.state == 1
        if (e.state != 1 && !e.asking) asked = false
        ui.control(e.state, e.code, e.asking)
        // Expired: asked again once the 2.1 s between requests have passed (section 30.6).
        if (e.state == 4 && askByItself()) askLater(AUTO_ASK_AFTER_EXPIRY_MS)
    }

    /** Asks for control after [delayMs], if it is still not held nor asked. */
    private fun askLater(delayMs: Long) {
        android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
            if (running && controlPossible && !controlling && !asked && askByItself()) requestControl()
        }, delayMs)
    }

    override fun onState(e: WfssEvent.State) {
        val level = when {
            e.flags and 1 != 0 || e.lossPermille > 50 -> 2
            e.lossPermille > 10 || e.rtt100us > 1200 -> 1
            else -> 0
        }
        ui.quality(level, e.lossPermille, e.rtt100us / 10)
    }

    /** The session ended: every picture and sound it held is let go. */
    private fun end(lost: Boolean, reason: String) {
        var d: SurfaceDecoder? = null
        var o: CodecOpusDecoder? = null
        var sp: AudioTrackSink? = null
        var so: SyncedSound? = null
        synchronized(lock) {
            if (!running) return
            running = false
            d = decoder
            o = opus
            sp = speaker
            so = sound
            decoder = null
            opus = null
            speaker = null
            sound = null
        }
        runCatching { so?.close() }
        if (Protocol.rx === this) Protocol.rx = null
        runCatching { d?.stop() }
        runCatching { o?.close() }
        runCatching { sp?.close() }
        pcm.fill(0)
        shape = null
        controlling = false
        controlPossible = false
        asked = false
        late = false
        lastFrameAt = 0L
        awake?.release()
        ui.closed(lost, reason)
    }

    private companion object {
        /** Section 35: behind or without a frame for more than this, commands pause. */
        const val LATE_MS = 500L

        /** Asking by itself: after the picture opens, and after an expiry (more than the 2.1 s of section 30.6). */
        const val AUTO_ASK_AT_OPEN_MS = 1_000L
        const val AUTO_ASK_AFTER_EXPIRY_MS = 2_500L
    }
}
