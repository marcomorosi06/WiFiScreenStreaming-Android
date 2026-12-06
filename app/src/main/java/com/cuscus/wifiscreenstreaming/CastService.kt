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
import com.cuscus.wifiscreenstreaming.core.CaptureCatchUp
import com.cuscus.wifiscreenstreaming.core.PcmFramer
import com.cuscus.wifiscreenstreaming.core.SampleClock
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

    /** Where the sound is, in words for the person (not technical): shown under Sound while sharing. */
    @Volatile var soundNote = ""

    /** Why the sharing could not start, in words for the person; empty otherwise. */
    @Volatile var problem = ""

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
        soundNote = ""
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
            Cast.problem = "Android did not let the sharing start. Open the app and try again."
            Cast.changed()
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
        Cast.problem = ""
        running = true
        Cast.running = true
        Cast.sound = withSound
        Protocol.tx = this
        tellCaps()
        host.sharing(true)
        // For those who dig (Settings > Diagnostics, Events): the home shows no addresses.
        Protocol.addresses().takeIf { it.isNotEmpty() }?.let { Cast.say("addresses of this device on the local network: " + it.joinToString("  ")) }
        if (withSound) {
            // As WiFi Audio Streaming does: the speakers of this device are
            // silent from the start of a sharing with sound until its end,
            // whatever the viewers do (the capture is taken before the volume).
            LocalMute.mute(this)
            Cast.soundNote = "Ready: it goes to every device that watches with its sound on" +
                if (LocalMute.wanted(this)) ". This device stays silent until you stop." else "."
        }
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
        fun no(log: String, person: String): Boolean {
            Cast.say(log)
            Cast.soundNote = person
            return false
        }
        if (!getSharedPreferences("wss", Context.MODE_PRIVATE).getBoolean("txSound", false)) {
            return no("sound: off. Turn on Sound before Start sharing to send what this device plays.", "")
        }
        if (Build.VERSION.SDK_INT < 29) {
            return no("sound: this Android version cannot capture what the device plays (it needs Android 10)", "Not sent: Android 10 or later is needed.")
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            return no(
                "sound: off, the permission to capture the sound of this device was not given",
                "Not sent: Android's permission to capture the sound was not given. Stop, then Start sharing and allow it."
            )
        }
        if (!AndroidCodecs.opusEncoder) {
            return no("sound: off, this device has no Opus encoder", "Not sent: this device cannot compress sound.")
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
            // The volume is given back only when the sharing stops (shutdown), as
            // WiFi Audio Streaming does: a new epoch of sound does not unmute.
            if (!e.on || !running || p == null || Build.VERSION.SDK_INT < 29) return
            audio = AudioPump(PlaybackAudioSource(p, 48000, 2), e).also { it.start() }
            LocalMute.mute(this)
        }
    }

    // ------------------------------------------------------------ stopping

    private fun shutdown(reason: String) {
        // What the person reads on the Send side; the reason itself goes to the events.
        Cast.problem = when (reason) {
            "no protocol" -> "This device could not start its secure connection. See Settings > Diagnostics."
            "no projection" -> "Android did not give the screen to share."
            "no virtual display" -> "Android refused to mirror the screen."
            "no encoder" -> "This device cannot compress video."
            else -> ""
        }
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
    private inner class AudioPump(private val capture: WfssAudioCapture, private val epoch: WfssEvent.AudioEncoder) {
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
                Cast.soundNote = "Not sent: Android did not let this app capture the sound."
                Cast.changed()
                return
            }
            if (!encoder.open(epoch.bitrate.toLong(), epoch.channels, false)) {
                Cast.say("sound: the Opus encoder did not open")
                Cast.soundNote = "Not sent: the sound could not be compressed on this device."
                Cast.changed()
                capture.stop()
                return
            }
            val framer = PcmFramer(2)
            val mono = ShortArray(960)
            val packet = ByteArray(1500)
            // Sample index of the next frame. It goes through the encoder with
            // the frame, and the capture instant of each packet comes from it
            // (core/WfssPlayout.kt, SampleClock), not from the time the packet
            // leaves the encoder: those come in bursts, and a synchronised
            // receiver would drop or delay the sound by as much.
            var next = 0L
            var total = 0L
            val clock = SampleClock(48000)
            val catchUp = CaptureCatchUp()
            var sent = 0
            var empty = 0
            var skipped = 0L
            Cast.say("sound: sent, Opus ${epoch.bitrate / 1000} kbit/s, ${if (epoch.channels == 1) "mono" else "stereo"}")
            try {
                while (running) {
                    val samples = capture.read()
                    if (samples == null || samples.isEmpty()) {
                        Thread.sleep(5)
                        continue
                    }
                    // The raw clock of the host, the clock of the capture instants.
                    val now = WfssHost.nowUs()
                    total += samples.size / 2
                    clock.read(total, now)
                    if (catchUp.skip(clock.backlogUs(total, now))) {
                        // Sound that waited too long in the capture is skipped, so
                        // that the delay does not stay: a gap in the positions.
                        skipped += samples.size / 2
                        samples.fill(0)
                        framer.wipe()
                        next = total
                        continue
                    }
                    framer.push(samples) { frame ->
                        val pcm = if (epoch.channels == 1) {
                            for (i in 0 until 960) mono[i] = ((frame[2 * i] + frame[2 * i + 1]) / 2).toShort()
                            mono
                        } else {
                            frame
                        }
                        var n = encoder.encodeAt(next, pcm, packet, 0, packet.size)
                        next += 960
                        if (n <= 0) empty++
                        while (n > 0) {
                            val position = encoder.position
                            Protocol.host?.audio(epoch.epoch, position, clock.instantUs(position), packet.copyOf(n))
                            if (sent == 0) {
                                Cast.soundNote = "Being sent with the picture." +
                                    if (LocalMute.wanted(this@CastService)) " This device stays silent until you stop." else ""
                                Cast.changed()
                            }
                            sent++
                            n = encoder.next(packet, 0, packet.size)
                        }
                        encoder.takeDropped()
                        packet.fill(0)
                        if ((sent + empty) % 250 == 0) {
                            WfssLog.d("audio") {
                                "epoch ${epoch.epoch}: $sent packets to the host, $empty frames without a packet, " +
                                    "${skipped / 48} ms skipped, last read ${clock.backlogUs(total, now) / 1000} ms old"
                            }
                        }
                    }
                    samples.fill(0)
                }
            } catch (e: InterruptedException) {
                // stopping
            } catch (e: Exception) {
                if (running) {
                    Cast.say("sound: the capture stopped: ${e.message}")
                    Cast.soundNote = "Stopped: Android ended the capture of the sound."
                    Cast.changed()
                }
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
