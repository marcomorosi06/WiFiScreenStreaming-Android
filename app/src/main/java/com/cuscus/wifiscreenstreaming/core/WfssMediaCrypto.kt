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

import org.bouncycastle.crypto.modes.ChaCha20Poly1305
import org.bouncycastle.crypto.params.AEADParameters
import org.bouncycastle.crypto.params.KeyParameter

/**
 * Keys of the media channel, one per direction, derived from the exporter
 * of the control channel and the session id:
 * HKDF-SHA256(exporter, salt = session id, info = "wfss1 media t2r key" ...).
 */
class WfssMediaKeys private constructor(
    val sendKey: ByteArray,
    val sendPrefix: ByteArray,
    val receiveKey: ByteArray,
    val receivePrefix: ByteArray
) {

    fun wipe() {
        WssCrypto.wipe(sendKey)
        WssCrypto.wipe(sendPrefix)
        WssCrypto.wipe(receiveKey)
        WssCrypto.wipe(receivePrefix)
    }

    companion object {

        fun derive(exporter: ByteArray, sessionId: Int, transmitter: Boolean): WfssMediaKeys {
            if (exporter.size != WssCrypto.KEY_SIZE || WssCrypto.isAllZero(exporter)) {
                throw WssProtocolException("no secret to derive the media keys from: the session is over")
            }
            val salt = byteArrayOf((sessionId ushr 8).toByte(), sessionId.toByte())
            val t2rKey = WssCrypto.hkdf(exporter, salt, "wfss1 media t2r key", WssCrypto.KEY_SIZE)
            val t2rPrefix = WssCrypto.hkdf(exporter, salt, "wfss1 media t2r nonce", WssCrypto.PREFIX_SIZE)
            val r2tKey = WssCrypto.hkdf(exporter, salt, "wfss1 media r2t key", WssCrypto.KEY_SIZE)
            val r2tPrefix = WssCrypto.hkdf(exporter, salt, "wfss1 media r2t nonce", WssCrypto.PREFIX_SIZE)
            return if (transmitter) {
                WfssMediaKeys(t2rKey, t2rPrefix, r2tKey, r2tPrefix)
            } else {
                WfssMediaKeys(r2tKey, r2tPrefix, t2rKey, t2rPrefix)
            }
        }
    }
}

/**
 * The authenticated cipher of the media channel: ChaCha20-Poly1305 of RFC
 * 8439 (256-bit key, 96-bit nonce, 128-bit tag), whoever computes it.
 *
 * The platform's own implementation is preferred (Conscrypt on Android,
 * native; the JDK's on the desktop): on a phone the Java one of BouncyCastle
 * took about a millisecond per datagram, which capped what could be sent
 * at a few Mbit/s. It is only used after it gave, on this device, exactly
 * the bytes BouncyCastle gives for the same key, nonce and data, and
 * refused a forged tag; otherwise BouncyCastle is used, as before. The
 * datagrams are the same either way.
 *
 * The platform cipher keeps its own copy of the session key inside the
 * provider, which this program cannot overwrite: it lives in memory only,
 * is never written anywhere, and goes with the session's cipher objects.
 */
object WfssAead {

    /** One direction's key, ready to seal or to open. Used by one thread at a time. */
    interface Cipher {
        /** Seals input with aad into out (ciphertext then tag) and returns the bytes written. */
        fun seal(nonce: ByteArray, aad: ByteArray, aadLength: Int, input: ByteArray, offset: Int, length: Int, out: ByteArray, outOffset: Int): Int

        /** Opens input (ciphertext then tag) into out, or throws when the tag does not authenticate. */
        fun open(nonce: ByteArray, aad: ByteArray, aadLength: Int, input: ByteArray, offset: Int, length: Int, out: ByteArray, outOffset: Int): Int
    }

    private class Bouncy(private val key: ByteArray) : Cipher {
        private val engine = ChaCha20Poly1305()

        override fun seal(nonce: ByteArray, aad: ByteArray, aadLength: Int, input: ByteArray, offset: Int, length: Int, out: ByteArray, outOffset: Int): Int {
            engine.init(true, AEADParameters(KeyParameter(key), Wfss.TAG_SIZE * 8, nonce))
            engine.processAADBytes(aad, 0, aadLength)
            val n = engine.processBytes(input, offset, length, out, outOffset)
            return n + engine.doFinal(out, outOffset + n)
        }

        override fun open(nonce: ByteArray, aad: ByteArray, aadLength: Int, input: ByteArray, offset: Int, length: Int, out: ByteArray, outOffset: Int): Int {
            engine.init(false, AEADParameters(KeyParameter(key), Wfss.TAG_SIZE * 8, nonce))
            engine.processAADBytes(aad, 0, aadLength)
            val n = engine.processBytes(input, offset, length, out, outOffset)
            return n + engine.doFinal(out, outOffset + n)
        }
    }

    private class Platform(private val name: String, key: ByteArray) : Cipher {
        private val cipher = javax.crypto.Cipher.getInstance(name)
        private val spec = javax.crypto.spec.SecretKeySpec(key, "ChaCha20")

        override fun seal(nonce: ByteArray, aad: ByteArray, aadLength: Int, input: ByteArray, offset: Int, length: Int, out: ByteArray, outOffset: Int): Int {
            cipher.init(javax.crypto.Cipher.ENCRYPT_MODE, spec, javax.crypto.spec.IvParameterSpec(nonce))
            cipher.updateAAD(aad, 0, aadLength)
            return cipher.doFinal(input, offset, length, out, outOffset)
        }

        // Some providers (Conscrypt) want room for the tag in the output of an
        // open as well: when out is just the size of the body, it goes through
        // here, and what passed through is overwritten at once.
        private val scratch = ByteArray(Wfss.DATAGRAM_MAX + 64)

        override fun open(nonce: ByteArray, aad: ByteArray, aadLength: Int, input: ByteArray, offset: Int, length: Int, out: ByteArray, outOffset: Int): Int {
            cipher.init(javax.crypto.Cipher.DECRYPT_MODE, spec, javax.crypto.spec.IvParameterSpec(nonce))
            cipher.updateAAD(aad, 0, aadLength)
            if (out.size - outOffset >= length || length > scratch.size) {
                return cipher.doFinal(input, offset, length, out, outOffset)
            }
            val n = cipher.doFinal(input, offset, length, scratch, 0)
            System.arraycopy(scratch, 0, out, outOffset, n)
            scratch.fill(0, 0, n)
            return n
        }
    }

    /** The JDK's name, then Conscrypt's. */
    private val PLATFORM_NAMES = listOf("ChaCha20-Poly1305", "ChaCha20/Poly1305/NoPadding")

    /** The platform cipher's name once it proved itself, or null for BouncyCastle. Decided once per run. */
    private val platform: String? by lazy { PLATFORM_NAMES.firstOrNull { agrees(it) } }

    /**
     * Same bytes as BouncyCastle on a fixed key, nonce, header and body of a
     * datagram's size, both ways, and a flipped tag bit refused. Any
     * exception (no such cipher, an old Android) counts as a no.
     */
    private fun agrees(name: String): Boolean = runCatching {
        val key = ByteArray(32) { (it * 7 + 1).toByte() }
        val nonce = ByteArray(12) { (it * 13 + 5).toByte() }
        val aad = ByteArray(Wfss.HEADER_SIZE) { (it + 0x40).toByte() }
        val body = ByteArray(1200) { (it * 31 + 3).toByte() }
        val reference = ByteArray(body.size + Wfss.TAG_SIZE)
        val theirs = ByteArray(body.size + Wfss.TAG_SIZE)
        val back = ByteArray(body.size)
        val bouncy = Bouncy(key)
        val candidate = Platform(name, key)
        val a = bouncy.seal(nonce, aad, aad.size, body, 0, body.size, reference, 0)
        val b = candidate.seal(nonce, aad, aad.size, body, 0, body.size, theirs, 0)
        if (a != reference.size || b != a || !reference.contentEquals(theirs)) return@runCatching false
        val c = candidate.open(nonce, aad, aad.size, reference, 0, reference.size, back, 0)
        if (c != body.size || !back.contentEquals(body)) return@runCatching false
        reference[reference.size - 1] = (reference[reference.size - 1].toInt() xor 1).toByte()
        val forged = runCatching { candidate.open(nonce, aad, aad.size, reference, 0, reference.size, back, 0) }
        forged.isFailure
    }.getOrDefault(false)

    /** A cipher for this key: the platform's when it proved itself, BouncyCastle's otherwise. */
    fun create(key: ByteArray): Cipher {
        val name = platform
        if (name != null) {
            val made = runCatching { Platform(name, key) }.getOrNull()
            if (made != null) return made
        }
        return Bouncy(key)
    }

    fun engineName(): String = platform?.let { "ChaCha20-Poly1305 (platform, $it)" } ?: "ChaCha20-Poly1305 (BouncyCastle)"

    fun nonce(prefix: ByteArray, number: Long, out: ByteArray) {
        System.arraycopy(prefix, 0, out, 0, 4)
        for (i in 0 until 8) out[4 + i] = (number ushr (56 - 8 * i)).toByte()
    }
}

/**
 * Seals datagrams of one direction. Every datagram, of every type, takes
 * the next packet number, which is also the counter of the nonce: a number
 * is never used twice, retransmissions included.
 */
class WfssSealer(key: ByteArray, prefix: ByteArray, private val sessionId: Int) {

    private val key = key.copyOf()
    private val prefix = prefix.copyOf()
    private val cipher = WfssAead.create(this.key)
    private val nonce = ByteArray(12)
    private var next = 0L
    private var wiped = false

    /** True once the packet numbers come close to wrapping: the session must be renegotiated. */
    val exhausted: Boolean get() = next >= LIMIT

    /**
     * Writes header and sealed body into wire and returns the length of the
     * datagram. Called from one thread at a time.
     */
    @Synchronized
    fun seal(type: Int, nowUs: Long, body: ByteArray, offset: Int, length: Int, wire: ByteArray): Int {
        if (wiped) throw WssProtocolException("the media keys were wiped: the session is over")
        if (next >= LIMIT) throw WssProtocolException("packet numbers exhausted")
        val number = next++
        wire[0] = Wfss.MEDIA_MAGIC.toByte()
        wire[1] = ((Wfss.VERSION shl 4) or (type and 0x0F)).toByte()
        Bytes.put16(wire, 2, sessionId)
        Bytes.put32(wire, 4, number)
        Bytes.put32(wire, 8, nowUs and 0xFFFFFFFFL)

        WfssAead.nonce(prefix, number, nonce)
        val total = cipher.seal(nonce, wire, Wfss.HEADER_SIZE, body, offset, length, wire, Wfss.HEADER_SIZE)
        return Wfss.HEADER_SIZE + total
    }

    @Synchronized
    fun wipe() {
        wiped = true
        WssCrypto.wipe(key)
        WssCrypto.wipe(prefix)
    }

    private companion object {
        const val LIMIT = 0xFFF00000L
    }
}

/**
 * Opens datagrams of the other direction. A datagram is only accepted when
 * it carries this session's id, its number has not been seen within the
 * last 1024, and its tag authenticates header and body. A number is only
 * marked as seen once the datagram proved genuine.
 */
class WfssOpener(key: ByteArray, prefix: ByteArray, private val sessionId: Int) {

    private val key = key.copyOf()
    private val prefix = prefix.copyOf()
    private val cipher = WfssAead.create(this.key)
    private val nonce = ByteArray(12)

    private var highest = -1L
    private val window = LongArray(WINDOW / 64)

    /** Fields of the last datagram that opened. */
    var type = 0
        private set
    var number = 0L
        private set
    var sendTime = 0L
        private set

    private var wiped = false

    /** Writes the body of the datagram into plain and returns its length, or -1 when it is not accepted. */
    @Synchronized
    fun open(datagram: ByteArray, length: Int, plain: ByteArray): Int {
        if (wiped) return -1
        if (length < Wfss.HEADER_SIZE + Wfss.TAG_SIZE || length > datagram.size) return -1
        if ((datagram[0].toInt() and 0xFF) != Wfss.MEDIA_MAGIC) return -1
        val versionType = datagram[1].toInt() and 0xFF
        if (versionType ushr 4 != Wfss.VERSION) return -1
        if (Bytes.u16(datagram, 2) != sessionId) return -1
        val n = Bytes.u32(datagram, 4)
        if (!fresh(n)) return -1
        if (length - Wfss.HEADER_SIZE - Wfss.TAG_SIZE > plain.size) return -1

        WfssAead.nonce(prefix, n, nonce)
        val out: Int
        try {
            out = cipher.open(nonce, datagram, Wfss.HEADER_SIZE, datagram, Wfss.HEADER_SIZE, length - Wfss.HEADER_SIZE, plain, 0)
        } catch (e: Exception) {
            return -1
        }

        mark(n)
        type = versionType and 0x0F
        number = n
        sendTime = Bytes.u32(datagram, 8)
        return out
    }

    private fun fresh(n: Long): Boolean {
        if (highest < 0 || n > highest) return true
        if (highest - n >= WINDOW) return false
        val bit = (n % WINDOW).toInt()
        return window[bit ushr 6] and (1L shl (bit and 63)) == 0L
    }

    private fun mark(n: Long) {
        if (highest < 0 || n > highest) {
            val from = if (highest < 0) n else highest + 1
            if (n - from >= WINDOW) {
                window.fill(0)
            } else {
                var i = from
                while (i <= n) {
                    val bit = (i % WINDOW).toInt()
                    window[bit ushr 6] = window[bit ushr 6] and (1L shl (bit and 63)).inv()
                    i++
                }
            }
            highest = n
        }
        val bit = (n % WINDOW).toInt()
        window[bit ushr 6] = window[bit ushr 6] or (1L shl (bit and 63))
    }

    @Synchronized
    fun wipe() {
        wiped = true
        WssCrypto.wipe(key)
        WssCrypto.wipe(prefix)
    }

    private companion object {
        const val WINDOW = 1024
    }
}
