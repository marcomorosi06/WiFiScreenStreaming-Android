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

import android.annotation.SuppressLint
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.os.Build
import android.view.Surface
import androidx.annotation.RequiresApi
import com.cuscus.wifiscreenstreaming.core.AnnexB
import com.cuscus.wifiscreenstreaming.core.Wfss
import com.cuscus.wifiscreenstreaming.core.WfasAudioSink
import com.cuscus.wifiscreenstreaming.core.WfasAudioSource
import com.cuscus.wifiscreenstreaming.core.WfasPayloadDecoder
import com.cuscus.wifiscreenstreaming.core.WfasPayloadEncoder
import com.cuscus.wifiscreenstreaming.core.WfssDescriptor
import com.cuscus.wifiscreenstreaming.core.WfssLog
import com.cuscus.wifiscreenstreaming.core.WfssMeter
import com.cuscus.wifiscreenstreaming.core.WfssVideoSink
import java.nio.ByteBuffer
import java.nio.ByteOrder

/*
 * Module: media (Android)
 *
 * The Android side of the picture and the sound, behind the interfaces of
 * the shared core:
 *  - AndroidCodecs: which codecs this device has;
 *  - SurfaceDecoder (WfssVideoSink): the receiver's decoder, straight onto
 *    the stage's surface;
 *  - AudioTrackSink (WfasAudioSink): the speakers;
 *  - CodecOpusDecoder / CodecOpusEncoder: the Opus payload two WiFi Screen
 *    Streaming applications may agree on (WFAS itself is unchanged);
 *  - PlaybackAudioSource (WfasAudioSource): what this device plays, for the
 *    transmitter. Opened only while a receiver is being served.
 *
 * Privacy: pictures go from the network to the decoder to the screen and
 * nowhere else; sound buffers are reused and overwritten when a stream
 * ends. Nothing here writes a file or a log.
 */

/** The codecs of this device, looked up once. */
object AndroidCodecs {

    private val list: Array<MediaCodecInfo> by lazy {
        runCatching { MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos }.getOrDefault(emptyArray())
    }

    private fun has(mime: String, encoder: Boolean): Boolean =
        list.any { info -> info.isEncoder == encoder && info.supportedTypes.any { it.equals(mime, ignoreCase = true) } }

    /** CAPS bits of the encoders: H.264 everywhere, H.265 where the device has one. */
    fun encoders(): Int {
        var mask = 0
        if (has(MediaFormat.MIMETYPE_VIDEO_AVC, true)) mask = mask or Wfss.codecBit(Wfss.CODEC_H264)
        if (has(MediaFormat.MIMETYPE_VIDEO_HEVC, true)) mask = mask or Wfss.codecBit(Wfss.CODEC_H265)
        return mask
    }

    fun decoders(): Int {
        var mask = 0
        if (has(MediaFormat.MIMETYPE_VIDEO_AVC, false)) mask = mask or Wfss.codecBit(Wfss.CODEC_H264)
        if (has(MediaFormat.MIMETYPE_VIDEO_HEVC, false)) mask = mask or Wfss.codecBit(Wfss.CODEC_H265)
        return mask
    }

    val opusDecoder: Boolean by lazy { has(MediaFormat.MIMETYPE_AUDIO_OPUS, false) }

    /** Android has an Opus encoder from Android 10. */
    val opusEncoder: Boolean by lazy { Build.VERSION.SDK_INT >= 29 && has(MediaFormat.MIMETYPE_AUDIO_OPUS, true) }
}

/**
 * The receiver's decoder. Input is fed by the session thread; output is
 * released to the surface by a thread of its own, so every picture shows
 * as soon as it is decoded and not when the next one arrives.
 */
class SurfaceDecoder(
    private val surface: () -> Surface?,
    private val onShape: (WfssDescriptor) -> Unit,
    private val onNote: (String) -> Unit
) : WfssVideoSink {

    // Every use of the codec holds this lock; nothing is opened once stopped.
    private val lock = Any()
    private var stopped = false

    @Volatile
    private var codec: MediaCodec? = null

    private var bound: Surface? = null
    private var codecId = 0

    @Volatile
    private var broken = false

    @Volatile
    var rendered = 0L
        private set

    // Technical log only (WfssLog): what the decoder did over the last second.
    private val decodeLog = DecoderLog()

    /**
     * The stage's surface is going away: the decoder is closed now, so that
     * nothing draws into it once it is gone. The next keyframe opens a new
     * one on the surface that is there then.
     */
    fun surfaceLost() {
        synchronized(lock) {
            broken = true
            if (codec != null) WfssLog.d("rx-codec") { "surface lost: decoder closed" }
            release()
        }
    }

    override fun configure(shape: WfssDescriptor, parameterSets: ByteArray?) {
        synchronized(lock) {
            if (stopped) throw IllegalStateException("the decoder was stopped")
            onShape(shape)
            val target = surface() ?: throw IllegalStateException("the stage has no surface yet")
            if (codec != null && !broken && bound === target && codecId == shape.codec) {
                // The same codec on the same surface: nothing to do. The keyframe
                // that follows carries the parameter sets and starts the picture
                // afresh. No flush(): it cancels the drainer's pending
                // dequeueOutputBuffer, which then fails, and the picture stops.
                WfssLog.d("rx-codec") { "kept for $shape (same decoder, same surface): the keyframe resets it" }
                return
            }
            WfssLog.d("rx-codec") {
                "open for $shape: " + when {
                    codec == null -> "no decoder yet"
                    broken -> "the decoder or its surface failed"
                    bound !== target -> "new surface"
                    else -> "codec changed"
                } + ", surface valid ${target.isValid}"
            }
            release()
            open(shape, parameterSets, target)
        }
    }

    private fun open(shape: WfssDescriptor, sets: ByteArray?, target: Surface) {
        val mime = if (shape.hevc) MediaFormat.MIMETYPE_VIDEO_HEVC else MediaFormat.MIMETYPE_VIDEO_AVC
        val longest = maxOf(shape.width, shape.height)
        // A decoder that refuses the maximum sizes still gets a try without them.
        val attempts = listOf(true, false)
        var last: Exception? = null
        for (withMax in attempts) {
            val made = runCatching { MediaCodec.createDecoderByType(mime) }.getOrElse {
                throw IllegalStateException("this device cannot decode ${Wfss.codecName(shape.codec)}")
            }
            try {
                val format = MediaFormat.createVideoFormat(mime, shape.width, shape.height)
                if (withMax) {
                    format.setInteger(MediaFormat.KEY_MAX_WIDTH, longest)
                    format.setInteger(MediaFormat.KEY_MAX_HEIGHT, longest)
                }
                if (Build.VERSION.SDK_INT >= 30) format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                format.setInteger(MediaFormat.KEY_PRIORITY, 0)
                if (sets != null) addParameterSets(format, sets, shape.hevc)
                made.configure(format, target, null, 0)
                made.start()
                WfssLog.d("rx-codec") { "started ${made.name}${if (withMax) "" else " (without the maximum size)"}: $format" }
                codec = made
                bound = target
                codecId = shape.codec
                broken = false
                decodeLog.opened()
                drainer(made)
                return
            } catch (e: Exception) {
                WfssLog.d("rx-codec") { "${made.name} refused the format${if (withMax) " with the maximum size" else ""}: ${e.javaClass.simpleName}: ${e.message}" }
                runCatching { made.release() }
                last = e
            }
        }
        throw IllegalStateException("the decoder did not open: ${last?.message}")
    }

    /** H.264 wants SPS and PPS apart, H.265 all of them in one; each keeps its start code. */
    private fun addParameterSets(format: MediaFormat, sets: ByteArray, hevc: Boolean) {
        if (hevc) {
            format.setByteBuffer("csd-0", ByteBuffer.wrap(sets))
            return
        }
        var sps: ByteArray? = null
        var pps: ByteArray? = null
        AnnexB.forEachNal(sets, 0, sets.size) { at, size ->
            val type = sets[at].toInt() and 0x1F
            val unit = START_CODE + sets.copyOfRange(at, at + size)
            if (type == 7 && sps == null) sps = unit
            if (type == 8 && pps == null) pps = unit
        }
        sps?.let { format.setByteBuffer("csd-0", ByteBuffer.wrap(it)) }
        pps?.let { format.setByteBuffer("csd-1", ByteBuffer.wrap(it)) }
    }

    private fun drainer(active: MediaCodec) {
        Thread {
            val info = MediaCodec.BufferInfo()
            var refused = 0
            try {
                while (codec === active) {
                    val index = try {
                        active.dequeueOutputBuffer(info, 20_000)
                    } catch (e: IllegalStateException) {
                        // A codec error is real; a wait cancelled by the codec (a flush,
                        // a format change) is not, and is simply asked again. Only a
                        // codec that keeps refusing for a second counts as failed.
                        if (e is MediaCodec.CodecException || codec !== active || ++refused > 50) throw e
                        try {
                            Thread.sleep(20)
                        } catch (_: InterruptedException) {
                            return@Thread
                        }
                        continue
                    }
                    refused = 0
                    when {
                        index >= 0 -> {
                            // Shown now. The timestamp of the frame comes from the other
                            // device's clock and must not decide when the screen shows it.
                            active.releaseOutputBuffer(index, System.nanoTime())
                            rendered++
                            decodeLog.rendered.incrementAndGet()
                        }
                        index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED ->
                            WfssLog.d("rx-codec") { "output format: ${runCatching { active.outputFormat }.getOrNull()}" }
                        index == MediaCodec.INFO_TRY_AGAIN_LATER -> decodeLog.idle.incrementAndGet()
                    }
                }
            } catch (e: IllegalStateException) {
                // Released on purpose, or failed. A failure must not stay silent:
                // nothing would take the pictures out any more, the decoder would
                // fill up and the picture freeze. The next frame finds it broken
                // and the next keyframe opens a new decoder.
                if (codec === active) {
                    broken = true
                    val detail = (e as? MediaCodec.CodecException)?.let {
                        " (${it.diagnosticInfo}, transient ${it.isTransient}, recoverable ${it.isRecoverable})"
                    } ?: ""
                    WfssLog.d("rx-codec") { "the decoder failed while giving out pictures: ${e.javaClass.simpleName}: ${e.message}$detail" }
                    onNote("the decoder failed: it is opened again at the next keyframe")
                }
            }
        }.also {
            it.isDaemon = true
            it.name = "decoder-out"
            it.start()
        }
    }

    // show is ignored: the hardware decoder renders to the surface on its own,
    // and drawing costs nothing here.
    override fun frame(data: ByteArray, offset: Int, length: Int, captureUs: Long, key: Boolean, damaged: Boolean, show: Boolean): Boolean =
        synchronized(lock) {
            if (stopped || broken) return@synchronized false
            val active = codec ?: return@synchronized false
            try {
                var index = -1
                var tries = 0
                val waitStart = System.nanoTime()
                while (index < 0 && tries < 20) {
                    index = active.dequeueInputBuffer(5_000)
                    tries++
                }
                decodeLog.inputWait.add(System.nanoTime() - waitStart)
                if (index < 0) {
                    // No free input for 100 ms: the decoder gives out no pictures, so
                    // it takes no more frames. Skipping this one would only pretend:
                    // the picture would stay frozen. It is opened again instead.
                    broken = true
                    decodeLog.stalls.incrementAndGet()
                    WfssLog.d("rx-codec") {
                        "no free input buffer for 100 ms: the decoder is stuck " +
                            "(${decodeLog.queuedSinceOpen} frames in, ${decodeLog.renderedSinceOpen()} pictures out since it opened)"
                    }
                    decodeLog.second(this)
                    return@synchronized false
                }
                val buffer = active.getInputBuffer(index) ?: return@synchronized false
                if (length > buffer.capacity()) {
                    active.queueInputBuffer(index, 0, 0, 0, 0)
                    onNote("a frame was larger than the decoder's buffer and was skipped")
                    return@synchronized damaged
                }
                buffer.clear()
                buffer.put(data, offset, length)
                active.queueInputBuffer(index, 0, length, captureUs, if (key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
                decodeLog.queued++
                decodeLog.queuedSinceOpen++
                decodeLog.second(this)
                true
            } catch (e: Exception) {
                broken = true
                WfssLog.d("rx-codec") { "feeding the decoder failed: ${e.javaClass.simpleName}: ${e.message}" }
                false
            }
        }

    /** Technical log only: counters of the decoder, one line a second. */
    private class DecoderLog {
        val rendered = java.util.concurrent.atomic.AtomicLong()
        val idle = java.util.concurrent.atomic.AtomicLong()
        val stalls = java.util.concurrent.atomic.AtomicLong()
        val inputWait = WfssMeter()
        var queued = 0L
        var queuedSinceOpen = 0L
        private var renderedAtOpen = 0L
        private var atNs = System.nanoTime()

        fun opened() {
            queuedSinceOpen = 0
            renderedAtOpen = rendered.get()
        }

        fun renderedSinceOpen(): Long = rendered.get() - renderedAtOpen

        fun second(decoder: SurfaceDecoder) {
            if (!WfssLog.on) return
            val now = System.nanoTime()
            if (now - atNs < 1_000_000_000L) return
            atNs = now
            val line = "frames in $queued  pictures out ${rendered.getAndSet(0).also { renderedAtOpen -= it }}  " +
                "output idle polls ${idle.getAndSet(0)}  stuck ${stalls.getAndSet(0)}  input wait ${inputWait.take()}  " +
                "decoder ${decoder.codec?.name ?: "none"}"
            WfssLog.d("rx-codec") { line }
            queued = 0
        }
    }

    private fun release() {
        val active = codec ?: return
        codec = null
        bound = null
        runCatching { active.stop() }
        runCatching { active.release() }
    }

    override fun stop() {
        synchronized(lock) {
            stopped = true
            release()
        }
    }

    private companion object {
        val START_CODE = byteArrayOf(0, 0, 0, 1)
    }
}

/**
 * The speakers. Writes never block: above 150 ms waiting, new samples are
 * dropped so the sound stays with the picture.
 */
class AudioTrackSink(private val onStatus: (String) -> Unit) : WfasAudioSink {

    @Volatile
    var muted = false

    @Volatile
    private var track: AudioTrack? = null

    @Volatile
    private var written = 0L

    private var rate = 48000
    private var channels = 2
    private var silence = ShortArray(0)

    override fun open(sampleRate: Int, channels: Int): Boolean {
        close()
        this.rate = sampleRate
        this.channels = channels
        return try {
            val mask = if (channels == 1) AudioFormat.CHANNEL_OUT_MONO else AudioFormat.CHANNEL_OUT_STEREO
            val bytes = sampleRate / 5 * channels * 2
            val minimum = AudioTrack.getMinBufferSize(sampleRate, mask, AudioFormat.ENCODING_PCM_16BIT)
            val made = AudioTrack.Builder()
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                        .build()
                )
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setSampleRate(sampleRate)
                        .setChannelMask(mask)
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .build()
                )
                .setBufferSizeInBytes(maxOf(bytes, minimum))
                .setTransferMode(AudioTrack.MODE_STREAM)
                .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
                .build()
            made.play()
            track = made
            written = 0
            true
        } catch (e: Exception) {
            onStatus("sound: the speakers could not be opened: ${e.message}")
            false
        }
    }

    override fun write(samples: ShortArray, count: Int) {
        val out = track ?: return
        if (count <= 0) return
        if (pendingFrames() > rate * 3 / 20) return
        val data = if (muted) {
            if (silence.size < count) silence = ShortArray(count)
            silence
        } else {
            samples
        }
        val done = out.write(data, 0, count, AudioTrack.WRITE_NON_BLOCKING)
        if (done > 0) written += done / channels
    }

    override fun pendingFrames(): Int {
        val out = track ?: return 0
        val played = runCatching { out.playbackHeadPosition.toLong() and 0xFFFFFFFFL }.getOrDefault(0L)
        return (written - played).coerceIn(0, Int.MAX_VALUE.toLong()).toInt()
    }

    override fun close() {
        val out = track ?: return
        track = null
        runCatching { out.pause() }
        runCatching { out.flush() }
        runCatching { out.release() }
    }
}

/** Opus decoded by the device's own decoder. */
class CodecOpusDecoder : WfasPayloadDecoder {

    private var codec: MediaCodec? = null
    private var channels = 2
    private val info = MediaCodec.BufferInfo()

    override fun open(sampleRate: Int, channels: Int): Boolean {
        close()
        this.channels = channels.coerceIn(1, 2)
        return try {
            val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_OPUS, 48000, this.channels)
            format.setByteBuffer("csd-0", ByteBuffer.wrap(opusHead(this.channels)))
            format.setByteBuffer("csd-1", nanos(0))
            format.setByteBuffer("csd-2", nanos(80_000_000L))
            val made = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_AUDIO_OPUS)
            made.configure(format, null, null, 0)
            made.start()
            codec = made
            true
        } catch (e: Exception) {
            false
        }
    }

    private fun opusHead(channels: Int): ByteArray {
        val head = ByteBuffer.allocate(19).order(ByteOrder.LITTLE_ENDIAN)
        head.put("OpusHead".toByteArray(Charsets.US_ASCII))
        head.put(1)
        head.put(channels.toByte())
        head.putShort(312)
        head.putInt(48000)
        head.putShort(0)
        head.put(0)
        return head.array()
    }

    private fun nanos(value: Long): ByteBuffer =
        ByteBuffer.allocate(8).order(ByteOrder.nativeOrder()).putLong(value).also { it.flip() }

    override fun decode(packet: ByteArray, offset: Int, length: Int, out: ShortArray): Int {
        val active = codec ?: return 0
        if (length <= 0 || offset < 0 || offset + length > packet.size) return 0
        return try {
            val index = active.dequeueInputBuffer(10_000)
            if (index < 0) return 0
            val buffer = active.getInputBuffer(index) ?: return 0
            if (length > buffer.capacity()) {
                active.queueInputBuffer(index, 0, 0, 0, 0)
                return 0
            }
            buffer.clear()
            buffer.put(packet, offset, length)
            active.queueInputBuffer(index, 0, length, 0, 0)
            var frames = 0
            while (true) {
                val outIndex = active.dequeueOutputBuffer(info, if (frames == 0) 10_000 else 0)
                if (outIndex < 0) break
                val pcm = active.getOutputBuffer(outIndex)
                if (pcm != null && info.size > 0) {
                    pcm.position(info.offset)
                    pcm.limit(info.offset + info.size)
                    val shorts = pcm.order(ByteOrder.nativeOrder()).asShortBuffer()
                    val room = out.size - frames * channels
                    val take = minOf(shorts.remaining(), room)
                    shorts.get(out, frames * channels, take)
                    frames += take / channels
                }
                active.releaseOutputBuffer(outIndex, false)
            }
            frames
        } catch (e: Exception) {
            0
        }
    }

    override fun close() {
        val active = codec ?: return
        codec = null
        runCatching { active.stop() }
        runCatching { active.release() }
    }
}

/** Opus encoded by the device's own encoder (Android 10 and later). */
@RequiresApi(29)
class CodecOpusEncoder : WfasPayloadEncoder {

    private var codec: MediaCodec? = null
    private var channels = 2
    private var pts = 0L
    private val info = MediaCodec.BufferInfo()

    override fun open(bitrate: Long, channels: Int, lossProtection: Boolean): Boolean {
        close()
        this.channels = channels.coerceIn(1, 2)
        return try {
            val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_OPUS, 48000, this.channels)
            format.setInteger(MediaFormat.KEY_BIT_RATE, bitrate.coerceIn(16_000L, 256_000L).toInt())
            val made = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_OPUS)
            made.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            made.start()
            codec = made
            pts = 0
            true
        } catch (e: Exception) {
            false
        }
    }

    override fun encode(pcm: ShortArray, out: ByteArray, outOffset: Int, outLimit: Int): Int {
        val active = codec ?: return 0
        val count = FRAMES * channels
        if (pcm.size < count) return 0
        return try {
            val index = active.dequeueInputBuffer(10_000)
            if (index < 0) return 0
            val buffer = active.getInputBuffer(index) ?: return 0
            buffer.clear()
            buffer.order(ByteOrder.nativeOrder()).asShortBuffer().put(pcm, 0, count)
            active.queueInputBuffer(index, 0, count * 2, pts, 0)
            pts += FRAMES * 1_000_000L / 48000
            var written = 0
            while (true) {
                val outIndex = active.dequeueOutputBuffer(info, if (written == 0) 10_000 else 0)
                if (outIndex < 0) break
                val packet = active.getOutputBuffer(outIndex)
                val config = info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0
                if (!config && written == 0 && packet != null && info.size in 1..outLimit && outOffset + info.size <= out.size) {
                    packet.position(info.offset)
                    packet.get(out, outOffset, info.size)
                    written = info.size
                }
                active.releaseOutputBuffer(outIndex, false)
            }
            written
        } catch (e: Exception) {
            0
        }
    }

    override fun close() {
        val active = codec ?: return
        codec = null
        runCatching { active.stop() }
        runCatching { active.release() }
    }

    private companion object {
        const val FRAMES = 960
    }
}

/**
 * What this device plays, through the screen sharing grant. The recorder
 * exists only between start() and stop(), which the WFAS server calls only
 * while a receiver is being served: nothing is captured while nobody
 * listens. Applications that forbid capture are left out by Android itself.
 */
@RequiresApi(29)
class PlaybackAudioSource(
    private val projection: MediaProjection,
    private val sampleRate: Int,
    private val channels: Int
) : WfasAudioSource {

    private var record: AudioRecord? = null
    private val buffer = ShortArray(960 * 2)

    override var lastError: String = ""
        private set

    @SuppressLint("MissingPermission")
    override fun start(): Boolean {
        if (record != null) return true
        return try {
            val config = AudioPlaybackCaptureConfiguration.Builder(projection)
                .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                .addMatchingUsage(AudioAttributes.USAGE_GAME)
                .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                .build()
            val mask = if (channels == 1) AudioFormat.CHANNEL_IN_MONO else AudioFormat.CHANNEL_IN_STEREO
            val minimum = AudioRecord.getMinBufferSize(sampleRate, mask, AudioFormat.ENCODING_PCM_16BIT)
            val made = AudioRecord.Builder()
                .setAudioPlaybackCaptureConfig(config)
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setSampleRate(sampleRate)
                        .setChannelMask(mask)
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .build()
                )
                .setBufferSizeInBytes(maxOf(minimum, sampleRate / 10 * channels * 2))
                .build()
            if (made.state != AudioRecord.STATE_INITIALIZED) {
                made.release()
                lastError = "the recorder did not initialise"
                return false
            }
            made.startRecording()
            record = made
            lastError = ""
            true
        } catch (e: Exception) {
            lastError = e.message ?: e.javaClass.simpleName
            false
        }
    }

    override fun read(): ShortArray? {
        val active = record ?: return null
        val wanted = 960 * channels
        val got = active.read(buffer, 0, wanted, AudioRecord.READ_BLOCKING)
        if (got < 0) throw IllegalStateException("the sound capture failed ($got)")
        if (got == 0) return ShortArray(0)
        return buffer.copyOf(got)
    }

    override fun stop() {
        val active = record ?: return
        record = null
        runCatching { active.stop() }
        runCatching { active.release() }
        buffer.fill(0)
    }
}
