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

import java.net.InetAddress

/**
 * Lets a WiFi Screen Streaming session steer the payload of a WFAS server.
 * The server keeps speaking plain WFAS v2: this only decides, between two
 * WiFi Screen Streaming applications that agreed on it, whether the payload
 * is PCM or Opus.
 */
class WfasOutput(
    private val server: WfasServer,
    override val port: Int,
    override val sampleRate: Int,
    override val channels: Int
) : WfssAudioOutput {

    override val opusAvailable: Boolean get() = server.opusAvailable

    override val generation: Int get() = server.generation

    override val compressionFailed: Boolean get() = server.compressionFailed

    override fun servingPeer(address: InetAddress): Boolean = server.servingPeer(address)

    override fun admit(address: InetAddress?) = server.admit(address)

    override fun beginSwitch(): Int = server.beginSwitch()

    override fun completeSwitch(encoding: Int, bitrate: Long, payloadChannels: Int) =
        server.completeSwitch(encoding == Wfss.AUDIO_OPUS, bitrate, payloadChannels)

    override fun protectAgainstLoss(on: Boolean) = server.protectAgainstLoss(on)

    override fun clock(): LongArray? = server.clock()
}

/**
 * Lets a WiFi Screen Streaming session start a WFAS client and tell it what
 * its payload holds.
 */
class WfasInput(
    private val sink: () -> WfasAudioSink,
    private val decoderFactory: (() -> WfasPayloadDecoder?)?,
    private val onStatus: (String) -> Unit
) : WfssAudioInput {

    @Volatile
    private var client: WfasClient? = null

    val canDecompress: Boolean get() = decoderFactory != null

    override fun start(address: InetAddress, port: Int, sampleRate: Int, channels: Int) {
        runCatching { client?.stop() }
        client = WfasClient(address, port, sampleRate, channels, sink(), decoderFactory, onStatus).also { it.start() }
    }

    override fun prepare(encoding: Int, bitrate: Long, payloadChannels: Int, lastSeq: Int): Boolean =
        client?.prepare(encoding == Wfss.AUDIO_OPUS, payloadChannels, lastSeq) ?: false

    override fun playing(): Long = client?.playing() ?: -1L

    override fun stop() {
        runCatching { client?.stop() }
        client = null
    }
}

