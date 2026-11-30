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

import org.bouncycastle.crypto.agreement.X25519Agreement
import org.bouncycastle.crypto.params.X25519PrivateKeyParameters
import org.bouncycastle.crypto.params.X25519PublicKeyParameters
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.net.Socket
import java.security.SecureRandom
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit

private const val HELLO_PAIRED = 0x20
private const val HELLO_REPLY = 0x21
private const val HELLO_DECLINE = 0x22
private const val HELLO_WATCH = 0x23
private const val HELLO_WATCH_REPLY = 0x24
private const val HELLO_WATCH_REVEAL = 0x25

private const val WATCH_OK = 0
private const val WATCH_REFUSED = 1

private const val MODE_REFUSED = 2

private const val OPEN_TIMEOUT_MS = 120_000
private const val FIRST_MESSAGE_TIMEOUT_MS = 5_000

private const val WATCH_NONCE_SIZE = 16
private const val WATCH_NAME_LIMIT = 64
private val WATCH_COMMIT_LABEL = "wfss1 watch commit".toByteArray(Charsets.UTF_8)

/**
 * Closes a socket when an opening takes longer than machines need. Read
 * timeouts alone do not bound it: a peer can keep every single read alive
 * for days by sending one byte at a time, and hold a place others need.
 * Waiting for a person stops the clock.
 */
class WfssDeadline(private val socket: Socket) {

    private var pending: ScheduledFuture<*>? = null
    private var round = 0
    private var over = false

    @Volatile
    var expired = false
        private set

    /** True while the opening waits for a person: it is never cut short then (see WfssOpenings). */
    @Volatile
    var waitingForPerson = false
        private set

    /** A budget for a part where only machines answer. */
    @Synchronized
    fun arm(milliseconds: Long) = schedule(milliseconds, person = false)

    /** A budget for a part where people answer (comparing a code). */
    @Synchronized
    fun armForPeople(milliseconds: Long) = schedule(milliseconds, person = true)

    private fun schedule(milliseconds: Long, person: Boolean) {
        if (over) return
        pending?.cancel(false)
        waitingForPerson = person
        val mine = ++round
        pending = TIMER.schedule({ fire(mine) }, milliseconds, TimeUnit.MILLISECONDS)
    }

    /** No clock while a person is asked something. */
    @Synchronized
    fun pause() {
        round++
        waitingForPerson = true
        pending?.cancel(false)
        pending = null
    }

    @Synchronized
    fun finish() {
        over = true
        waitingForPerson = false
        round++
        pending?.cancel(false)
        pending = null
    }

    private fun fire(mine: Int) {
        synchronized(this) {
            if (over || mine != round) return
            expired = true
            over = true
        }
        runCatching { socket.close() }
    }

    private companion object {
        val TIMER = ScheduledThreadPoolExecutor(1) { task ->
            Thread(task, "wfss-deadline").also { it.isDaemon = true }
        }.also { it.removeOnCancelPolicy = true }
    }
}

/**
 * Who may be in the middle of an opening at once, on the transmitter.
 *
 * Every place is a thread and a socket held before anything was proved, so
 * there are a few of them, at most two per address, and each one is bounded
 * by a WfssDeadline from the very first byte. When every place is taken,
 * the oldest opening that has had its fair time and is only waiting for a
 * machine gives its place to the new one: a device on the network that
 * keeps connections open without finishing them cannot hold the door shut,
 * it has to keep opening new ones faster than honest devices finish theirs.
 * An opening that waits for a person is never cut short.
 *
 * Nothing is remembered once an opening is over; addresses are kept only
 * while their opening runs.
 */
class WfssOpenings(
    private val maxTotal: Int = MAX_TOTAL,
    private val maxPerAddress: Int = MAX_PER_ADDRESS,
    private val fairMillis: Long = FAIR_MS
) {

    /** One opening. done() must be called when it is over, whatever happened. */
    inner class Ticket internal constructor(val address: String, private val socket: Socket) {

        /** The deadline of this opening, armed from the start; pass it to WfssAccept.accept. */
        val clock = WfssDeadline(socket)

        internal val since = System.nanoTime()
        internal var closed = false

        @Volatile
        private var person = false

        @Volatile
        private var proved = false

        /** While the caller asks a person something after the handshake (watching without pairing). */
        fun waitingForPerson(on: Boolean) {
            person = on
        }

        /** The handshake is over: what follows is the caller's, bounded by its own rules, and never cut here. */
        fun handshakeDone() {
            proved = true
        }

        internal val evictable: Boolean get() = !proved && !person && !clock.waitingForPerson

        internal fun cut() {
            clock.finish()
            runCatching { socket.close() }
        }

        fun done() = release(this)
    }

    private val live = ArrayList<Ticket>()
    private val byAddress = HashMap<String, Int>()

    /** A place for an opening of this socket, or null when there is none: the caller closes it then. */
    @Synchronized
    fun admit(address: String, socket: Socket): Ticket? {
        if ((byAddress[address] ?: 0) >= maxPerAddress) return null
        if (live.size >= maxTotal) {
            val now = System.nanoTime()
            val fair = fairMillis * 1_000_000L
            val victim = live
                .filter { it.evictable && now - it.since >= fair }
                .minByOrNull { it.since }
                ?: return null
            drop(victim)
            victim.cut()
        }
        val ticket = Ticket(address, socket)
        ticket.clock.arm(FIRST_BUDGET_MS)
        live += ticket
        byAddress[address] = (byAddress[address] ?: 0) + 1
        return ticket
    }

    /** How many openings run now (for the checks). */
    @Synchronized
    fun running(): Int = live.size

    @Synchronized
    private fun release(ticket: Ticket) {
        if (ticket.closed) return
        drop(ticket)
        ticket.clock.finish()
    }

    private fun drop(ticket: Ticket) {
        if (ticket.closed) return
        ticket.closed = true
        live.remove(ticket)
        val left = (byAddress[ticket.address] ?: 1) - 1
        if (left <= 0) byAddress.remove(ticket.address) else byAddress[ticket.address] = left
    }

    companion object {
        const val MAX_TOTAL = 16
        const val MAX_PER_ADDRESS = 2

        /** An honest opening on a local network takes well under a second; this is its fair time. */
        const val FAIR_MS = 3_000L

        /** From the first byte to the handshake (the preamble), before WfssAccept takes over. */
        const val FIRST_BUDGET_MS = 10_000L
    }
}

/**
 * An open control channel. "verified" says whether the other side proved an
 * identity this device has paired with: only then may input travel on it.
 */
class WfssLink(
    val channel: SecureChannel,
    val exporter: ByteArray,
    val verified: Boolean,
    val paired: Boolean,
    val peerName: String,
    val peerKey: ByteArray?,
    val sas: String
) {
    fun wipe() {
        WssCrypto.wipe(exporter)
        channel.wipe()
    }
}

/**
 * The eight bytes that open a control connection: magic, version, reserved.
 * The transmitter writes first, the receiver answers with its own.
 */
object WfssPreamble {

    fun send(out: OutputStream, version: Int = Wfss.VERSION) {
        val b = ByteArray(8)
        Bytes.put32(b, 0, Wfss.MAGIC.toLong() and 0xFFFFFFFFL)
        Bytes.put16(b, 4, version)
        Bytes.put16(b, 6, 0)
        out.write(b)
        out.flush()
    }

    /** Returns the version to speak: the lower of the two. */
    fun receive(input: InputStream, fromTransmitter: Boolean): Int {
        val b = ByteArray(8)
        var got = 0
        while (got < 4) {
            val n = try {
                input.read(b, got, 4 - got)
            } catch (e: java.net.SocketTimeoutException) {
                throw WssProtocolException("the other side did not say hello in time")
            } catch (e: java.io.IOException) {
                throw WssProtocolException("network error during the greeting: ${e.message}")
            }
            if (n < 0) {
                throw WssProtocolException(
                    if (fromTransmitter) "the transmitter closed before saying hello"
                    else "the receiver hung up after the greeting: it probably speaks the old protocol, update it"
                )
            }
            got += n
        }

        val magic = Bytes.u32(b, 0).toInt()
        if (magic == Wfss.LEGACY_MAGIC) {
            throw WssProtocolException(
                if (fromTransmitter) "the transmitter speaks the old stream format: update it to a version with WFSS v1"
                else "the receiver speaks the old stream format: update it to a version with WFSS v1"
            )
        }
        if (magic != Wfss.MAGIC) {
            throw WssProtocolException("this is not a WiFi Screen Streaming peer (0x${Integer.toHexString(magic)})")
        }

        while (got < 8) {
            val n = try {
                input.read(b, got, 8 - got)
            } catch (e: java.io.IOException) {
                throw WssProtocolException("network error during the greeting: ${e.message}")
            }
            if (n < 0) throw WssProtocolException("truncated greeting")
            got += n
        }

        val theirs = Bytes.u16(b, 4)
        if (theirs < 1) throw WssProtocolException("unsupported protocol version $theirs")
        return minOf(theirs, Wfss.VERSION)
    }
}

private class WatchKey {

    private val secret = X25519PrivateKeyParameters(SecureRandom())
    val publicKey: ByteArray = secret.generatePublicKey().encoded

    fun agree(peer: ByteArray): ByteArray {
        if (peer.size != 32) throw WssProtocolException("ephemeral key of wrong size")
        val shared = ByteArray(32)
        val agreement = X25519Agreement()
        agreement.init(secret)
        try {
            agreement.calculateAgreement(X25519PublicKeyParameters(peer, 0), shared, 0)
        } catch (e: Exception) {
            throw WssProtocolException("X25519 exchange refused: ${e.message}")
        }
        if (WssCrypto.isAllZero(shared)) throw WssProtocolException("small order point in the X25519 exchange")
        return shared
    }
}

/*
 * Watching without pairing, three messages:
 *
 *   receiver     0x23 | version | 0      | commitment (32)
 *   transmitter  0x24 | version | status | key (32) | name length u16 | name
 *   receiver     0x25 | version | key (32) | nonce (16) | name length u16 | name
 *
 * The commitment is SHA-256 over a label and the whole third message. The
 * receiver is bound to its key before it sees the transmitter's, and the
 * transmitter sends its key before it sees the receiver's: neither side,
 * and nobody sitting between them, can pick a key after the fact to steer
 * the six digit number the two people compare. Every message has an exact
 * length for the same reason.
 */
private fun nameBytes(name: String): ByteArray {
    var text = WssText.clean(name, WATCH_NAME_LIMIT)
    var bytes = text.toByteArray(Charsets.UTF_8)
    while (bytes.size > 255 && text.isNotEmpty()) {
        text = text.dropLast(1)
        bytes = text.toByteArray(Charsets.UTF_8)
    }
    return bytes
}

private fun watchHello(commitment: ByteArray): ByteArray {
    val out = ByteArrayOutputStream()
    out.write(HELLO_WATCH)
    out.write(Wfss.VERSION)
    out.write(0)
    out.write(commitment)
    return out.toByteArray()
}

private fun watchReply(status: Int, key: ByteArray, name: String): ByteArray {
    val text = nameBytes(name)
    val out = ByteArrayOutputStream()
    out.write(HELLO_WATCH_REPLY)
    out.write(Wfss.VERSION)
    out.write(status)
    out.write(key)
    out.write(text.size ushr 8)
    out.write(text.size)
    out.write(text)
    return out.toByteArray()
}

private fun watchReveal(key: ByteArray, nonce: ByteArray, name: String): ByteArray {
    val text = nameBytes(name)
    val out = ByteArrayOutputStream()
    out.write(HELLO_WATCH_REVEAL)
    out.write(Wfss.VERSION)
    out.write(key)
    out.write(nonce)
    out.write(text.size ushr 8)
    out.write(text.size)
    out.write(text)
    return out.toByteArray()
}

private fun watchCommitment(reveal: ByteArray): ByteArray = WssCrypto.sha256(WATCH_COMMIT_LABEL, reveal)

private class WatchFields(val status: Int, val key: ByteArray, val name: String)

private fun checkHead(message: ByteArray, expected: Int, least: Int) {
    if (message.size < least) throw WssProtocolException("truncated key exchange message")
    if ((message[0].toInt() and 0xFF) != expected) throw WssProtocolException("unexpected message in the key exchange")
    if ((message[1].toInt() and 0xFF) != Wfss.VERSION) throw WssProtocolException("unsupported protocol version")
}

private fun readName(message: ByteArray, at: Int): String {
    val size = Bytes.u16(message, at)
    if (size > 255 || at + 2 + size != message.size) throw WssProtocolException("malformed name in the key exchange")
    return WssText.clean(String(message, at + 2, size, Charsets.UTF_8), WATCH_NAME_LIMIT)
}

private fun readWatchHello(message: ByteArray): ByteArray {
    checkHead(message, HELLO_WATCH, 3 + 32)
    if (message.size != 3 + 32) throw WssProtocolException("malformed opening of the key exchange")
    return message.copyOfRange(3, 35)
}

private fun readWatchReply(message: ByteArray): WatchFields {
    checkHead(message, HELLO_WATCH_REPLY, 3 + 32 + 2)
    return WatchFields(message[2].toInt() and 0xFF, message.copyOfRange(3, 35), readName(message, 35))
}

private fun readWatchReveal(message: ByteArray): WatchFields {
    checkHead(message, HELLO_WATCH_REVEAL, 2 + 32 + WATCH_NONCE_SIZE + 2)
    return WatchFields(WATCH_OK, message.copyOfRange(2, 34), readName(message, 34 + WATCH_NONCE_SIZE))
}

private inline fun <T> guarded(socket: Socket, body: () -> T): T {
    runCatching { socket.soTimeout = OPEN_TIMEOUT_MS }
    try {
        val result = body()
        runCatching { socket.soTimeout = 0 }
        return result
    } catch (e: Throwable) {
        runCatching { socket.close() }
        throw e
    }
}

/**
 * Transmitter side: answers whichever opening the receiver chose.
 *
 * A paired receiver runs the existing handshake, untouched, and both sides
 * know who they are talking to. A receiver that only wants to watch runs an
 * ephemeral key exchange instead: the channel is encrypted just the same,
 * but nobody proved anything, and the session is marked unverified.
 */
object WfssAccept {

    class Trust(val identity: WssIdentity, val devices: WssDevices)

    fun accept(
        socket: Socket,
        input: BufferedInputStream,
        trust: Trust?,
        pairing: PairingWindow?,
        name: String,
        allowUnverified: Boolean,
        onSas: (String) -> Unit = {},
        approve: (DeviceRequest) -> Boolean = { false },
        deadline: WfssDeadline? = null
    ): WfssLink = guarded(socket) {
        // The whole opening has a deadline, whatever the single reads do.
        // It only stops while a person is being asked something. The caller
        // may give the one it armed at the first byte (WfssOpenings).
        val clock = deadline ?: WfssDeadline(socket)
        clock.arm(MACHINE_MS)
        try {
            answer(socket, input, trust, pairing, name, allowUnverified, onSas, approve, clock)
        } catch (e: Exception) {
            if (clock.expired) throw WssProtocolException("the opening took too long and was dropped")
            throw e
        } finally {
            clock.finish()
        }
    }

    private fun answer(
        socket: Socket,
        input: BufferedInputStream,
        trust: Trust?,
        pairing: PairingWindow?,
        name: String,
        allowUnverified: Boolean,
        onSas: (String) -> Unit,
        approve: (DeviceRequest) -> Boolean,
        clock: WfssDeadline
    ): WfssLink {
        runCatching { socket.soTimeout = FIRST_MESSAGE_TIMEOUT_MS }
        input.mark(16)
        val head = ByteArray(5)
        var got = 0
        while (got < 5) {
            val n = try {
                input.read(head, got, 5 - got)
            } catch (e: java.net.SocketTimeoutException) {
                throw WssProtocolException("the receiver did not start the handshake in time")
            }
            if (n < 0) throw WssProtocolException("connection closed before the handshake")
            got += n
        }
        input.reset()
        runCatching { socket.soTimeout = OPEN_TIMEOUT_MS }

        return when (head[4].toInt() and 0xFF) {
            HELLO_PAIRED -> {
                if (trust == null) {
                    val io = PlainStream(input, socket.getOutputStream())
                    io.receive()
                    val refusal = ByteArrayOutputStream()
                    refusal.write(HELLO_REPLY)
                    refusal.write(Wfss.VERSION)
                    refusal.write(MODE_REFUSED)
                    refusal.write(ByteArray(64))
                    io.send(refusal.toByteArray())
                    throw WssProtocolException("a paired session was asked for, but pairing is not set up on this side")
                }
                val session = WssHandshake.serve(
                    socket, trust.identity, trust.devices, pairing, name,
                    onSas = { sas ->
                        // Only a device that knew the PIN gets here. From now
                        // on people compare numbers: that takes their time.
                        clock.armForPeople(PEOPLE_MS)
                        onSas(sas)
                    },
                    onHandshakeDone = {},
                    stream = input,
                    approve = { request ->
                        clock.pause()
                        try {
                            approve(request)
                        } finally {
                            clock.arm(MACHINE_MS)
                        }
                    }
                ) ?: throw WssProtocolException("the receiver declined the handshake")
                WfssLink(
                    channel = session.channel,
                    exporter = session.exporter,
                    verified = true,
                    paired = session.paired,
                    peerName = session.peerName,
                    peerKey = session.peerPublicKey,
                    sas = session.sas
                )
            }

            HELLO_WATCH -> {
                val output = socket.getOutputStream()
                val io = PlainStream(input, output)
                val commitment = readWatchHello(io.receive())

                if (!allowUnverified) {
                    // No name in a refusal: a stranger learns nothing about this device.
                    io.send(watchReply(WATCH_REFUSED, ByteArray(32), ""))
                    throw WssProtocolException("an unpaired device asked to watch, but that is not allowed right now")
                }

                val mine = WatchKey()
                io.send(watchReply(WATCH_OK, mine.publicKey, name))

                val revealed = io.receive()
                val hello = readWatchReveal(revealed)
                if (!WssCrypto.constantTimeEquals(watchCommitment(revealed), commitment)) {
                    throw WssProtocolException("the other device did not keep to its commitment: someone may be in the middle")
                }

                val shared = mine.agree(hello.key)
                val keys = SessionKeys.derive(shared, io.snapshot())
                WssCrypto.wipe(shared)

                WfssLink(
                    channel = SecureChannel(
                        input, output,
                        keys.serverToClientKey, keys.serverToClientPrefix,
                        keys.clientToServerKey, keys.clientToServerPrefix
                    ),
                    exporter = keys.exporter,
                    verified = false,
                    paired = false,
                    peerName = hello.name.ifBlank { "device" },
                    peerKey = null,
                    sas = keys.sas
                )
            }

            HELLO_DECLINE ->
                throw WssProtocolException("the receiver declined every handshake: this version needs an encrypted channel")

            else -> throw WssProtocolException("unknown handshake opening 0x${Integer.toHexString(head[4].toInt() and 0xFF)}")
        }
    }

    /**
     * Time for the parts of an opening where only machines answer. A
     * handshake on a local network takes well under a second, even over a
     * Wi-Fi that sleeps; ten seconds leave a wide margin and keep a place
     * taken for little time by a device that never finishes.
     */
    private const val MACHINE_MS = 10_000L

    /** Time for two people to compare a number once the PIN has been proved. */
    private const val PEOPLE_MS = 200_000L
}

/**
 * Receiver side of the two openings.
 */
object WfssConnect {

    /**
     * The existing handshake. With a PIN it pairs; without one it opens a
     * session and accepts the transmitter only when "trusted" recognises
     * the identity key it proves. Gives a verified link.
     */
    fun paired(
        socket: Socket,
        input: InputStream,
        identity: WssIdentity,
        trustedKey: ByteArray?,
        pin: String?,
        name: String,
        trusted: ((ByteArray) -> Boolean)? = null,
        confirmSas: (String) -> Boolean
    ): WfssLink {
        val session = WssHandshake.connect(socket, identity, trustedKey, pin, name, input, trusted, confirmSas)
        return WfssLink(
            channel = session.channel,
            exporter = session.exporter,
            verified = true,
            paired = session.paired,
            peerName = session.peerName,
            peerKey = session.peerPublicKey,
            sas = session.sas
        )
    }

    /** Watching only: encrypted against eavesdroppers, but the transmitter is not verified. */
    fun watch(socket: Socket, input: InputStream, name: String): WfssLink = guarded(socket) {
        val output = socket.getOutputStream()
        val io = PlainStream(input, output)
        val mine = WatchKey()

        val reveal = watchReveal(mine.publicKey, WssCrypto.randomBytes(WATCH_NONCE_SIZE), name)
        io.send(watchHello(watchCommitment(reveal)))

        val reply = readWatchReply(io.receive())
        if (reply.status != WATCH_OK) {
            throw WssProtocolException("the transmitter does not let unpaired devices watch right now: pair with it first")
        }
        io.send(reveal)

        val shared = mine.agree(reply.key)
        val keys = SessionKeys.derive(shared, io.snapshot())
        WssCrypto.wipe(shared)

        WfssLink(
            channel = SecureChannel(
                input, output,
                keys.clientToServerKey, keys.clientToServerPrefix,
                keys.serverToClientKey, keys.serverToClientPrefix
            ),
            exporter = keys.exporter,
            verified = false,
            paired = false,
            peerName = reply.name.ifBlank { "transmitter" },
            peerKey = null,
            sas = keys.sas
        )
    }
}

