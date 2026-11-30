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

import org.bouncycastle.crypto.digests.SHA256Digest
import org.bouncycastle.crypto.generators.HKDFBytesGenerator
import org.bouncycastle.crypto.modes.ChaCha20Poly1305
import org.bouncycastle.crypto.params.HKDFParameters
import org.bouncycastle.crypto.params.KeyParameter
import org.bouncycastle.crypto.params.ParametersWithIV
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.EOFException
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.security.SecureRandom

open class WssProtocolException(message: String) : Exception(message)

/**
 * The device that answered is not the one this side expected, or does not
 * know this side. A receiver stops on it and lets the person decide, like
 * SSH with a changed host key: it never turns into an unverified session
 * by itself. presentedKey is the identity the other side proved it holds
 * nothing about yet (it only sent it), for the person to compare.
 */
class WssRefusal(val kind: Kind, message: String, val presentedKey: ByteArray?) : WssProtocolException(message) {
    enum class Kind {
        /** A specific key was expected and another one answered. */
        KEY_CHANGED,

        /** None of the paired keys answered: a device this side never paired with. */
        UNKNOWN_KEY,

        /** A paired key answered, but that device no longer knows this one. */
        FORGOTTEN,

        /** A paired key answered and asks for a new pairing it has no reason to need. */
        ASKS_TO_PAIR
    }
}

object WssCrypto {

    const val LABEL = "WSS-INPUT-v1"

    const val KEY_SIZE = 32
    const val NONCE_SIZE = 12
    const val PREFIX_SIZE = 4
    const val TAG_SIZE = 16
    const val MAX_PLAINTEXT = 65536
    const val MAX_FRAME = MAX_PLAINTEXT + TAG_SIZE
    const val MIN_FRAME = TAG_SIZE + 1
    const val MAX_COUNTER = 1L shl 48

    private val random = SecureRandom()

    fun randomBytes(size: Int): ByteArray = ByteArray(size).also { random.nextBytes(it) }

    fun randomDigits(count: Int): String {
        val out = StringBuilder(count)
        repeat(count) { out.append(random.nextInt(10)) }
        return out.toString()
    }

    fun sha256(vararg parts: ByteArray): ByteArray {
        val digest = MessageDigest.getInstance("SHA-256")
        parts.forEach { digest.update(it) }
        return digest.digest()
    }

    fun hkdfRaw(ikm: ByteArray, salt: ByteArray, info: ByteArray, length: Int): ByteArray {
        val generator = HKDFBytesGenerator(SHA256Digest())
        generator.init(HKDFParameters(ikm, salt, info))
        val out = ByteArray(length)
        generator.generateBytes(out, 0, length)
        return out
    }

    fun hkdf(ikm: ByteArray, salt: ByteArray, info: String, length: Int): ByteArray =
        hkdfRaw(ikm, salt, info.toByteArray(Charsets.UTF_8), length)

    fun constantTimeEquals(a: ByteArray, b: ByteArray): Boolean {
        if (a.size != b.size) return false
        var diff = 0
        for (i in a.indices) diff = diff or (a[i].toInt() xor b[i].toInt())
        return diff == 0
    }

    fun wipe(secret: ByteArray) = secret.fill(0)

    fun isAllZero(value: ByteArray): Boolean {
        var acc = 0
        for (b in value) acc = acc or b.toInt()
        return acc == 0
    }
}

/**
 * Text that came from another device, made safe to show and to store: no
 * control characters, no line breaks, no invisible or direction-changing
 * characters that could make a dialog or a log line say something else.
 */
object WssText {

    fun clean(text: String?, limit: Int = 64): String {
        if (text.isNullOrEmpty()) return ""
        val out = StringBuilder()
        var i = 0
        while (i < text.length && out.length < limit) {
            val point = text.codePointAt(i)
            i += Character.charCount(point)
            if (shown(point)) out.appendCodePoint(point)
        }
        return out.toString().trim()
    }

    private fun shown(point: Int): Boolean {
        if (point < 0x20 || point in 0x7F..0x9F) return false
        return when (Character.getType(point)) {
            Character.CONTROL.toInt(),
            Character.FORMAT.toInt(),
            Character.SURROGATE.toInt(),
            Character.PRIVATE_USE.toInt(),
            Character.UNASSIGNED.toInt(),
            Character.LINE_SEPARATOR.toInt(),
            Character.PARAGRAPH_SEPARATOR.toInt() -> false
            else -> true
        }
    }
}

class Transcript {

    private val digest = MessageDigest.getInstance("SHA-256")

    init {
        digest.update(WssCrypto.LABEL.toByteArray(Charsets.UTF_8))
    }

    fun add(message: ByteArray): Transcript {
        val header = ByteArray(4)
        header[0] = ((message.size ushr 24) and 0xFF).toByte()
        header[1] = ((message.size ushr 16) and 0xFF).toByte()
        header[2] = ((message.size ushr 8) and 0xFF).toByte()
        header[3] = (message.size and 0xFF).toByte()
        digest.update(header)
        digest.update(message)
        return this
    }

    fun snapshot(): ByteArray = (digest.clone() as MessageDigest).digest()
}

class SessionKeys(
    val clientToServerKey: ByteArray,
    val clientToServerPrefix: ByteArray,
    val serverToClientKey: ByteArray,
    val serverToClientPrefix: ByteArray,
    val sas: String,
    val exporter: ByteArray = ByteArray(0)
) {

    fun wipe() {
        WssCrypto.wipe(clientToServerKey)
        WssCrypto.wipe(serverToClientKey)
        WssCrypto.wipe(exporter)
    }

    companion object {

        fun derive(sharedSecret: ByteArray, transcript: ByteArray): SessionKeys {
            require(sharedSecret.isNotEmpty()) { "empty shared secret" }
            require(!WssCrypto.isAllZero(sharedSecret)) { "degenerate shared secret" }

            val sasRaw = WssCrypto.hkdf(sharedSecret, transcript, "wss1 sas", 8)
            var value = 0L
            for (b in sasRaw) value = (value shl 8) or (b.toLong() and 0xFF)
            val digits = java.lang.Long.remainderUnsigned(value, 1_000_000L)
                .toString()
                .padStart(6, '0')

            return SessionKeys(
                clientToServerKey = WssCrypto.hkdf(sharedSecret, transcript, "wss1 c2s key", WssCrypto.KEY_SIZE),
                clientToServerPrefix = WssCrypto.hkdf(sharedSecret, transcript, "wss1 c2s nonce", WssCrypto.PREFIX_SIZE),
                serverToClientKey = WssCrypto.hkdf(sharedSecret, transcript, "wss1 s2c key", WssCrypto.KEY_SIZE),
                serverToClientPrefix = WssCrypto.hkdf(sharedSecret, transcript, "wss1 s2c nonce", WssCrypto.PREFIX_SIZE),
                sas = digits,
                exporter = WssCrypto.hkdf(sharedSecret, transcript, "wfss1 exporter", WssCrypto.KEY_SIZE)
            )
        }
    }
}

class SecureChannel(
    input: InputStream,
    output: OutputStream,
    private val sendKey: ByteArray,
    private val sendPrefix: ByteArray,
    private val receiveKey: ByteArray,
    private val receivePrefix: ByteArray
) {

    private val reader = DataInputStream(input)
    private val writer = DataOutputStream(output)

    private val sendLock = Any()
    private val receiveLock = Any()

    private var sendCounter = 0L
    private var receiveCounter = 0L

    private val keyLock = Any()
    private var wiped = false

    /**
     * Overwrites the keys this channel holds. Nothing can be sent or read
     * afterwards. Copies made inside the cipher for a message in flight are
     * out of reach and are left to the runtime.
     */
    fun wipe() {
        synchronized(keyLock) {
            wiped = true
            WssCrypto.wipe(sendKey)
            WssCrypto.wipe(receiveKey)
            WssCrypto.wipe(sendPrefix)
            WssCrypto.wipe(receivePrefix)
        }
    }

    private fun cipher(encrypt: Boolean, counter: Long): ChaCha20Poly1305 {
        val engine = ChaCha20Poly1305()
        synchronized(keyLock) {
            if (wiped) throw WssProtocolException("the channel is closed")
            if (encrypt) {
                engine.init(true, ParametersWithIV(KeyParameter(sendKey), nonce(sendPrefix, counter)))
            } else {
                engine.init(false, ParametersWithIV(KeyParameter(receiveKey), nonce(receivePrefix, counter)))
            }
        }
        return engine
    }

    private fun nonce(prefix: ByteArray, counter: Long): ByteArray {
        val out = ByteArray(WssCrypto.NONCE_SIZE)
        System.arraycopy(prefix, 0, out, 0, WssCrypto.PREFIX_SIZE)
        for (i in 0 until 8) {
            out[WssCrypto.PREFIX_SIZE + i] = ((counter ushr (56 - 8 * i)) and 0xFF).toByte()
        }
        return out
    }

    private fun aad(counter: Long, length: Int): ByteArray {
        val out = ByteArray(12)
        for (i in 0 until 8) out[i] = ((counter ushr (56 - 8 * i)) and 0xFF).toByte()
        out[8] = ((length ushr 24) and 0xFF).toByte()
        out[9] = ((length ushr 16) and 0xFF).toByte()
        out[10] = ((length ushr 8) and 0xFF).toByte()
        out[11] = (length and 0xFF).toByte()
        return out
    }

    fun send(plaintext: ByteArray) = synchronized(sendLock) {
        if (plaintext.isEmpty()) {
            throw WssProtocolException("empty message: every message has at least the type byte")
        }
        if (plaintext.size > WssCrypto.MAX_PLAINTEXT) {
            throw WssProtocolException("message too large: ${plaintext.size}")
        }
        if (sendCounter >= WssCrypto.MAX_COUNTER) {
            throw WssProtocolException("send counter exhausted")
        }

        val engine = cipher(true, sendCounter)

        val length = plaintext.size + WssCrypto.TAG_SIZE
        val header = aad(sendCounter, length)
        engine.processAADBytes(header, 0, header.size)

        val out = ByteArray(engine.getOutputSize(plaintext.size))
        var written = engine.processBytes(plaintext, 0, plaintext.size, out, 0)
        written += engine.doFinal(out, written)

        if (written != length) throw WssProtocolException("unexpected ciphertext length: $written")

        writer.writeInt(length)
        writer.write(out, 0, written)
        writer.flush()

        sendCounter++
    }

    fun receive(): ByteArray {
        val length: Int
        val frame: ByteArray
        val counter: Long

        synchronized(receiveLock) {
            if (receiveCounter >= WssCrypto.MAX_COUNTER) {
                throw WssProtocolException("receive counter exhausted")
            }
            length = try {
                reader.readInt()
            } catch (e: EOFException) {
                throw WssProtocolException("connection closed by the peer")
            }
            if (length < WssCrypto.MIN_FRAME || length > WssCrypto.MAX_FRAME) {
                throw WssProtocolException("invalid frame length: $length")
            }
            frame = ByteArray(length)
            try {
                reader.readFully(frame)
            } catch (e: EOFException) {
                throw WssProtocolException("truncated frame: expected $length byte")
            }
            counter = receiveCounter
            receiveCounter++
        }

        val engine = cipher(false, counter)

        val header = aad(counter, length)
        engine.processAADBytes(header, 0, header.size)

        val out = ByteArray(engine.getOutputSize(length))
        return try {
            var written = engine.processBytes(frame, 0, length, out, 0)
            written += engine.doFinal(out, written)
            out.copyOf(written)
        } catch (e: Exception) {
            throw WssProtocolException("authentication failed: frame tampered with, replayed or out of order")
        }
    }
}

