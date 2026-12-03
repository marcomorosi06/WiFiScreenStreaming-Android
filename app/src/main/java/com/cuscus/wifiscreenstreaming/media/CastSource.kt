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
package com.cuscus.wifiscreenstreaming.media

import android.content.Context
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.util.DisplayMetrics
import android.view.Display
import android.view.Surface
import com.cuscus.wifiscreenstreaming.core.Wfss
import com.cuscus.wifiscreenstreaming.core.WfssFrameSink
import com.cuscus.wifiscreenstreaming.core.WfssHost
import com.cuscus.wifiscreenstreaming.core.WfssLog
import com.cuscus.wifiscreenstreaming.core.WfssVideoSource
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/*
 * Module: media (Android), transmitter picture
 *
 * The screen of this device for the viewers: the virtual display of the
 * screen sharing grant draws into the input surface of a hardware encoder.
 * The display and the grant belong to CastService and live as long as the
 * sharing; this source only attaches its surface while the host wants
 * pictures, so nothing is drawn or encoded while nobody watches.
 *
 * The host chooses the values (section 26): the exact width and height,
 * the frame rate and the bitrate; this source encodes exactly that size.
 * [sourceWidth] and [sourceHeight] are the largest size of the screen that
 * the encoder of this device takes, which CastService gives the host as
 * the native size.
 *
 * Every call is posted to the encoder thread: configure() returns at once,
 * as the interface asks.
 */
class ProjectionSource(
    context: Context,
    private val display: VirtualDisplay,
    override val codec: Int,
    override val nominalFps: Int,
    private val densityDpi: Int,
    private val onEvent: (String) -> Unit,
    /** The shape of the screen changed (a rotation, one app shared): the new native size. */
    private val onNative: (Int, Int) -> Unit = { _, _ -> }
) : WfssVideoSource {

    private val displays = context.getSystemService(Context.DISPLAY_SERVICE) as DisplayManager
    private val thread = HandlerThread("cast-encoder").also { it.start() }
    private val handler = Handler(thread.looper)
    private val mime = if (codec == Wfss.CODEC_H265) MediaFormat.MIMETYPE_VIDEO_HEVC else MediaFormat.MIMETYPE_VIDEO_AVC

    @Volatile
    private var contentWidth = 0

    @Volatile
    private var contentHeight = 0

    override val sourceWidth: Int get() = fitted(base()).first
    override val sourceHeight: Int get() = fitted(base()).second

    // Owned by the encoder thread.
    private var sink: WfssFrameSink? = null
    private var encoder: MediaCodec? = null
    private var input: Surface? = null
    private var width = 0
    private var height = 0
    private var openFps = 0
    private var openedAtUs = 0L
    private var lastOutputUs = 0L
    private var paused = false
    private var stopped = false
    private var out = ByteArray(256 * 1024)

    // Encoder failures in a row: past a few the session is told, rather than reopening forever.
    private var failures = 0

    @Volatile
    private var wantBitrate = 4_000_000L

    @Volatile
    private var wantFps = nominalFps

    @Volatile
    private var wantWidth = 0

    @Volatile
    private var wantHeight = 0

    private var lastNative = 0 to 0

    private val listener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) = Unit
        override fun onDisplayRemoved(displayId: Int) = Unit
        override fun onDisplayChanged(displayId: Int) {
            // A rotation turns the shape around: a new encoder at the new shape, same display.
            if (displayId == Display.DEFAULT_DISPLAY) follow()
        }
    }

    /** The size of what is shared changed (one application shared, Android 14). */
    fun contentResized(width: Int, height: Int) {
        contentWidth = width
        contentHeight = height
        handler.post { follow() }
    }

    /** What is shared, at full size: the shared content, or the screen as it is turned now. */
    private fun base(): Pair<Int, Int> {
        val w = contentWidth
        val h = contentHeight
        if (w > 0 && h > 0) return even(w) to even(h)
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION")
        displays.getDisplay(Display.DEFAULT_DISPLAY)?.getRealMetrics(metrics)
        return even(metrics.widthPixels.coerceAtLeast(320)) to even(metrics.heightPixels.coerceAtLeast(320))
    }

    private fun even(v: Int) = maxOf(16, v and 1.inv())

    override fun start(sink: WfssFrameSink) {
        handler.post {
            this.sink = sink
            displays.registerDisplayListener(listener, handler)
            reopen()
        }
    }

    override fun configure(width: Int, height: Int, bitrate: Long, fps: Int) {
        wantBitrate = bitrate.coerceAtLeast(100_000L)
        wantFps = fps.coerceIn(1, nominalFps)
        wantWidth = width
        wantHeight = height
        handler.post { follow() }
    }

    override fun requestKeyframe() {
        handler.post {
            val active = encoder ?: return@post
            runCatching { active.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) }) }
            // On a still screen the encoder may have stopped repeating frames: drawing the
            // display into the surface again makes it produce the keyframe now.
            val now = System.nanoTime() / 1000L
            if (now - lastOutputUs > 300_000L) nudge()
        }
    }

    override fun setPaused(paused: Boolean) {
        handler.post {
            this.paused = paused
            if (paused) {
                detach()
            } else {
                attach()
                requestKeyframe()
            }
        }
    }

    override fun stop() {
        val done = CountDownLatch(1)
        handler.post {
            stopped = true
            runCatching { displays.unregisterDisplayListener(listener) }
            close()
            out.fill(0)
            done.countDown()
        }
        runCatching { done.await(3, TimeUnit.SECONDS) }
        thread.quitSafely()
    }

    /** Follows what the host and the screen want now: a live bitrate, or a new encoder for a new shape or rate. */
    private fun follow() {
        if (stopped || sink == null) return
        val native = fitted(base())
        if (native != lastNative) {
            lastNative = native
            onNative(native.first, native.second)
        }
        if (wantWidth <= 0 || wantHeight <= 0) return
        val (w, h) = target()
        val now = System.nanoTime() / 1000L
        val age = now - openedAtUs
        val active = encoder
        when {
            active == null || w != width || h != height -> reopen()
            wantFps != openFps && age > 1_000_000L -> reopen()
            wantFps != openFps -> handler.postDelayed({ follow() }, (1_000_000L - age) / 1000L + 10)
            else -> runCatching {
                active.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, wantBitrate.coerceAtMost(Int.MAX_VALUE.toLong()).toInt()) })
            }
        }
    }

    /** The size of the encoder: exactly the one of the configuration the host chose. */
    private fun target(): Pair<Int, Int> = wantWidth to wantHeight

    /** The largest size of [size], in its proportions, that the encoder of this device takes. */
    private fun fitted(size: Pair<Int, Int>): Pair<Int, Int> {
        var (w, h) = size
        val caps = capabilities()
        var guard = 0
        while (caps != null && !caps.isSizeSupported(w, h) && guard < 30) {
            w = even(w * 9 / 10)
            h = even(h * 9 / 10)
            guard++
        }
        return w to h
    }

    private fun capabilities(): MediaCodecInfo.VideoCapabilities? = runCatching {
        MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            .firstOrNull { it.isEncoder && it.supportedTypes.any { t -> t.equals(mime, true) } }
            ?.getCapabilitiesForType(mime)?.videoCapabilities
    }.getOrNull()

    private fun reopen() {
        close()
        if (stopped || wantWidth <= 0 || wantHeight <= 0) return
        if (failures > MAX_FAILURES) {
            sink?.failed("the encoder of this device keeps failing")
            return
        }
        val (w, h) = target()
        val fps = wantFps
        try {
            val format = MediaFormat.createVideoFormat(mime, w, h)
            format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            format.setInteger(MediaFormat.KEY_BIT_RATE, wantBitrate.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
            format.setInteger(MediaFormat.KEY_BITRATE_MODE, MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR)
            format.setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            // Keyframes come when the host asks for one; this is only a safety net.
            format.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 600)
            // A still screen is sent again every 200 ms: the receiver knows the stream is alive.
            format.setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 200_000L)
            format.setInteger(MediaFormat.KEY_PRIORITY, 0)
            format.setInteger(MediaFormat.KEY_LATENCY, 1)
            if (Build.VERSION.SDK_INT >= 29) {
                format.setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, fps.toFloat())
                format.setInteger(MediaFormat.KEY_PREPEND_HEADER_TO_SYNC_FRAMES, 1)
                format.setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
            }
            var made = MediaCodec.createEncoderByType(mime)
            try {
                made.setCallback(callback, handler)
                made.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            } catch (e: Exception) {
                // Some encoders refuse CBR: a fresh one with VBR, which every encoder takes.
                runCatching { made.release() }
                format.setInteger(MediaFormat.KEY_BITRATE_MODE, MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_VBR)
                made = MediaCodec.createEncoderByType(mime)
                made.setCallback(callback, handler)
                made.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            }
            val surface = try {
                made.createInputSurface().also { made.start() }
            } catch (e: Exception) {
                // A hardware encoder left open blocks the next one: released at once.
                runCatching { made.release() }
                throw e
            }
            WfssLog.d("tx-codec") { "started ${made.name} for ${w}x$h at $fps fps, ${wantBitrate / 1000} kbps: $format" }
            encoder = made
            input = surface
            width = w
            height = h
            openFps = fps
            openedAtUs = System.nanoTime() / 1000L
            lastOutputUs = openedAtUs
            runCatching { display.resize(w, h, densityDpi) }
            if (!paused) attach()
            onEvent("encoding ${w}x$h at up to $fps fps")
        } catch (e: Exception) {
            close()
            sink?.failed("the encoder did not open: ${e.message ?: e.javaClass.simpleName}")
        }
    }

    private fun attach() {
        val mine = input ?: return
        runCatching { display.surface = mine }
    }

    /** Only this source's own surface is taken away: a later session may have attached its own already. */
    private fun detach() {
        val mine = input ?: return
        if (display.surface === mine) runCatching { display.surface = null }
    }

    private fun nudge() {
        val mine = input ?: return
        if (paused || display.surface !== mine) return
        runCatching {
            display.surface = null
            display.surface = mine
        }
    }

    private fun close() {
        detach()
        val active = encoder
        encoder = null
        if (active != null) {
            runCatching { active.stop() }
            runCatching { active.release() }
        }
        runCatching { input?.release() }
        input = null
    }

    // Technical log only (WfssLog): what the encoder gave over the last second. Encoder thread only.
    private var logAtNs = System.nanoTime()
    private var logFrames = 0
    private var logKeys = 0
    private var logBytes = 0L

    private fun logSecond() {
        if (!WfssLog.on) return
        val now = System.nanoTime()
        if (now - logAtNs < 1_000_000_000L) return
        logAtNs = now
        val line = "${encoder?.name ?: "no encoder"} ${width}x$height: frames $logFrames ($logKeys key)  " +
            "%.2f Mbit  wanted ${wantWidth}x$wantHeight ${wantFps} fps ${wantBitrate / 1000} kbps  paused $paused".format(logBytes * 8 / 1e6)
        WfssLog.d("tx-codec") { line }
        logFrames = 0
        logKeys = 0
        logBytes = 0
    }

    private val callback = object : MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) = Unit

        override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
            if (codec !== encoder) {
                runCatching { codec.releaseOutputBuffer(index, false) }
                return
            }
            try {
                val buffer = codec.getOutputBuffer(index)
                val size = info.size
                if (buffer != null && size > 0) {
                    if (out.size < size) {
                        out.fill(0)
                        out = ByteArray(size + size / 4)
                    }
                    buffer.position(info.offset)
                    buffer.get(out, 0, size)
                    val target = sink
                    if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                        target?.parameterSets(out.copyOf(size))
                    } else if (target != null) {
                        logFrames++
                        logBytes += size
                        if (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0) logKeys++
                        val now = System.nanoTime() / 1000L
                        // The surface stamps its frames with the monotonic clock; the
                        // capture instant of the protocol is on the raw clock of the
                        // host: the age of the frame is carried over.
                        val age = (now - info.presentationTimeUs).takeIf { it in 0L..1_000_000L } ?: 0L
                        val at = WfssHost.nowUs() - age
                        lastOutputUs = now
                        failures = 0
                        target.frame(out, 0, size, at, width, height, 0)
                    }
                }
                codec.releaseOutputBuffer(index, false)
                logSecond()
            } catch (e: Exception) {
                WfssLog.d("tx-codec") { "taking a frame from the encoder failed: ${e.javaClass.simpleName}: ${e.message}" }
                runCatching { codec.releaseOutputBuffer(index, false) }
                if (codec === encoder) {
                    failures++
                    handler.post { reopen() }
                }
            }
        }

        override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
            if (codec !== encoder) return
            WfssLog.d("tx-codec") { "encoder error: ${e.diagnosticInfo}, transient ${e.isTransient}, recoverable ${e.isRecoverable}" }
            failures++
            onEvent("encoder: ${e.diagnosticInfo ?: e.message}")
            handler.post { reopen() }
        }

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
            WfssLog.d("tx-codec") { "output format: $format" }
        }
    }

    private companion object {
        const val MAX_FAILURES = 5
    }
}
