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

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkRequest
import android.os.Build
import android.os.Handler
import android.os.Looper
import com.cuscus.wifiscreenstreaming.core.Lan
import com.cuscus.wifiscreenstreaming.core.Wfss
import com.cuscus.wifiscreenstreaming.core.WfssBeacon
import com.cuscus.wifiscreenstreaming.core.WfssEvent
import com.cuscus.wifiscreenstreaming.core.WfssHost
import com.cuscus.wifiscreenstreaming.core.WfssLog
import com.cuscus.wifiscreenstreaming.core.WfssPair
import com.cuscus.wifiscreenstreaming.core.WfssStart
import com.cuscus.wifiscreenstreaming.core.WfssViewer
import java.io.File
import java.net.InetAddress

/*
 * Module: app/protocol (Android)
 *
 * The one place of the process where WFSS and WFSS-control on WFAS v3 run:
 * the native host (native/wfss-host, the bundle in wfss/ used unmodified),
 * started once on the archive in the directory of getNoBackupFilesDir()
 * with the key of ArchiveKey. Both halves of the application use it: the
 * sharing service as T, the activity as R and for the pairs.
 *
 * What the host says is kept here, in memory only, for whoever shows it:
 * the pairs, the pairing window, the question to the person, the devices
 * that show a PIN, the viewers. Pictures, sound and the values of the
 * encoder go straight to the side that uses them ([tx], [rx]).
 *
 * A question is answered only while it is shown, never within a second of
 * its appearance (section 40.1); no answer in 30 s is a no, and the host
 * counts that time.
 */

/** The pairing window of this device (WFAS v3 13.2): a code (with its QR text) or a PIN, open 120 s. */
class PairWindow(val pin: Boolean, val text: String, val qr: String, val openedAt: Long) {
    val closesAt: Long get() = openedAt + WINDOW_MS

    companion object {
        const val WINDOW_MS = 120_000L
    }
}

/** A question of the host shown to the person. */
class Asked(val q: WfssEvent.Question) {
    val shownAt = System.currentTimeMillis()
    val readable: Boolean get() = System.currentTimeMillis() - shownAt >= READING_MS

    companion object {
        /** A yes given sooner than this after the question appeared is not taken (section 40.1). */
        const val READING_MS = 1_000L
    }
}

/** This device pairing with another one (as the side that types the code or the PIN). */
class ClientPairing(
    val pin: Boolean,
    val guest: Boolean,
    /** "waiting", "working", "compare" or "failed". */
    val stage: String,
    val code: Int? = null,
    val failed: String? = null
)

/** What the sharing service takes from the host: the values of the encoder and of the sound. */
interface ProtocolTx {
    fun onEncoder(e: WfssEvent.Encoder)
    fun onEncode(e: WfssEvent.Encode)
    fun onBitrate(bps: Long)
    fun onAudioEncoder(e: WfssEvent.AudioEncoder)
}

/** What the viewer takes from the host for the pair it watches. */
interface ProtocolRx {
    val pair: Int
    fun onWatch(e: WfssEvent.Watch)
    fun onVideoConfig(e: WfssEvent.VideoConfig)
    fun onVideoFrame(e: WfssEvent.VideoFrame)
    fun onAudioParams(e: WfssEvent.AudioParams)
    fun onAudioFrame(e: WfssEvent.AudioFrame)
    fun onControl(e: WfssEvent.Control)
    fun onState(e: WfssEvent.State)
}

object Protocol {

    private const val LOG_LIMIT = 200
    private const val LINKS_EVERY_MS = 5_000L

    private val main = Handler(Looper.getMainLooper())
    private var app: Context? = null
    private var links: AndroidLinks? = null
    private var linksSent: List<Pair<InetAddress, Int>>? = null
    private var networks: ConnectivityManager.NetworkCallback? = null

    @Volatile
    var host: WfssHost? = null
        private set

    // ------------------------------------------------------------- state

    /** Why WFSS is not available, or null. */
    @Volatile var error: String? = null
        private set
    @Volatile var ready = false
        private set
    @Volatile var pairs: List<WfssPair> = emptyList()
        private set

    // T
    @Volatile var window: PairWindow? = null
        private set
    @Volatile var question: Asked? = null
        private set
    @Volatile var viewers: List<WfssViewer> = emptyList()
        private set
    @Volatile var listening = 0
        private set
    @Volatile var paused: Map<Int, Long> = emptyMap()
        private set
    @Volatile var forgetAsked: Int? = null
        private set

    // R
    @Volatile var beacons: List<WfssBeacon> = emptyList()
        private set
    @Volatile var clientPairing: ClientPairing? = null
        private set

    /** The last thing worth saying, and the recent ones. */
    @Volatile var note: String = ""
        private set
    val log = ArrayDeque<String>()

    /** The activity: called on any change, from any thread. */
    @Volatile var listener: (() -> Unit)? = null

    /** The sharing service: its notification follows the questions and the window. */
    @Volatile var onChange: (() -> Unit)? = null

    @Volatile var tx: ProtocolTx? = null
    @Volatile var rx: ProtocolRx? = null

    /** A guest pair this device made to watch once: the session opens as soon as it is made. */
    @Volatile var onGuestPaired: ((Int) -> Unit)? = null

    fun changed() {
        runCatching { listener?.invoke() }
        runCatching { onChange?.invoke() }
    }

    fun say(text: String) {
        WfssLog.d("event") { text }
        synchronized(log) {
            log.addLast(text)
            while (log.size > LOG_LIMIT) log.removeFirst()
        }
        note = text
        changed()
    }

    // ------------------------------------------------------------- start

    /** Starts the host once for the process. Safe to call again: it does nothing then. */
    @Synchronized
    fun start(context: Context) {
        if (host != null) return
        val c = context.applicationContext
        app = c
        links = links ?: AndroidLinks(c)
        val key = try {
            ArchiveKey.load(c)
        } catch (e: Exception) {
            fail("the key of the archive is not available: ${e.message ?: e.javaClass.simpleName}")
            return
        }
        val made = WfssHost { e -> event(e) }
        val code = try {
            System.loadLibrary("wfss_host")
            made.start(ArchiveKey.dir(c).path, key, deviceName(c), null)
        } catch (e: Throwable) {
            fail("the protocol library could not be loaded: ${e.message ?: e.javaClass.simpleName}")
            return
        } finally {
            key.fill(0)
        }
        if (code != WfssStart.OK) {
            fail(WfssStart.describe(code))
            return
        }
        host = made
        error = null
        watchNetworks(c)
        changed()
    }

    private fun fail(why: String) {
        error = why
        ready = false
        say("WFSS not started: $why")
    }

    /** The name declared when pairing: the one in the settings, or the model. */
    fun deviceName(context: Context): String {
        val p = context.getSharedPreferences("wss", Context.MODE_PRIVATE)
        return cleanName(p.getString("name", "") ?: "").ifBlank { cleanName(Build.MODEL ?: "").ifBlank { "Android" } }
    }

    /** A name typed by the person: printable characters only, at most 32 bytes of UTF-8 (WFAS v3 13.2). */
    fun cleanName(text: String): String {
        val kept = text.filter { !Character.isISOControl(it) && Character.getType(it) != Character.FORMAT.toInt() }.trim()
        val out = StringBuilder()
        var used = 0
        for (cp in kept.codePoints()) {
            val n = String(Character.toChars(cp)).toByteArray(Charsets.UTF_8).size
            if (used + n > 32) break
            out.appendCodePoint(cp)
            used += n
        }
        return out.toString()
    }

    /** The settings of section 6.7 that this application uses. Android never encodes in software. */
    private fun sendSettings() {
        val c = app ?: return
        host?.name(deviceName(c))
        host?.settings(maxViewers = 4, multicast = false, dscp = true, superBlocked = false, softwareOnly = false)
    }

    fun nameChanged() {
        val c = app ?: return
        host?.name(deviceName(c))
    }

    // ----------------------------------------------------------- network

    private val relink = object : Runnable {
        override fun run() {
            refreshLinks()
            main.removeCallbacks(this)
            if (host != null) main.postDelayed(this, LINKS_EVERY_MS)
        }
    }

    private fun watchNetworks(c: Context) {
        if (networks != null) return
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = moved()
            override fun onLost(network: Network) = moved()
            override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) = moved()

            private fun moved() {
                // The interfaces settle a moment after the system says so.
                main.removeCallbacks(relink)
                main.postDelayed(relink, 500)
            }
        }
        runCatching {
            (c.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager)
                .registerNetworkCallback(NetworkRequest.Builder().build(), callback)
            networks = callback
        }
        main.postDelayed(relink, LINKS_EVERY_MS)
    }

    /** The addresses of this device on the local network, with their prefix (section 7.3). */
    fun refreshLinks() {
        val h = host ?: return
        val l = links ?: return
        val now = WfssHost.linksOf(Lan.localAddresses(l))
        if (now != linksSent) {
            linksSent = now
            h.links(now)
            h.networkChanged()
            changed()
        }
    }

    /** The IPv4 addresses shown to the person. */
    fun addresses(): List<String> = linksSent?.mapNotNull { it.first.hostAddress } ?: emptyList()

    // ------------------------------------------------------------ events

    private fun event(e: WfssEvent) {
        // Pictures, sound and the encoder go straight to their side, off the
        // main thread: they must not wait for drawing.
        when (e) {
            is WfssEvent.VideoFrame -> return rx?.takeIf { it.pair == e.pair }?.onVideoFrame(e) ?: Unit
            is WfssEvent.AudioFrame -> return rx?.takeIf { it.pair == e.pair }?.onAudioFrame(e) ?: Unit
            is WfssEvent.VideoConfig -> return rx?.takeIf { it.pair == e.pair }?.onVideoConfig(e) ?: Unit
            is WfssEvent.AudioParams -> return rx?.takeIf { it.pair == e.pair }?.onAudioParams(e) ?: Unit
            is WfssEvent.State -> return rx?.takeIf { it.pair == e.pair }?.onState(e) ?: Unit
            is WfssEvent.Control -> return rx?.takeIf { it.pair == e.pair }?.onControl(e) ?: Unit
            is WfssEvent.Watch -> rx?.takeIf { it.pair == e.pair }?.onWatch(e)
            is WfssEvent.Encode -> return tx?.onEncode(e) ?: Unit
            is WfssEvent.Encoder -> return tx?.onEncoder(e) ?: Unit
            is WfssEvent.Bitrate -> return tx?.onBitrate(e.bps) ?: Unit
            is WfssEvent.AudioEncoder -> return tx?.onAudioEncoder(e) ?: Unit
            else -> Unit
        }
        state(e)
        changed()
    }

    private fun nameOf(pair: Int): String = pairs.firstOrNull { it.id == pair }?.name?.ifEmpty { null } ?: "a paired device"

    private fun state(e: WfssEvent) {
        when (e) {
            WfssEvent.Ready -> {
                ready = true
                sendSettings()
                linksSent = null
                main.post { refreshLinks() }
                say("WFSS ready: ${ArchiveKey.LABEL} keeps the key of the archive")
            }
            is WfssEvent.Pairs -> pairs = e.pairs
            is WfssEvent.Window -> {
                window = PairWindow(e.kind == Wfss.WINDOW_PIN, e.text, e.qr, System.currentTimeMillis())
                say(if (e.kind == Wfss.WINDOW_PIN) "pairing window open: the PIN is on this screen" else "pairing window open: the code is on this screen")
            }
            is WfssEvent.WindowClosed -> {
                window = null
                if (e.failedAttempts > 0) say("pairing window closed: ${e.failedAttempts} attempts ended without a pair")
            }
            is WfssEvent.Beacon -> {
                val b = e.beacon
                beacons = (beacons.filterNot { it.nonce.contentEquals(b.nonce) } + b).takeLast(8)
            }
            // WFAS v3: only a PIN has six digits to compare. With a code (typed or
            // scanned) the code itself is the proof: the window side is not even
            // given the digits, so nothing is shown to compare here either.
            is WfssEvent.PairCode -> clientPairing = if (clientPairing?.pin == false) {
                ClientPairing(false, clientPairing?.guest ?: false, "working")
            } else {
                ClientPairing(true, clientPairing?.guest ?: false, "compare", e.code)
            }
            is WfssEvent.Paired -> {
                say("paired with ${e.name.ifEmpty { "(no name)" }}" + if (e.guest) " (guest, for one session)" else "")
                val asked = clientPairing
                clientPairing = null
                beacons = emptyList()
                host?.beacons(false)
                if (e.guest && asked?.guest == true) onGuestPaired?.let { go -> main.post { go(e.pair) } }
            }
            is WfssEvent.PairFailed -> {
                val why = Wfss.pairFailedText(e.status)
                say("pairing failed: $why")
                clientPairing = ClientPairing(clientPairing?.pin ?: false, false, "failed", null, why)
                if (e.race) {
                    say(
                        "WARNING: another device may have been paired in place of this one. " +
                            "Look at the paired devices and remove any you do not know."
                    )
                }
            }
            is WfssEvent.Question -> {
                if (e.kind == Wfss.Q_CONTROL) {
                    // This device never offers control (section 30: the Android
                    // app as T grants no commands): a question of control is a no.
                    host?.controlNo()
                } else {
                    question = Asked(e)
                }
            }
            is WfssEvent.QuestionHide -> if (question?.q?.id == e.id) question = null
            is WfssEvent.Viewers -> viewers = e.viewers
            is WfssEvent.Alarm -> say(
                "ALARM on ${nameOf(e.pair)}: its keys completed a session elsewhere (a copy of one of the two devices), " +
                    "or the archive of one of them went back in time. Nothing more is opened with it: pair again."
            )
            is WfssEvent.Notice -> say(
                when (e.code) {
                    Wfss.N_DISK -> "the storage does not write: ${e.text}"
                    Wfss.N_PROPOSE_LOWER -> "${nameOf(e.value)} was refused several times: consider setting its ${e.text} permission to never (Paired devices)"
                    Wfss.N_WRONG_CODE -> "wrong code: three wrong codes count as a no"
                    else -> e.text
                }
            )
            is WfssEvent.Sharing -> listening = if (e.on) e.listeners else 0
            is WfssEvent.Pause -> paused = paused + (e.pair to (System.currentTimeMillis() + e.forMs))
            is WfssEvent.ForgetAsked -> forgetAsked = e.pair
            is WfssEvent.Fatal -> {
                error = e.text
                say("WFSS stopped: ${e.text}")
            }
            WfssEvent.Gone -> ready = false
            else -> Unit
        }
    }

    /** Drops what is out of date: pauses that ended, a window past its time. */
    fun tick() {
        val now = System.currentTimeMillis()
        var moved = false
        if (paused.values.any { it <= now }) {
            paused = paused.filterValues { it > now }
            moved = true
        }
        window?.let {
            if (now >= it.closesAt) {
                window = null
                moved = true
            }
        }
        if (moved) changed()
    }

    // ------------------------------------------------------------------ T

    fun openPairing(pin: Boolean) {
        val h = host ?: return say("pairing needs WFSS: ${error ?: "not ready"}")
        h.openWindow(pin)
    }

    fun closePairing() {
        host?.closeWindow()
        window = null
        changed()
    }

    /** The answer to the question on the screen, and to that one only. */
    fun answer(asked: Asked, yes: Boolean) {
        if (question !== asked) return
        if (yes && !asked.readable) return
        question = null
        host?.answer(asked.q.id, yes)
        changed()
    }

    /** A no from the notification: only for the question with this id. */
    fun refuse(id: Long) {
        val asked = question ?: return
        if (asked.q.id != id) return
        question = null
        host?.answer(id, false)
        changed()
    }

    fun kick(viewer: WfssViewer) {
        host?.kick(viewer.id)
        say("${viewer.name.ifEmpty { "a viewer" }} removed from the viewers")
    }

    fun stopAll() {
        host?.stopAll()
    }

    fun reaccept(pair: Int) {
        host?.reaccept(pair)
        paused = paused - pair
        changed()
    }

    // ------------------------------------------------------------------ R

    fun startBeacons() {
        beacons = emptyList()
        host?.beacons(true)
        changed()
    }

    fun stopBeacons() {
        host?.beacons(false)
    }

    fun pairWithPin(beacon: WfssBeacon, pin: String, guest: Boolean) {
        val h = host ?: return
        if (h.pairWithPin(pin, beacon, guest)) {
            clientPairing = ClientPairing(true, guest, "working")
            say("pairing with ${beacon.name.ifEmpty { "(no name)" }} at ${beacon.address}")
        }
    }

    fun pairWithCode(code: String, guest: Boolean) {
        val h = host ?: return
        h.pairWithCode(code.trim(), guest)
        clientPairing = ClientPairing(false, guest, "waiting")
        say("pairing with a code: waiting for the window of the other device")
    }

    fun confirmPairCode(same: Boolean) {
        host?.confirmPairCode(same)
        clientPairing = clientPairing?.let { ClientPairing(it.pin, it.guest, if (same) "working" else "failed", it.code, if (same) null else Wfss.pairFailedText(9)) }
        changed()
    }

    fun cancelClientPairing() {
        host?.cancelPairing()
        host?.beacons(false)
        clientPairing = null
        beacons = emptyList()
        changed()
    }

    // -------------------------------------------------------------- pairs

    fun rename(pair: WfssPair, name: String) {
        host?.rename(pair.id, cleanName(name))
    }

    fun remove(pair: WfssPair) {
        host?.remove(pair.id)
        say("removed: ${pair.name.ifEmpty { pair.code }}")
    }

    fun answerForget(pair: Int, remove: Boolean) {
        forgetAsked = null
        if (remove) host?.remove(pair) else host?.keepPair(pair)
        changed()
    }

    /** Screen 0 never, 1 ask, 2 always. Control is always never: this device grants none. */
    fun setScreenPermission(pair: WfssPair, screen: Int) {
        host?.permission(pair.id, screen.coerceIn(0, 2), 0, 0, false)
    }

    // ------------------------------------------------------------ storage

    /** The files of WFSS, for the privacy page: path, what it holds, present. */
    fun storedFiles(context: Context): List<Triple<String, String, Boolean>> {
        val dir = ArchiveKey.dir(context)
        return listOf(
            Triple(
                File(dir, "archive").path,
                "the archive of WFSS: the pairs (their keys, chains, permissions and the names you gave them) and its settings, encrypted",
                File(dir, "archive").isFile
            ),
            Triple(File(dir, "archive.key").path, "the key of the archive, wrapped by ${ArchiveKey.where()}", File(dir, "archive.key").isFile),
            Triple(File(dir, "archive.lock").path, "the lock that keeps a second copy of WFSS from opening the archive", File(dir, "archive.lock").isFile),
            File(context.applicationInfo.dataDir, "shared_prefs/wss.xml").let { prefs ->
                Triple(
                    prefs.path,
                    "the settings of this app; for One each, per paired PC, the largest row of screens seen and where you chose the whole picture (numbers only, no names)",
                    prefs.isFile
                )
            }
        )
    }

    /** Erases every pair and the key of the archive. Every device will have to pair again. */
    @Synchronized
    fun eraseEverything(context: Context): Boolean {
        val c = context.applicationContext
        stopHost()
        val dir = ArchiveKey.dir(c)
        var clean = true
        val archive = File(dir, "archive")
        if (archive.exists()) {
            runCatching { ArchiveKey.overwrite(archive) }
            if (!archive.delete()) clean = false
        }
        ArchiveKey.forget(c)
        if (File(dir, "archive.key").exists()) clean = false
        pairs = emptyList()
        error = null
        start(c)
        return clean
    }

    private fun stopHost() {
        val h = host ?: return
        host = null
        runCatching { h.stop() }
        ready = false
        window = null
        question = null
        viewers = emptyList()
        beacons = emptyList()
        clientPairing = null
        linksSent = null
        changed()
    }
}
