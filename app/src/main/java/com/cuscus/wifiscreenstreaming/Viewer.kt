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
import com.cuscus.wifiscreenstreaming.core.InputMessage
import com.cuscus.wifiscreenstreaming.core.Lan
import com.cuscus.wifiscreenstreaming.core.WfasInput
import com.cuscus.wifiscreenstreaming.core.WfssCaps
import com.cuscus.wifiscreenstreaming.core.WfssConnect
import com.cuscus.wifiscreenstreaming.core.WfssDescriptor
import com.cuscus.wifiscreenstreaming.core.WfssLink
import com.cuscus.wifiscreenstreaming.core.WfssPreamble
import com.cuscus.wifiscreenstreaming.core.WfssPrefs
import com.cuscus.wifiscreenstreaming.core.WfssPrefsMessage
import com.cuscus.wifiscreenstreaming.core.WfssProfile
import com.cuscus.wifiscreenstreaming.core.WfssReceiver
import com.cuscus.wifiscreenstreaming.core.WfssView
import com.cuscus.wifiscreenstreaming.core.WssIdentity
import com.cuscus.wifiscreenstreaming.core.WssProtocolException
import com.cuscus.wifiscreenstreaming.core.WssRefusal
import com.cuscus.wifiscreenstreaming.core.WssText
import com.cuscus.wifiscreenstreaming.media.AndroidCodecs
import com.cuscus.wifiscreenstreaming.media.AudioTrackSink
import com.cuscus.wifiscreenstreaming.media.CodecOpusDecoder
import com.cuscus.wifiscreenstreaming.media.SurfaceDecoder
import java.io.BufferedInputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/*
 * Module: app/receiver (Android)
 *
 * Opens one session towards a transmitter (shared core WfssConnect and
 * WfssReceiver) and connects it to the stage's surface, the speakers and
 * the input of the person, through the media module's implementations.
 */

/**
 * The receiver side of this device: it connects to a transmitter of the
 * local network, shows its screen on the stage, plays its sound and, on a
 * paired session, drives it.
 *
 * It connects only to numeric addresses of the local network: a name is
 * never resolved. Nothing about a session is kept once it ends.
 */
class Viewer(
    private val trust: Trust,
    private val surface: () -> Surface?,
    private val ui: Ui,
    /** Keeps the Wi-Fi radio out of power save while a session runs. */
    private val awake: WifiAwake? = null
) {

    /** How to open the session, as the person chose it. */
    enum class Intent {
        /** A verified session with a paired transmitter, or nothing. */
        PAIRED,

        /** Pair with the PIN first. */
        PAIR,

        /** Watch without verification: chosen explicitly, after being told what it means. */
        UNVERIFIED
    }

    class Wishes(
        /** The name the transmitter sees: the one in the settings, cleaned. */
        val name: String,
        val intent: Intent,
        /** The name the transmitter was listed under, to recognise someone answering in its place. */
        val listedAs: String?,
        val control: Boolean,
        val controlOnly: Boolean,
        val sound: Boolean,
        val neverCompress: Boolean,
        val profile: WfssProfile?,
        val maxWidth: Int,
        val maxHeight: Int,
        val maxFps: Int
    )

    interface Ui {
        fun note(text: String)
        fun audio(text: String)

        /** Blocks until the person typed the PIN shown on the transmitter, or gave up. */
        fun askPin(): String?

        /** Blocks until the person compared the two numbers. */
        fun confirmSas(sas: String): Boolean


        /**
         * The session is up. refusal is why the paired handshake that was
         * tried first failed, when one was tried and the session went on
         * without it; null otherwise.
         */
        fun opened(name: String, verified: Boolean, sas: String, picture: Boolean, refusal: String?, session: WfssReceiver)
        fun shape(shape: WfssDescriptor)
        fun view(snapshot: WfssView)
        fun profile(profile: WfssProfile)
        fun paired()

        /**
         * The transmitter is not one this device paired with, or not the one
         * it claims to be. Nothing was opened: watching it unverified is a
         * choice the person makes afterwards. suspicious is true when it
         * looks like someone answering in place of a paired transmitter.
         */
        fun refused(why: String, fingerprint: String?, suspicious: Boolean)

        /** The session is over. lost is true when it ended without the person asking. */
        fun closed(lost: Boolean, reason: String)
    }

    /**
     * What one start() owns. A boolean shared by every run would let a run
     * that was told to stop see the next start as its own permission to
     * go on.
     */
    private class Run {
        val alive = AtomicBoolean(true)

        @Volatile
        var socket: Socket? = null
    }

    private val gate = Any()

    @Volatile
    private var run: Run? = null

    private val side = Executors.newSingleThreadExecutor { body ->
        Thread(body, "viewer-side").also { it.isDaemon = true }
    }

    @Volatile
    private var session: WfssReceiver? = null

    @Volatile
    private var sound: AudioTrackSink? = null

    @Volatile
    private var decoder: SurfaceDecoder? = null

    val isRunning: Boolean get() = run?.alive?.get() == true

    val rendered: Long get() = decoder?.rendered ?: 0L

    fun start(host: String, port: Int, wishes: Wishes) {
        val mine = Run()
        synchronized(gate) {
            if (isRunning) return
            run = mine
        }
        Thread {
            var reason = ""
            var lost = false
            try {
                var again = true
                while (again && mine.alive.get()) {
                    val began = System.nanoTime()
                    again = runSession(host, port, wishes, mine)
                    // Keys wear out after hours of streaming. A transmitter that asks
                    // to start over right away is not doing that: no loop of connections.
                    if (again && System.nanoTime() - began < MIN_SESSION_FOR_RENEWAL_NS) {
                        ui.note("the transmitter asked to start over right after connecting: not followed")
                        again = false
                    }
                }
            } catch (e: java.net.ConnectException) {
                reason = unreachable(host, port)
                lost = true
            } catch (e: java.net.SocketTimeoutException) {
                reason = unreachable(host, port)
                lost = true
            } catch (e: java.net.NoRouteToHostException) {
                reason = unreachable(host, port)
                lost = true
            } catch (e: Throwable) {
                reason = e.message ?: e.javaClass.simpleName
                lost = true
            } finally {
                val asked = !mine.alive.getAndSet(false)
                runCatching { mine.socket?.close() }
                mine.socket = null
                // After a stop a new start may already be on its way: what it set is not this run's to clear.
                if (run === mine) {
                    session = null
                    decoder = null
                    sound = null
                    ui.closed(lost && !asked, reason)
                }
            }
        }.also {
            it.isDaemon = true
            it.name = "viewer"
            it.start()
        }
    }

    fun stop() {
        val mine = run ?: return
        if (!mine.alive.getAndSet(false)) return
        val active = session
        val open = mine.socket
        side.execute {
            runCatching { active?.stop("the viewer was closed") }
            runCatching { open?.close() }
        }
    }

    /** Tells the transmitter whether anybody is looking: when nobody is, it stops capturing. */
    fun wantPicture(on: Boolean) {
        val active = session ?: return
        side.execute { active.send(InputMessage.Video(on)) }
    }

    fun ask(profile: WfssProfile) {
        val active = session ?: return
        side.execute { active.ask(WfssPrefsMessage(profile.id, null, null, null, null)) }
    }

    fun mute(on: Boolean) {
        sound?.muted = on
    }

    /** The surface of the stage was destroyed: the decoder must not go on drawing into it. */
    fun surfaceLost() {
        decoder?.surfaceLost()
    }

    private fun unreachable(host: String, port: Int): String =
        "cannot reach $host:$port. Open WiFi Screen Streaming on the other device and press Start, " +
            "then check the address it shows."

    private fun dial(target: InetAddress, port: Int, mine: Run): Pair<Socket, BufferedInputStream> {
        // Straight to the address, whatever proxy the system is set up with.
        val made = Socket(java.net.Proxy.NO_PROXY)
        // stop() clears the flag and then closes the socket it finds; here the socket is
        // published and then the flag is read: one of the two always sees the other.
        mine.socket = made
        if (!mine.alive.get()) {
            runCatching { made.close() }
            throw IllegalStateException("the viewer was closed")
        }
        made.tcpNoDelay = true
        made.connect(InetSocketAddress(target, port), 5000)
        made.soTimeout = 8000
        val input = BufferedInputStream(made.getInputStream(), 16 * 1024)
        WfssPreamble.receive(input, fromTransmitter = true)
        WfssPreamble.send(made.getOutputStream())
        return made to input
    }

    /** One session. True when the transmitter asked to renegotiate and it should be opened again. */
    private fun runSession(host: String, port: Int, wishes: Wishes, mine: Run): Boolean {
        // Refuses host names and anything outside the local network before a single packet leaves.
        val target = Lan.require(host)
        val name = wishes.name

        var link: WfssLink? = null
        var sock: Socket? = null

        // One way in, the one the person chose. A failed verified session
        // never turns into an unverified one by itself.
        when (wishes.intent) {
            Intent.PAIRED -> {
                val known = trust.identityOrNull()
                if (known == null || trust.transmitters.isEmpty()) {
                    ui.refused("this device never paired with a transmitter: pair with the PIN shown there, or watch without verification", null, false)
                    return false
                }
                ui.note("connecting to $host:$port")
                val (made, input) = dial(target, port, mine)
                try {
                    link = WfssConnect.paired(made, input, known, null, null, name, { key -> trust.transmitters.isTrusted(key) }) { false }
                    sock = made
                } catch (e: WssRefusal) {
                    runCatching { made.close() }
                    val listedAs = wishes.listedAs?.let { WssText.clean(it) }?.takeIf { it.isNotBlank() }
                    val namesake = listedAs != null && trust.transmitters.all().any { it.name.equals(listedAs, ignoreCase = true) }
                    val suspicious = when (e.kind) {
                        WssRefusal.Kind.KEY_CHANGED, WssRefusal.Kind.ASKS_TO_PAIR -> true
                        WssRefusal.Kind.UNKNOWN_KEY -> namesake
                        WssRefusal.Kind.FORGOTTEN -> false
                    }
                    ui.refused(e.message ?: "not a verified transmitter", e.presentedKey?.let { WssIdentity.fingerprintOf(it) }, suspicious)
                    return false
                } catch (e: WssProtocolException) {
                    runCatching { made.close() }
                    throw e
                }
            }

            Intent.PAIR -> {
                val pin = ui.askPin() ?: return false
                if (!mine.alive.get()) return false
                ui.note("pairing with $host")
                val (made, input) = dial(target, port, mine)
                val paired = WfssConnect.paired(made, input, trust.identity(), null, pin, name) { sas -> ui.confirmSas(sas) }
                paired.peerKey?.let { trust.transmitters.remember(it, paired.peerName) }
                ui.paired()
                link = paired
                sock = made
            }

            Intent.UNVERIFIED -> {
                ui.note("connecting to $host:$port")
                val (made, input) = dial(target, port, mine)
                link = WfssConnect.watch(made, input, name)
                sock = made
                ui.note("waiting for the other device to let this one watch")
            }
        }

        val open = link ?: return false
        val channelSocket = sock ?: return false
        // A verified transmitter is shown by the name it had when it was paired,
        // not by the one it declares now: another paired device cannot pass for it.
        val shownName = open.peerKey?.takeIf { open.verified }?.let { trust.transmitters.find(it)?.name } ?: open.peerName
        if (!mine.alive.get()) {
            runCatching { channelSocket.close() }
            return false
        }
        val why: String? = null

        val picture = !wishes.controlOnly
        // WFAS is not authenticated: anyone on the network can send datagrams
        // that look like the transmitter's. From a transmitter that is not
        // verified the sound stays PCM, so no decoder ever parses them.
        val canOpus = !wishes.neverCompress && open.verified && AndroidCodecs.opusDecoder
        if (wishes.sound) ui.audio("WFAS sound is not encrypted: anyone on this network can listen to it")
        val screen = SurfaceDecoder(surface, { shape -> ui.shape(shape) }, { note -> ui.note(note) })
        decoder = screen

        var renegotiate = false
        val receiver = WfssReceiver(
            channelSocket,
            open,
            WfssReceiver.Setup(
                name = name,
                wantVideo = picture,
                wantAudio = picture && wishes.sound,
                wantInput = wishes.control && open.verified,
                codecs = AndroidCodecs.decoders(),
                maxWidth = wishes.maxWidth,
                maxHeight = wishes.maxHeight,
                maxFps = wishes.maxFps,
                opusAllowed = canOpus,
                request = wishes.profile?.let { WfssPrefsMessage(it.id, null, null, null, null) },
                video = if (picture) screen else null,
                audio = if (picture && wishes.sound) {
                    WfasInput(
                        sink = { AudioTrackSink { ui.audio(it) }.also { sound = it } },
                        decoderFactory = if (canOpus) ({ CodecOpusDecoder() }) else null,
                        onStatus = { ui.audio(it) }
                    )
                } else {
                    null
                }
            ),
            object : WfssReceiver.Listener {
                override fun event(message: String) = ui.note(message)

                override fun opened(caps: WfssCaps, verified: Boolean, video: Boolean, audio: Boolean, inputGranted: Boolean) {
                    val active = session ?: return
                    ui.opened(shownName, verified, open.sas, video, why, active)
                    if (!audio && wishes.sound && picture) ui.audio("audio: the transmitter is not sending sound")
                }

                override fun shape(shape: WfssDescriptor) = ui.shape(shape)

                override fun prefs(prefs: WfssPrefs) = ui.profile(prefs.profile)

                override fun view(snapshot: WfssView) = ui.view(snapshot)

                override fun renegotiate() {
                    renegotiate = true
                }
            }
        )
        session = receiver

        awake?.hold()
        val reason = try {
            receiver.run()
        } finally {
            awake?.release()
        }
        if (run === mine) {
            session = null
            decoder = null
            sound = null
        }
        if (mine.alive.get() && !renegotiate) throw IllegalStateException(reason)
        return renegotiate && mine.alive.get()
    }

    private companion object {
        const val MIN_SESSION_FOR_RENEWAL_NS = 60_000_000_000L
    }
}
