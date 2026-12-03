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
 * Module: core/media
 *
 * The seams between the protocol and the platform for the picture and the
 * sound: what the capture, the encoders, the decoders and the speakers of
 * each system implement. The protocol itself (fragments, keys, NACKs,
 * pacing, the checks before the decoder) is in the native host; these only
 * move pictures and sound in and out of it.
 */

/** What a CONFIG says of the picture (section 19.4). */
data class WfssDescriptor(val codec: Int, val rotation: Int, val width: Int, val height: Int) {
    val hevc: Boolean get() = codec == Wfss.CODEC_H265
    fun same(other: WfssDescriptor?): Boolean = other != null && other == this
}

/** Where an encoder hands its frames. */
interface WfssFrameSink {

    /** Parameter sets handed over apart from the frames, when the encoder does that. */
    fun parameterSets(sets: ByteArray)

    fun frame(data: ByteArray, offset: Int, length: Int, captureUs: Long, width: Int, height: Int, rotation: Int)

    /** The pipeline died on its own: sharing cannot go on. */
    fun failed(reason: String)
}

/**
 * The platform side of the picture on T: capture and encoder. The host
 * chooses the values (section 26): exact width and height, frame rate and
 * bitrate; the source produces exactly that size.
 */
interface WfssVideoSource {

    val codec: Int
    val sourceWidth: Int
    val sourceHeight: Int
    val nominalFps: Int

    fun start(sink: WfssFrameSink)

    /** New values, called from the event thread: it must come back at once. A new size means a new encoder. */
    fun configure(width: Int, height: Int, bitrate: Long, fps: Int)

    fun requestKeyframe()

    fun setPaused(paused: Boolean)

    fun stop()
}

/** The platform side of the picture on R: a decoder and what shows its pictures. */
interface WfssVideoSink {

    /** Opens the decoder, or reconfigures it, for the keyframe that follows. */
    fun configure(shape: WfssDescriptor, parameterSets: ByteArray?)

    /**
     * One access unit in Annex B. False when the decoder cannot go on from
     * here. The data is the caller's again once this returns.
     */
    fun frame(data: ByteArray, offset: Int, length: Int, captureUs: Long, key: Boolean, damaged: Boolean, show: Boolean): Boolean

    fun stop()
}

/** The sound of this device, as 16 bit interleaved samples at 48 kHz. */
interface WfssAudioCapture {

    val lastError: String

    fun start(): Boolean

    /** Interleaved 16 bit samples; empty or null when nothing is ready; an exception when the capture is gone. */
    fun read(): ShortArray?

    /** Lets go of the capture and of anything it buffered. start() may be called again afterwards. */
    fun stop()
}

/** Compresses 20 ms of sound into one Opus packet. */
interface WfssOpusEncoder {

    fun open(bitrate: Long, channels: Int, lossProtection: Boolean): Boolean

    /** Encodes exactly 960 frames of interleaved samples. Returns the packet length, or 0 on failure. */
    fun encode(pcm: ShortArray, out: ByteArray, outOffset: Int, outLimit: Int): Int

    fun close()
}

/** Decodes Opus packets on R. */
interface WfssOpusDecoder {

    fun open(sampleRate: Int, channels: Int): Boolean

    /** Decodes one packet into interleaved samples. Returns the frames written, 0 on failure. */
    fun decode(packet: ByteArray, offset: Int, length: Int, out: ShortArray): Int

    fun close()
}

/** Where R plays the sound. */
interface WfssSpeaker {

    /** Opens the output for interleaved 16 bit samples. */
    fun open(sampleRate: Int, channels: Int): Boolean

    /** Writes count interleaved samples. Drops them rather than block when too much is already waiting. */
    fun write(samples: ShortArray, count: Int)

    /** Frames written and not heard yet. */
    fun pendingFrames(): Int

    fun close()
}

/** The stream of 16 bit samples cut into the 20 ms frames of the encoder. */
class PcmFramer(private val channels: Int) {
    private val frame = ShortArray(960 * channels)
    private var filled = 0

    /** Calls [onFrame] for every whole frame of 960 samples per channel. */
    fun push(samples: ShortArray, onFrame: (ShortArray) -> Unit) {
        var at = 0
        while (at < samples.size) {
            val n = minOf(frame.size - filled, samples.size - at)
            System.arraycopy(samples, at, frame, filled, n)
            filled += n
            at += n
            if (filled == frame.size) {
                onFrame(frame)
                filled = 0
            }
        }
    }

    fun wipe() {
        frame.fill(0)
        filled = 0
    }
}
