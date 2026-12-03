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
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.DisplayMetrics
import android.view.Display
import com.cuscus.wifiscreenstreaming.core.Wfss
import com.cuscus.wifiscreenstreaming.core.WfssAudioCapture
import com.cuscus.wifiscreenstreaming.core.WfssEvent
import com.cuscus.wifiscreenstreaming.core.WfssFrameSink
import com.cuscus.wifiscreenstreaming.core.WfssHost
import com.cuscus.wifiscreenstreaming.core.WfssLog
import com.cuscus.wifiscreenstreaming.core.PcmFramer
import com.cuscus.wifiscreenstreaming.media.AndroidCodecs
import com.cuscus.wifiscreenstreaming.media.AnnexB
import com.cuscus.wifiscreenstreaming.media.CodecOpusEncoder
import com.cuscus.wifiscreenstreaming.media.PlaybackAudioSource
import com.cuscus.wifiscreenstreaming.media.ProjectionSource

/*
 * Module: app/transmitter (Android)
 *
 * This device as T. The native host (Protocol) decides who watches, with
 * the pairs and the permissions of WFAS v3 and WFSS, the values of the
 * encoder and of the sound (sections 19 and 26); CastService holds the
 * screen sharing grant of Android, runs the encoder at the values the host
 * chose and hands it the frames and the Opus packets.
 *
 * Nobody can control this device: the Android app as T accepts no commands
 * (section 30), so the host is told that control is not offered.
 */

/** What the encoder sends now, for the screens and the notification. */
class CastStatsNow(val width: Int, val height: Int, val fps: Int, val bitrate: Long) {
    val mbps: Double get() = bitrate / 1_000_000.0
}

/**
 * What the sharing service is doing, for the activity to show. It lives in
 * memory only: when the service stops, everything here is cleared.
 */
object Cast {

    @Volatile var running = false
    @Volatile var stats: CastStatsNow? = null
    @Volatile var sound = false
    @Volatile var note = ""

    /** When the first viewer of now began (System.currentTimeMillis), 0 when nobody watches. */
    @Volatile var watchingSince = 0L

    /** Called on any change, from any thread. */
    @Volatile var listener: (() -> Unit)? = null

    /** Set by the running service: its notification follows what changes here. */
    @Volatile internal var onChange: (() -> Unit)? = null

    fun changed() {
        runCatching { listener?.invoke() }
        runCatching { onChange?.invoke() }
    }

    fun say(text: String) {
        note = text
        Protocol.say(text)
        changed()
    }

    internal fun reset() {
        running = false
        stats = null
        sound = false
        watchingSince = 0L
        changed()
    }
}

/**
 * Shares the screen of this device to its paired devices, as T of WFSS.
 *
 * It only exists while the person keeps sharing on: a notification that
 * cannot be dismissed says so the whole time, with a button to stop.
 */
class CastService : Service(), ProtocolTx {

    private val main = Handler(Looper.getMainLooper())

    @Volatile
    private var running = false

    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var densityDpi = 320
    private val awake by lazy { WifiAwake(this, "share") }

    // The probes of WFAS v3 that look for this device arrive as broadcast
    // datagrams on UDP 14114; some devices drop those in power save unless
    // asked not to. Held only while sharing.
    private var probes: android.net.wifi.WifiManager.MulticastLock? = null
    private val notice by lazy { CastNotice(this) }
    private var withSound = false

    private val lock = Any()

    @Volatile
    private var source: ProjectionSource? = null

    @Volatile
    private var nativeW = 0

    @Volatile
    private var nativeH = 0

    // The configuration of CONFIG the encoder works for: a frame goes out
    // tagged with it only if it has its size (a frame of the encoder before
    // would be refused by R).
    @Volatile
    private var config = -1

    @Volatile
    private var configW = 0

    @Volatile
    private var configH = 0

    @Volatile
    private var paramSets: ByteArray? = null

    @Volatile
    private var still = false

    private var audio: AudioPump? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        TechLog.load(this)
        when (intent?.action) {
            ACTION_STOP -> {
                shutdown("stopped")
                return START_NOT_STICKY
            }
            ACTION_REFUSE -> {
                Protocol.refuse(intent.getLongExtra(EXTRA_ASK, 0L))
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

        Protocol.start(this)
        val host = Protocol.host
        if (host == null) {
            Cast.say("sharing needs WFSS: ${Protocol.error ?: "not ready"}")
            shutdown("no protocol")
            return
        }

        // From here the notification follows every change of what is shown.
        Cast.onChange = { notice.refresh() }
        Protocol.onChange = { notice.refresh() }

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
        // demand. It starts without a surface: until the host wants pictures
        // nothing is drawn into it.
        val vd = runCatching {
            granted.createVirtualDisplay(
                "wifi-screen-streaming", w, h, densityDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, null, null, null
            )
        }.getOrNull()
        if (vd == null) {
            Cast.say("the system refused to mirror the screen")
            shutdown("no virtual display")
            return
        }
        display = vd

        if (!AndroidCodecs.h264Encoder) {
            Cast.say("this device has no H.264 encoder: no picture can be sent")
            shutdown("no encoder")
            return
        }
        val made = ProjectionSource(this, vd, Wfss.CODEC_H264, 60, densityDpi, { Cast.say(it) }) { nw, nh ->
            // A rotation, or one app shared: the host chooses again from the new native size.
            nativeW = nw
            nativeH = nh
            if (running) tellCaps()
        }
        source = made
        nativeW = made.sourceWidth
        nativeH = made.sourceHeight
        made.start(sink)
        made.setPaused(true)

        withSound = soundPossible()
        running = true
        Cast.running = true
        Cast.sound = withSound
        Protocol.tx = this
        tellCaps()
        host.sharing(true)
        awake.hold()
        probes = runCatching {
            getSystemService(android.net.wifi.WifiManager::class.java)?.createMulticastLock("wfss:probes")?.apply {
                setReferenceCounted(false)
                acquire()
            }
        }.getOrNull()
        Cast.say(
            "sharing: ${nativeW}x$nativeH" + (if (withSound) ", with sound" else ", without sound (turn on Sound before Start sharing)") +
                ". Only paired devices can watch; nothing is captured until one does."
        )
        notice.refresh(force = true)
    }

    /** What this device can do now (policy.rs, Caps): never control. */
    private fun tellCaps() {
        Protocol.host?.caps(
            width = nativeW.coerceAtLeast(16),
            height = nativeH.coerceAtLeast(16),
            maxFps = 60,
            maxBps = MAX_BPS,
            video = true,
            audio = withSound,
            control = false,
            lockSignal = false,
            wholeDesktop = false
        )
    }

    private fun soundPossible(): Boolean {
        if (!getSharedPreferences("wss", Context.MODE_PRIVATE).getBoolean("txSound", false)) {
            Cast.say("sound: off. Turn on Sound before Start sharing to send what this device plays.")
            return false
        }
        if (Build.VERSION.SDK_INT < 29) {
            Cast.say("sound: this Android version cannot capture what the device plays (it needs Android 10)")
            return false
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            Cast.say("sound: off, the permission to capture the sound of this device was not given")
            return false
        }
        if (!AndroidCodecs.opusEncoder) {
            Cast.say("sound: off, this device has no Opus encoder")
            return false
        }
        return true
    }

    private fun foreground(notice: Notification) {
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(CastNotice.NOTICE_ID, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        } else {
            startForeground(CastNotice.NOTICE_ID, notice)
        }
    }

    // --------------------------------------------------------- the frames

    /** The frames of the encoder, to the host, only with the size of the configuration in force. */
    private val sink = object : WfssFrameSink {
        override fun parameterSets(sets: ByteArray) {
            paramSets?.fill(0)
            paramSets = sets.copyOf()
        }

        override fun frame(data: ByteArray, offset: Int, length: Int, captureUs: Long, width: Int, height: Int, rotation: Int) {
            val c = config
            if (c < 0 || width != configW || height != configH || length <= 0) return
            val au = data.copyOfRange(offset, offset + length)
            val key = AnnexB.isKeyframe(au)
            val sets = paramSets
            val out = if (key && !AnnexB.hasSps(au) && sets != null) sets + au else au
            Protocol.host?.video(c, key, false, captureUs, out)
            if (out !== au) au.fill(0)
            out.fill(0)
        }

        override fun failed(reason: String) {
            Cast.say(reason)
        }
    }

    // ------------------------------------------------------ host events

    override fun onEncoder(e: WfssEvent.Encoder) {
        val s = source ?: return
        if (!e.on) {
            config = -1
            s.setPaused(true)
            Cast.stats = null
            if (Cast.watchingSince != 0L) {
                Cast.watchingSince = 0L
            }
            Cast.changed()
            return
        }
        configW = e.width
        configH = e.height
        config = e.configuration
        s.configure(e.width, e.height, e.bitrate, e.fps)
        s.requestKeyframe()
        if (!still) s.setPaused(false)
        if (Cast.watchingSince == 0L) Cast.watchingSince = System.currentTimeMillis()
        Cast.stats = CastStatsNow(e.width, e.height, e.fps, e.bitrate)
        Cast.changed()
    }

    override fun onBitrate(bps: Long) {
        val s = source ?: return
        if (config < 0) return
        val now = Cast.stats ?: return
        s.configure(configW, configH, bps, now.fps)
        Cast.stats = CastStatsNow(now.width, now.height, now.fps, bps)
        Cast.changed()
    }

    /**
     * A fixed instant of the media machine (24.3). The encoder runs at the
     * frame rate in force by itself; a keyframe is asked for here, and while
     * a pairing window or an approval is open (24.4) no new picture is taken.
     */
    override fun onEncode(e: WfssEvent.Encode) {
        val s = source ?: return
        if (e.keyframe) s.requestKeyframe()
        if (e.still != still) {
            still = e.still
            s.setPaused(e.still || config < 0)
            if (!e.still) s.requestKeyframe()
        }
    }

    override fun onAudioEncoder(e: WfssEvent.AudioEncoder) {
        synchronized(lock) {
            audio?.stop()
            audio = null
            val p = projection
            if (!e.on || !running || p == null || Build.VERSION.SDK_INT < 29) {
                LocalMute.restore(this)
                return
            }
            audio = AudioPump(PlaybackAudioSource(p, 48000, 2), e).also { it.start() }
            // Like WiFi Audio Streaming: the speakers of this device are silent
            // while its sound is sent (the capture is taken before the volume).
            LocalMute.mute(this)
        }
    }

    // ------------------------------------------------------------ stopping

    private fun shutdown(reason: String) {
        val was = running
        running = false
        if (Protocol.tx === this) Protocol.tx = null
        Protocol.host?.sharing(false)
        Protocol.onChange = null
        config = -1
        synchronized(lock) {
            audio?.stop()
            audio = null
        }
        LocalMute.restore(this)
        val s = source
        source = null
        runCatching { s?.stop() }
        paramSets?.fill(0)
        paramSets = null
        runCatching { display?.release() }
        display = null
        runCatching { projection?.stop() }
        projection = null
        if (was) awake.release()
        runCatching { probes?.let { if (it.isHeld) it.release() } }
        probes = null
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

    /**
     * The sound of this device to the host: 20 ms frames of 48 kHz samples,
     * encoded with Opus at the parameters of the epoch in use (section 19.5).
     */
    private class AudioPump(private val capture: WfssAudioCapture, private val epoch: WfssEvent.AudioEncoder) {
        @Volatile
        private var running = false
        private var thread: Thread? = null

        fun start() {
            running = true
            thread = Thread({ loop() }, "wfss-audio").apply {
                isDaemon = true
                priority = Thread.MAX_PRIORITY - 1
                start()
            }
        }

        private fun loop() {
            if (Build.VERSION.SDK_INT < 29) return
            val encoder = CodecOpusEncoder()
            if (!capture.start()) {
                Cast.say("sound: the capture did not start: ${capture.lastError}")
                return
            }
            if (!encoder.open(epoch.bitrate.toLong(), epoch.channels, false)) {
                Cast.say("sound: the Opus encoder did not open")
                capture.stop()
                return
            }
            val framer = PcmFramer(2)
            val mono = ShortArray(960)
            val packet = ByteArray(1500)
            var position = 0L
            var sent = 0
            var empty = 0
            Cast.say("sound: sent, Opus ${epoch.bitrate / 1000} kbit/s, ${if (epoch.channels == 1) "mono" else "stereo"}")
            try {
                while (running) {
                    val samples = capture.read()
                    if (samples == null || samples.isEmpty()) {
                        Thread.sleep(5)
                        continue
                    }
                    framer.push(samples) { frame ->
                        val pcm = if (epoch.channels == 1) {
                            for (i in 0 until 960) mono[i] = ((frame[2 * i] + frame[2 * i + 1]) / 2).toShort()
                            mono
                        } else {
                            frame
                        }
                        // The position counts the packets out of the encoder
                        // (960 samples each), and those it left out.
                        var n = encoder.encode(pcm, packet, 0, packet.size)
                        if (n <= 0) empty++
                        while (n > 0) {
                            Protocol.host?.audio(epoch.epoch, position, WfssHost.nowUs(), packet.copyOf(n))
                            sent++
                            position += 960
                            n = encoder.next(packet, 0, packet.size)
                        }
                        position += 960L * encoder.takeDropped()
                        packet.fill(0)
                        if ((sent + empty) % 250 == 0) {
                            WfssLog.d("audio") { "epoch ${epoch.epoch}: $sent packets to the host, $empty frames without a packet" }
                        }
                    }
                    samples.fill(0)
                }
            } catch (e: InterruptedException) {
                // stopping
            } catch (e: Exception) {
                if (running) Cast.say("sound: the capture stopped: ${e.message}")
            } finally {
                framer.wipe()
                mono.fill(0)
                packet.fill(0)
                runCatching { encoder.close() }
                runCatching { capture.stop() }
            }
        }

        fun stop() {
            running = false
            thread?.let { if (it !== Thread.currentThread()) runCatching { it.join(1_000) } }
            thread = null
        }
    }

    companion object {
        const val ACTION_START = "com.cuscus.wifiscreenstreaming.CAST_START"
        const val ACTION_STOP = "com.cuscus.wifiscreenstreaming.CAST_STOP"
        const val ACTION_REFUSE = "com.cuscus.wifiscreenstreaming.CAST_REFUSE"
        const val EXTRA_CODE = "code"
        const val EXTRA_GRANT = "grant"
        const val EXTRA_ASK = "ask"

        /** The highest video bitrate this device offers, bit/s. */
        private const val MAX_BPS = 20_000_000L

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
