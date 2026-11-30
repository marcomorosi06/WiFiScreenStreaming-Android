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

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkRequest
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.DisplayMetrics
import android.view.Display
import com.cuscus.wifiscreenstreaming.core.DeviceRequest
import com.cuscus.wifiscreenstreaming.core.LanListener
import com.cuscus.wifiscreenstreaming.core.Lan
import com.cuscus.wifiscreenstreaming.core.PairingWindow
import com.cuscus.wifiscreenstreaming.core.WfasBeacon
import com.cuscus.wifiscreenstreaming.core.WfasOutput
import com.cuscus.wifiscreenstreaming.core.WfasServer
import com.cuscus.wifiscreenstreaming.core.Wfss
import com.cuscus.wifiscreenstreaming.core.WfssAccept
import com.cuscus.wifiscreenstreaming.core.WfssAudioOutput
import com.cuscus.wifiscreenstreaming.core.WfssAudioPref
import com.cuscus.wifiscreenstreaming.core.WfssBye
import com.cuscus.wifiscreenstreaming.core.WfssDim
import com.cuscus.wifiscreenstreaming.core.WfssLink
import com.cuscus.wifiscreenstreaming.core.WfssLive
import com.cuscus.wifiscreenstreaming.core.WfssOpenings
import com.cuscus.wifiscreenstreaming.core.WfssPreamble
import com.cuscus.wifiscreenstreaming.core.WfssPrefs
import com.cuscus.wifiscreenstreaming.core.WfssProfile
import com.cuscus.wifiscreenstreaming.core.WfssTransmitter
import com.cuscus.wifiscreenstreaming.core.WssText
import com.cuscus.wifiscreenstreaming.media.AndroidCodecs
import com.cuscus.wifiscreenstreaming.media.CodecOpusEncoder
import com.cuscus.wifiscreenstreaming.media.PlaybackAudioSource
import com.cuscus.wifiscreenstreaming.media.ProjectionSource
import java.io.BufferedInputStream
import java.net.NetworkInterface
import java.net.Socket
import java.security.SecureRandom
import java.util.concurrent.CountDownLatch

import java.util.concurrent.TimeUnit

/**
 * A device that never paired is asking to watch this screen. The id is
 * random and new for every request: an answer names the request it was
 * given to, and counts for that one only.
 */
class WatchRequest(val name: String, val address: String, val sas: String, val id: Long)

/** A device typed the PIN and asks to be remembered. The id works as in WatchRequest. */
class PairRequest(val name: String, val sas: String, val id: Long)

/*
 * Module: app/transmitter (Android)
 *
 * The transmitter side of this device: Cast holds what the activity shows
 * (in memory only), CastService runs the sharing. It wires the shared core
 * (LanListener, WfssAccept, WfssTransmitter, WfasServer) to the Android
 * pieces behind their interfaces (ProjectionSource, PlaybackAudioSource).
 *
 * Who gets in: only addresses of the local network, on the addresses this
 * device has there; paired devices; devices that never paired only to
 * watch, only as the settings say, never while a pairing PIN is shown, and
 * a paired device takes their place. Nobody can control this device.
 */

/** What the person chose for sharing this screen. Read from the settings when the service starts. */
class CastOptions(
    val name: String,
    val port: Int,
    val watch: String,
    val sound: Boolean,
    val neverCompress: Boolean,
    val soundOpen: Boolean,
    val hevc: Boolean,
    val profile: WfssProfile
) {
    companion object {
        const val WATCH_ASK = "ask"
        const val WATCH_PAIRED = "paired"
        const val WATCH_OPEN = "open"

        fun load(context: Context): CastOptions {
            val p = context.getSharedPreferences("wss", Context.MODE_PRIVATE)
            val watch = p.getString("txWatch", WATCH_ASK) ?: WATCH_ASK
            return CastOptions(
                name = WssText.clean(p.getString("name", null)).ifBlank { WssText.clean(Build.MODEL ?: "").ifBlank { "Android" } },
                port = p.getInt("txPort", 5000).coerceIn(1024, 65535),
                watch = if (watch in listOf(WATCH_ASK, WATCH_PAIRED, WATCH_OPEN)) watch else WATCH_ASK,
                sound = p.getBoolean("txSound", false),
                neverCompress = p.getBoolean("neverCompress", false),
                soundOpen = p.getBoolean("txSoundOpen", false),
                hevc = p.getBoolean("txHevc", false),
                profile = WfssProfile.named(p.getString("txProfile", null))
            )
        }
    }
}

/**
 * What the sharing service is doing, for the activity to show. It lives in
 * memory only: when the service stops, everything here is cleared.
 */
object Cast {

    @Volatile var running = false
    @Volatile var addresses: List<String> = emptyList()
    @Volatile var port = 5000
    @Volatile var viewer: String? = null
    @Volatile var viewerVerified = false
    @Volatile var live: WfssLive? = null
    @Volatile var note = ""
    @Volatile var pairingPin: String? = null
    /** When the open pairing window closes by itself (System.currentTimeMillis), for the countdown on screen. */
    @Volatile var pairingClosesAt = 0L
    /** When it opened, for the bar of the notification. */
    @Volatile var pairingOpenedAt = 0L
    /** When the device watching now began (System.currentTimeMillis), 0 when nobody watches. */
    @Volatile var watchingSince = 0L
    @Volatile var pairingSas: String? = null
    @Volatile var watchRequest: WatchRequest? = null
    @Volatile var deviceRequest: PairRequest? = null

    /** Goes up every time the sharing service stores a pairing: the lists on disk changed. */
    @Volatile var pairings = 0

    /** Called on any change, from any thread. The activity copies what it needs on its own thread. */
    @Volatile var listener: (() -> Unit)? = null

    /** Set by the running service: ends the session of a device that is watching without having paired. */
    @Volatile internal var dropUnpaired: ((String) -> Unit)? = null

    @Volatile private var pairing: PairingWindow? = null
    @Volatile private var watchAnswer: Answer? = null
    @Volatile private var deviceAnswer: Answer? = null

    // A request and the answer waiting for it change together.
    private val asking = Any()
    private val random = SecureRandom()

    /** Never zero: zero is what an intent without an id reads as. */
    internal fun newId(): Long {
        while (true) {
            val id = random.nextLong()
            if (id != 0L) return id
        }
    }

    private class Answer {
        private val latch = CountDownLatch(1)
        @Volatile private var value = false
        fun give(v: Boolean) {
            value = v
            latch.countDown()
        }
        fun await(seconds: Long): Boolean {
            runCatching { latch.await(seconds, TimeUnit.SECONDS) }
            return value
        }
    }

    /** Set by the running service: its notification follows what changes here. */
    @Volatile internal var onChange: (() -> Unit)? = null

    fun changed() {
        runCatching { listener?.invoke() }
        runCatching { onChange?.invoke() }
    }

    fun say(text: String) {
        note = text
        changed()
    }

    fun openPairing() {
        closePairing()
        // The PIN is about to be on this screen: nobody who has not paired may be looking at it.
        dropUnpaired?.invoke("a pairing is starting on this device")
        val window = PairingWindow()
        pairing = window
        pairingOpenedAt = System.currentTimeMillis()
        pairingClosesAt = pairingOpenedAt + window.secondsLeft * 1000L
        pairingPin = window.display
        pairingSas = null
        changed()
        // The window closes by itself, on time or on too many wrong PINs: the PIN must not
        // stay on screen after that. While a number is being compared it is left alone.
        Thread {
            while (pairing === window && (window.isOpen || pairingSas != null)) {
                runCatching { Thread.sleep(500) }
            }
            if (pairing === window) closePairing()
        }.also {
            it.isDaemon = true
            it.name = "cast-pairing"
            it.start()
        }
    }

    fun closePairing() {
        pairing?.close()
        pairing = null
        pairingPin = null
        pairingSas = null
        changed()
    }

    internal fun pairingWindow(): PairingWindow? = pairing?.takeIf { it.isOpen }

    /** The number of the pairing in progress, or null when that pairing is over without a device stored. */
    internal fun showSas(sas: String?) {
        // A handshake may still be running after its window closed: its number has no place to be shown.
        if (sas != null && pairing == null) return
        pairingSas = sas
        changed()
    }

    internal fun stored() {
        pairings++
        changed()
    }

    /** No answer within the time is a no: a screen is never shown because nobody was there to refuse. */
    internal fun askWatch(request: WatchRequest): Boolean {
        val answer = Answer()
        synchronized(asking) {
            watchAnswer?.give(false)
            watchAnswer = answer
            watchRequest = request
        }
        changed()
        val allowed = answer.await(45)
        val over = synchronized(asking) {
            if (watchAnswer === answer) {
                watchAnswer = null
                watchRequest = null
                true
            } else {
                false
            }
        }
        if (over) changed()
        return allowed
    }

    /** An answer for a request that is not the one being asked right now is ignored. */
    fun answerWatch(id: Long, allow: Boolean) {
        synchronized(asking) {
            if (watchRequest?.id != id) return
            watchAnswer?.give(allow)
            watchAnswer = null
            watchRequest = null
        }
        changed()
    }

    internal fun askDevice(device: DeviceRequest): Boolean {
        val answer = Answer()
        val request = PairRequest(device.name, device.sas, newId())
        synchronized(asking) {
            deviceAnswer?.give(false)
            deviceAnswer = answer
            deviceRequest = request
        }
        changed()
        val allowed = answer.await(120)
        val over = synchronized(asking) {
            if (deviceAnswer === answer) {
                deviceAnswer = null
                deviceRequest = null
                true
            } else {
                false
            }
        }
        if (over) changed()
        return allowed
    }

    /** As for answerWatch: only the request with this id is answered. */
    fun answerDevice(id: Long, allow: Boolean) {
        synchronized(asking) {
            if (deviceRequest?.id != id) return
            deviceAnswer?.give(allow)
            deviceAnswer = null
            deviceRequest = null
        }
        if (allow) closePairing()
        changed()
    }

    internal fun reset() {
        running = false
        addresses = emptyList()
        viewer = null
        viewerVerified = false
        live = null
        watchingSince = 0L
        synchronized(asking) {
            watchAnswer?.give(false)
            deviceAnswer?.give(false)
            watchAnswer = null
            deviceAnswer = null
            watchRequest = null
            deviceRequest = null
        }
        pairing?.close()
        pairing = null
        pairingPin = null
        pairingSas = null
        changed()
    }
}

/**
 * Shares the screen of this device as a WFSS v1 transmitter.
 *
 * It only exists while the person keeps sharing on: a notification that
 * cannot be dismissed says so the whole time, with a button to stop.
 * Who gets in follows the same rules as on the desktop: addresses of the
 * local network only, paired devices, and devices that never paired only
 * to watch and only as the settings say. Nobody can control this device.
 */
class CastService : Service() {

    private val main = Handler(Looper.getMainLooper())

    @Volatile
    private var running = false

    private var options: CastOptions? = null
    private var trust: Trust? = null
    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var densityDpi = 320
    private var server: LanListener? = null
    private val links by lazy { AndroidLinks(this) }
    private val awake by lazy { WifiAwake(this, "share") }
    private val notice by lazy { CastNotice(this) }
    private var audio: WfasServer? = null
    private var audioOutput: WfssAudioOutput? = null
    private var beacon: WfasBeacon? = null
    private var registration: NsdManager.RegistrationListener? = null
    private var networks: ConnectivityManager.NetworkCallback? = null

    // The size of what is shared as the projection last reported it, for the sessions still to come.
    @Volatile
    private var contentWidth = 0

    @Volatile
    private var contentHeight = 0

    private val readdress = Runnable {
        if (running) {
            val now = lanAddresses()
            if (now != Cast.addresses) {
                Cast.addresses = now
                Cast.changed()
            }
        }
    }

    @Volatile
    private var source: ProjectionSource? = null

    // A monitor with wait/notify: only java.lang.Object has them.
    @Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")
    private val sessionLock = java.lang.Object()
    private var current: WfssTransmitter? = null
    private var currentSocket: Socket? = null
    private var currentVerified = false
    // Places for connections still in their opening: bounded, fair, never held forever (see WfssOpenings).
    private val openings = WfssOpenings()
    private val promptLock = Any()
    private var prompting = false
    private val turnedAway = HashMap<String, Long>()
    private var quietUntil = 0L
    private var refusals = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        TechLog.load(this)
        when (intent?.action) {
            ACTION_STOP -> {
                shutdown("stopped")
                return START_NOT_STICKY
            }
            ACTION_WATCH_YES, ACTION_WATCH_NO -> {
                Cast.answerWatch(intent.getLongExtra(EXTRA_ASK, 0L), intent.action == ACTION_WATCH_YES)
                // An answer that arrives when nothing is shared must not leave the service up.
                if (!running) stopSelf()
                return START_NOT_STICKY
            }
            ACTION_START -> {
                if (running) return START_NOT_STICKY
                val code = intent.getIntExtra(EXTRA_CODE, Activity.RESULT_CANCELED)
                @Suppress("DEPRECATION")
                val grant: Intent? = if (Build.VERSION.SDK_INT >= 33) {
                    intent.getParcelableExtra(EXTRA_GRANT, Intent::class.java)
                } else {
                    intent.getParcelableExtra(EXTRA_GRANT)
                }
                if (code != Activity.RESULT_OK || grant == null) {
                    // A service asked for with startForegroundService has to show its
                    // notification before it may leave, or the system ends the application.
                    notice.createChannels()
                    runCatching { foreground(notice.starting()) }
                    shutdown("no grant")
                    return START_NOT_STICKY
                }
                begin(code, grant)
            }
            else -> if (!running) stopSelf()
        }
        // If the system kills the service the sharing is over: it is never restarted behind the person's back.
        return START_NOT_STICKY
    }

    private fun begin(code: Int, grant: Intent) {
        notice.createChannels()
        // The notification has to be up before the projection is taken.
        try {
            foreground(notice.starting())
        } catch (e: Exception) {
            // The system may refuse, for instance when the grant arrives with the application in the background.
            Cast.say("the system refused to start the sharing: ${e.message ?: e.javaClass.simpleName}")
            stopSelf()
            return
        }

        // From here the notification follows every change of what is shown.
        Cast.onChange = { notice.refresh() }

        val chosen = CastOptions.load(this)
        options = chosen
        trust = Trust(this)

        val manager = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        val granted = runCatching { manager.getMediaProjection(code, grant) }.getOrNull()
        if (granted == null) {
            Cast.say("the system did not grant the screen")
            shutdown("no projection")
            return
        }
        projection = granted
        granted.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() {
                // The person, or the system, ended the sharing from outside.
                shutdown("the system ended the screen sharing")
            }

            override fun onCapturedContentResize(width: Int, height: Int) {
                contentWidth = width
                contentHeight = height
                source?.contentResized(width, height)
            }
        }, main)

        val screen = (getSystemService(Context.DISPLAY_SERVICE) as DisplayManager).getDisplay(Display.DEFAULT_DISPLAY)
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION")
        screen?.getRealMetrics(metrics)
        densityDpi = if (metrics.densityDpi > 0) metrics.densityDpi else 320
        val w = (metrics.widthPixels and 1.inv()).coerceAtLeast(320)
        val h = (metrics.heightPixels and 1.inv()).coerceAtLeast(320)

        // One virtual display for the whole run, as recent Android versions
        // demand. It starts without a surface: until a receiver is connected
        // nothing is drawn into it.
        display = runCatching {
            granted.createVirtualDisplay(
                "wifi-screen-streaming", w, h, densityDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, null, null, null
            )
        }.getOrNull()
        if (display == null) {
            Cast.say("the system refused to mirror the screen")
            shutdown("no virtual display")
            return
        }

        // One socket per IPv4 address of Wi-Fi, Ethernet, the hotspot or USB
        // tethering, never the wildcard. Mobile data (even with a carrier's
        // private 10.x address) and VPNs do not even complete a connection.
        val socket = LanListener(chosen.port, null, links) { Cast.say(it) }
        if (!socket.start()) {
            shutdown("port busy")
            return
        }
        server = socket
        running = true
        Cast.dropUnpaired = { reason -> dropUnpairedViewer(reason) }

        Cast.port = chosen.port
        Cast.addresses = lanAddresses()
        Cast.running = true
        Cast.say("ready: nobody is watching, nothing is being captured")
        // After the note above: when the sound cannot be sent, the reason is what stays written.
        startAudio(chosen, granted)
        watchNetworks()
        announce()

        Thread { acceptLoop(socket) }.also {
            it.isDaemon = true
            it.name = "cast-server"
            it.start()
        }
    }

    private fun startAudio(chosen: CastOptions, granted: MediaProjection) {
        if (!chosen.sound) return
        if (Build.VERSION.SDK_INT < 29) {
            Cast.say("sound: this Android version cannot capture what the device plays (it needs Android 10)")
            return
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            Cast.say("sound: off, the permission to capture the sound of this device was not given")
            return
        }
        val opus = !chosen.neverCompress && AndroidCodecs.opusEncoder
        val wfas = WfasServer(
            port = AUDIO_PORT,
            sampleRate = 48000,
            channels = 2,
            source = PlaybackAudioSource(granted, 48000, 2),
            onEvent = { Cast.say(it) },
            quietHint = "Play something on this device to check. Some applications do not allow their sound to be captured.",
            encoderFactory = if (opus) ({ CodecOpusEncoder() }) else null,
            // Unless the person opened it to WiFi Audio Streaming clients, only
            // the receiver of a session that asked for the sound is served.
            restricted = !chosen.soundOpen,
            links = links
        )
        if (wfas.start()) {
            audio = wfas
            audioOutput = WfasOutput(wfas, AUDIO_PORT, 48000, 2)
            if (chosen.soundOpen) {
                beacon = WfasBeacon(
                    name = "${chosen.name}-WFSS",
                    port = AUDIO_PORT,
                    sampleRate = 48000,
                    channels = 2,
                    onEvent = { Cast.say(it) }
                ).also { it.start() }
            }
        }
    }

    private fun foreground(notice: Notification) {
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(CastNotice.NOTICE_ID, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        } else {
            startForeground(CastNotice.NOTICE_ID, notice)
        }
    }

    /** The addresses shown to the person follow the network: Wi-Fi changed, a hotspot came up. */
    private fun watchNetworks() {
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = moved()
            override fun onLost(network: Network) = moved()
            override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) = moved()

            private fun moved() {
                // The interfaces settle a moment after the system says so.
                main.removeCallbacks(readdress)
                main.postDelayed(readdress, 500)
            }
        }
        runCatching {
            (getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager)
                .registerNetworkCallback(NetworkRequest.Builder().build(), callback)
            networks = callback
        }
    }

    private fun deviceName(): String = options?.name ?: "Android"

    /** The addresses shown to the person: exactly the ones listened on. */
    private fun lanAddresses(): List<String> =
        runCatching { Lan.localAddresses(links).mapNotNull { it.address.hostAddress } }.getOrDefault(emptyList())

    // ------------------------------------------------------------------
    // Announcing on the local network
    // ------------------------------------------------------------------

    private fun announce() {
        if (!running || registration != null) return
        val chosen = options ?: return
        val info = NsdServiceInfo().apply {
            serviceName = deviceName()
            serviceType = "_wfss._tcp."
            port = chosen.port
            setAttribute("wfss", Wfss.VERSION.toString())
            setAttribute("name", deviceName())
        }
        val listener = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(info: NsdServiceInfo) = Unit
            override fun onRegistrationFailed(info: NsdServiceInfo, code: Int) {
                registration = null
            }
            override fun onServiceUnregistered(info: NsdServiceInfo) = Unit
            override fun onUnregistrationFailed(info: NsdServiceInfo, code: Int) = Unit
        }
        registration = listener
        runCatching {
            (getSystemService(Context.NSD_SERVICE) as NsdManager).registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
        }.onFailure { registration = null }
    }

    private fun silence() {
        val listener = registration ?: return
        registration = null
        runCatching { (getSystemService(Context.NSD_SERVICE) as NsdManager).unregisterService(listener) }
    }

    // ------------------------------------------------------------------
    // Sessions
    // ------------------------------------------------------------------

    private fun acceptLoop(socket: LanListener) {
        while (running) {
            val client = socket.accept() ?: break
            val from = client.inetAddress
            val into = client.localAddress
            if (!Lan.isLocal(from) || into == null || !Lan.isLocal(into)) {
                // Not the local network: closed without a word.
                runCatching { client.close() }
                continue
            }
            val key = from.hostAddress ?: ""
            val ticket = openings.admit(key, client)
            if (ticket == null) {
                runCatching { client.close() }
                continue
            }
            Thread {
                try {
                    open(client, ticket)
                } catch (e: Throwable) {
                    if (running) Cast.say("${from.hostAddress}: ${e.message ?: e.javaClass.simpleName}")
                } finally {
                    // Idempotent: the place is given back whatever path the opening took.
                    ticket.done()
                    runCatching { client.close() }
                }
            }.also {
                it.isDaemon = true
                it.name = "cast-session"
                it.start()
            }
        }
        if (running) main.post { shutdown("the listening socket closed") }
    }

    private fun refuse(link: WfssLink, code: Int, text: String) {
        runCatching { link.channel.send(WfssBye(code, text).encode()) }
        link.wipe()
    }

    private val busy: Boolean get() = synchronized(sessionLock) { current != null || currentSocket != null }

    private fun open(client: Socket, ticket: WfssOpenings.Ticket) {
        val chosen = options ?: return
        val who = client.inetAddress.hostAddress ?: "?"
        val link: WfssLink
        var numbered = false
        try {
            client.tcpNoDelay = true
            client.soTimeout = 8000
            val input = BufferedInputStream(client.getInputStream(), 16 * 1024)
            WfssPreamble.send(client.getOutputStream())
            WfssPreamble.receive(input, fromTransmitter = false)

            val store = trust
            val identity = store?.identityOrNull()
            link = WfssAccept.accept(
                socket = client,
                input = input,
                trust = if (store != null && identity != null) WfssAccept.Trust(identity, store.receivers) else null,
                pairing = Cast.pairingWindow(),
                name = deviceName(),
                // Nobody watches without pairing while a PIN is on this screen.
                allowUnverified = chosen.watch != CastOptions.WATCH_PAIRED && Cast.pairingWindow() == null,
                onSas = { sas ->
                    numbered = true
                    Cast.showSas(sas)
                },
                approve = { request -> Cast.askDevice(request) },
                deadline = ticket.clock
            )
            ticket.handshakeDone()
            // A pairing that went through is on disk now: whoever shows the count reads it again.
            if (link.paired) Cast.stored()

            if (busy && !(link.verified && makeRoom())) {
                refuse(link, Wfss.BYE_BUSY, "this device is already showing its screen to another one")
                return
            }

            if (!link.verified && Cast.pairingWindow() != null) {
                refuse(link, Wfss.BYE_REFUSED, "a pairing is in progress: try again in a moment")
                return
            }

            if (!link.verified && chosen.watch == CastOptions.WATCH_ASK) {
                // One question at a time, none for a minute to an address that
                // was just told no, and after every no a pause for everybody
                // that grows: nobody can keep a question bouncing on this screen.
                val now = System.currentTimeMillis()
                val ask = synchronized(promptLock) {
                    turnedAway.entries.removeAll { it.value < now }
                    if (prompting || now < quietUntil || turnedAway.containsKey(who)) {
                        false
                    } else {
                        prompting = true
                        true
                    }
                }
                if (!ask) {
                    refuse(link, Wfss.BYE_REFUSED, "watching was not allowed")
                    return
                }
                val request = WatchRequest(WssText.clean(link.peerName), who, link.sas, Cast.newId())
                notice.askWatch(request, ASK_SECONDS)
                ticket.waitingForPerson(true)
                val allowed = try {
                    Cast.askWatch(request)
                } finally {
                    ticket.waitingForPerson(false)
                    synchronized(promptLock) { prompting = false }
                    notice.cancelAsk()
                }
                if (!allowed || !running) {
                    synchronized(promptLock) {
                        val at = System.currentTimeMillis()
                        if (turnedAway.size >= MAX_TURNED_AWAY) turnedAway.clear()
                        turnedAway[who] = at + TURNED_AWAY_MS
                        refusals = minOf(refusals + 1, 5)
                        quietUntil = at + minOf(TURNED_AWAY_MS, QUIET_AFTER_NO_MS shl (refusals - 1))
                    }
                    refuse(link, Wfss.BYE_REFUSED, "watching was not allowed")
                    Cast.say("${WssText.clean(link.peerName)} was not allowed to watch")
                    return
                }
                synchronized(promptLock) { refusals = 0 }
            }
        } catch (e: Throwable) {
            // This pairing ended without a device stored: its number goes, the PIN is back
            // for as long as the window stays open.
            if (numbered) Cast.showSas(null)
            throw e
        } finally {
            ticket.done()
        }

        val mine = synchronized(sessionLock) {
            if (current != null || currentSocket != null || !running) {
                false
            } else {
                currentSocket = client
                currentVerified = link.verified
                true
            }
        }
        if (!mine) {
            refuse(link, Wfss.BYE_BUSY, "this device is already showing its screen to another one")
            return
        }
        try {
            session(client, link, chosen)
        } finally {
            synchronized(sessionLock) {
                current = null
                currentSocket = null
                currentVerified = false
                sessionLock.notifyAll()
            }
        }
    }

    /** A paired device arrives while one that never paired is watching: the paired one comes first. */
    private fun makeRoom(): Boolean = synchronized(sessionLock) {
        if (current == null && currentSocket == null) return true
        if (currentVerified) return false
        Cast.say("a paired device connected: the unpaired viewer is disconnected")
        val active = current
        if (active != null) runCatching { active.stop("a paired device took its place") } else runCatching { currentSocket?.close() }
        val deadline = System.currentTimeMillis() + 3_000L
        while ((current != null || currentSocket != null) && System.currentTimeMillis() < deadline) sessionLock.wait(100)
        current == null && currentSocket == null
    }

    private fun dropUnpairedViewer(reason: String) {
        val (active, socket) = synchronized(sessionLock) {
            if ((current != null || currentSocket != null) && !currentVerified) Pair(current, currentSocket) else Pair(null, null)
        }
        if (active == null && socket == null) return
        Thread {
            if (active != null) runCatching { active.stop(reason) } else runCatching { socket?.close() }
        }.start()
        Cast.say("the device watching without pairing was disconnected: it would have seen the PIN")
    }

    private fun session(client: Socket, link: WfssLink, chosen: CastOptions) {
        val vd = display ?: return
        silence()

        Cast.viewer = WssText.clean(link.peerName)
        Cast.viewerVerified = link.verified
        val who = WssText.clean(link.peerName)
        Cast.say(if (link.verified) "$who is watching (paired)" else "$who is watching, NOT paired")
        Cast.watchingSince = System.currentTimeMillis()
        notice.refresh(force = true)

        val available = AndroidCodecs.encoders()
        val preferred = if (chosen.hevc && available and Wfss.codecBit(Wfss.CODEC_H265) != 0) Wfss.CODEC_H265 else Wfss.CODEC_H264

        val prefs = WfssPrefs(
            profile = chosen.profile,
            scale = WfssDim.free(50, 100),
            fps = WfssDim.free(5, 60),
            bitrate = WfssDim(true, 0, 0, 0),
            audio = WfssAudioPref(if (chosen.neverCompress) WfssAudioPref.PCM else WfssAudioPref.AUTO, 0)
        )

        val transmitter = WfssTransmitter(
            client,
            link,
            WfssTransmitter.Setup(
                name = deviceName(),
                prefs = prefs,
                codecs = available,
                preferredCodec = preferred,
                video = { codec ->
                    ProjectionSource(this, vd, codec, 60, densityDpi) { Cast.say(it) }.also {
                        val w = contentWidth
                        val h = contentHeight
                        if (w > 0 && h > 0) it.contentResized(w, h)
                        source = it
                    }
                },
                audio = audioOutput,
                // Nothing can inject touches into another application without
                // special system privileges this application does not ask for.
                inputAllowed = false,
                opusAllowed = !chosen.neverCompress
            ),
            object : WfssTransmitter.Listener {
                override fun event(message: String) = Cast.say(message)

                override fun live(snapshot: WfssLive) {
                    Cast.live = snapshot
                    Cast.changed()
                    notice.refresh()
                }
            }
        )
        synchronized(sessionLock) { current = transmitter }

        try {
            awake.hold()
            val reason = if (running) transmitter.run() else "stopped"
            if (running) Cast.say("session ended: $reason")
        } finally {
            awake.release()
            runCatching { source?.stop() }
            source = null
            Cast.viewer = null
            Cast.viewerVerified = false
            Cast.live = null
            Cast.watchingSince = 0L
            Cast.changed()
            if (running) {
                notice.refresh(force = true)
                main.post { announce() }
            }
        }
    }

    // ------------------------------------------------------------------
    // Notifications
    // ------------------------------------------------------------------

    // Everything about them lives in CastNotice: Live Updates on Android 16.

    // ------------------------------------------------------------------
    // Stopping
    // ------------------------------------------------------------------

    private fun shutdown(reason: String) {
        val was = running
        running = false
        main.removeCallbacks(readdress)
        networks?.let { callback ->
            runCatching { (getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager).unregisterNetworkCallback(callback) }
        }
        networks = null
        contentWidth = 0
        contentHeight = 0
        silence()
        runCatching { server?.close() }
        server = null
        val active = synchronized(sessionLock) { current }
        val open = synchronized(sessionLock) { currentSocket }
        Thread {
            runCatching { active?.stop("the sharing was stopped") }
            runCatching { open?.close() }
        }.start()
        Cast.dropUnpaired = null
        runCatching { beacon?.stop() }
        beacon = null
        val sound = audio
        audio = null
        audioOutput = null
        if (sound != null) Thread { runCatching { sound.stop() } }.start()
        runCatching { source?.stop() }
        source = null
        runCatching { display?.release() }
        display = null
        runCatching { projection?.stop() }
        projection = null
        Cast.onChange = null
        notice.close()
        Cast.reset()
        if (was) Cast.say("sharing stopped")
        if (Build.VERSION.SDK_INT >= 24) {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } else {
            @Suppress("DEPRECATION")
            stopForeground(true)
        }
        stopSelf()
    }

    override fun onDestroy() {
        if (running) shutdown("destroyed")
        super.onDestroy()
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        // The application was swiped away: the sharing does not go on without its window.
        shutdown("the application was closed")
        super.onTaskRemoved(rootIntent)
    }

    companion object {
        const val ACTION_START = "com.cuscus.wifiscreenstreaming.CAST_START"
        const val ACTION_STOP = "com.cuscus.wifiscreenstreaming.CAST_STOP"
        const val ACTION_WATCH_YES = "com.cuscus.wifiscreenstreaming.WATCH_YES"
        const val ACTION_WATCH_NO = "com.cuscus.wifiscreenstreaming.WATCH_NO"
        const val EXTRA_CODE = "code"
        const val EXTRA_GRANT = "grant"
        const val EXTRA_ASK = "ask"

        /** How long a request to watch waits for an answer: Cast.askWatch waits as long. */
        private const val ASK_SECONDS = 45L
        private const val AUDIO_PORT = 9090
        private const val TURNED_AWAY_MS = 60_000L
        private const val QUIET_AFTER_NO_MS = 5_000L
        private const val MAX_TURNED_AWAY = 256

        fun start(context: Context, code: Int, grant: Intent) {
            val intent = Intent(context, CastService::class.java)
                .setAction(ACTION_START)
                .putExtra(EXTRA_CODE, code)
                .putExtra(EXTRA_GRANT, grant)
            context.startForegroundService(intent)
        }

        fun stop(context: Context) {
            if (!Cast.running) return
            context.startService(Intent(context, CastService::class.java).setAction(ACTION_STOP))
        }
    }
}

