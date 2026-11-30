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
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceView
import android.view.View
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.runtime.CompositionLocalProvider
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.cuscus.wifiscreenstreaming.core.Lan
import com.cuscus.wifiscreenstreaming.core.Wfss
import com.cuscus.wifiscreenstreaming.core.WfssDescriptor
import com.cuscus.wifiscreenstreaming.core.WfssLog
import com.cuscus.wifiscreenstreaming.core.WfssProfile
import com.cuscus.wifiscreenstreaming.core.WfssReceiver
import com.cuscus.wifiscreenstreaming.core.WfssView
import com.cuscus.wifiscreenstreaming.core.WssText
import com.cuscus.wifiscreenstreaming.input.PhysicalInput
import com.cuscus.wifiscreenstreaming.input.RemoteControl
import com.cuscus.wifiscreenstreaming.ui.CastStats
import com.cuscus.wifiscreenstreaming.ui.DeviceDialog
import com.cuscus.wifiscreenstreaming.ui.HomeActions
import com.cuscus.wifiscreenstreaming.ui.HomeScreen
import com.cuscus.wifiscreenstreaming.ui.HomeState
import com.cuscus.wifiscreenstreaming.ui.LocalCalmMotion
import com.cuscus.wifiscreenstreaming.ui.LocalHapticsEnabled
import com.cuscus.wifiscreenstreaming.ui.Machine
import com.cuscus.wifiscreenstreaming.ui.Mode
import com.cuscus.wifiscreenstreaming.ui.Phase
import com.cuscus.wifiscreenstreaming.ui.PinDialog
import com.cuscus.wifiscreenstreaming.ui.RefusalDialog
import com.cuscus.wifiscreenstreaming.ui.RxStats
import com.cuscus.wifiscreenstreaming.ui.ViewRefusal
import com.cuscus.wifiscreenstreaming.ui.SasDialog
import com.cuscus.wifiscreenstreaming.ui.StageActions
import com.cuscus.wifiscreenstreaming.ui.StageScreen
import com.cuscus.wifiscreenstreaming.ui.StatusHaptics
import com.cuscus.wifiscreenstreaming.ui.WatchDialog
import com.cuscus.wifiscreenstreaming.ui.theme.WiFiScreenStreamingTheme

/*
 * Module: app/shell (Android)
 *
 * The one activity: it draws the screens (ui), receives through Viewer,
 * shares through CastService, and keeps the settings. It holds no session
 * state of its own beyond what the screens show.
 *
 * Privacy rules kept here:
 *  - what is found or typed is kept in memory only; old versions saved
 *    addresses of PCs, and that list is deleted on start;
 *  - the screen of the other device and the pairing PIN never end up in a
 *    screenshot, in the recent apps or in this device's own screen sharing
 *    (FLAG_SECURE and setRecentsScreenshotEnabled);
 *  - touches are ignored while another window covers this one, so an overlay
 *    cannot trick the person into a yes;
 *  - the sharing service starts only from an explicit tap, through Android's
 *    own consent dialog.
 */
class MainActivity : ComponentActivity() {

    private val state = HomeState()
    private var surfaceView: SurfaceView? = null
    private var discovery: Discovery? = null
    private lateinit var trust: Trust
    private lateinit var remote: RemoteControl
    private lateinit var viewer: Viewer

    // Set once onDestroy started: a viewer thread that ends later must not touch this activity.
    @Volatile
    private var gone = false

    private val lastSighted = HashMap<String, Long>()
    private var seenPairings = -1
    private val sweeper = android.os.Handler(android.os.Looper.getMainLooper())

    private val sweep = object : Runnable {
        override fun run() {
            if (gone) return
            if (state.phase != Phase.Live && state.phase != Phase.Linking) {
                // What stopped announcing itself is gone from the list, unless typed by hand.
                val now = System.currentTimeMillis()
                state.machines.removeAll { !it.remembered && now - (lastSighted[it.address] ?: 0L) > STALE_MS }
                discovery?.refresh()
            }
            sweeper.postDelayed(this, REDISCOVER_MS)
        }
    }

    // A monitor with wait/notify: only java.lang.Object has them.
    @Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")
    private val surfaceLock = java.lang.Object()
    private var surface: Surface? = null

    // Only this instance's listener is ever removed by this instance.
    private val castListener: () -> Unit = { runOnUiThread { if (!gone) syncCast() } }

    private val askScreen = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val data = result.data
        if (result.resultCode == RESULT_OK && data != null) {
            runCatching { CastService.start(this, result.resultCode, data) }
                .onFailure { state.castNote = "the system did not let the sharing start: ${it.message}" }
        } else {
            state.castNote = "sharing cancelled"
        }
    }

    private val askPermissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        // Whatever the answer, Android's own dialog for the screen comes next; the sound stays off without its permission.
        val manager = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        runCatching { askScreen.launch(manager.createScreenCaptureIntent()) }
            .onFailure { state.castNote = "this device cannot share its screen: ${it.message}" }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        val splash = installSplashScreen()
        val opened = android.os.SystemClock.uptimeMillis()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            splash.setKeepOnScreenCondition { android.os.SystemClock.uptimeMillis() - opened < 700 }
        }
        super.onCreate(savedInstanceState)
        window.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(android.graphics.Color.BLACK))
        // The recent apps show no picture of this application, ever.
        if (Build.VERSION.SDK_INT >= 33) setRecentsScreenshotEnabled(false)
        goFullScreen()

        trust = Trust(this)
        remote = RemoteControl(this, state) { message -> status(message) }
        viewer = Viewer(trust, { liveSurface() ?: awaitSurface(3_000) }, viewerUi, WifiAwake(this, "watch"))

        forgetOldAddresses()
        loadSettings()
        refreshStored()
        Cast.listener = castListener
        syncCast()
        // Opened while this screen is being shared: the sending half is what matters.
        if (state.castRunning) state.mode = Mode.Send

        setContent {
            WiFiScreenStreamingTheme(dynamic = state.dynamicColour, calm = state.calm) {
                CompositionLocalProvider(
                    LocalHapticsEnabled provides state.haptics,
                    LocalCalmMotion provides state.calm
                ) {
                    StatusHaptics(state)
                    AnimatedContent(
                        targetState = state.phase == Phase.Live,
                        transitionSpec = {
                            (fadeIn() + scaleIn(
                                animationSpec = spring(dampingRatio = 0.6f, stiffness = Spring.StiffnessLow),
                                initialScale = 0.92f
                            )) togetherWith (fadeOut() + scaleOut(targetScale = 1.04f))
                        },
                        label = "shell"
                    ) { live ->
                        if (live) StageScreen(state, stage()) else HomeScreen(state, home())
                    }
                    state.pinAsk?.let { ask -> PinDialog(ask) { state.pinAsk = null } }
                    state.sasAsk?.let { ask -> SasDialog(ask) { state.sasAsk = null } }
                    state.watchAsk?.let { request ->
                        WatchDialog(request) { allow ->
                            Cast.answerWatch(request.id, allow)
                            state.watchAsk = null
                        }
                    }
                    state.viewRefusal?.let { refusal ->
                        RefusalDialog(
                            refusal,
                            onClose = { state.viewRefusal = null },
                            onPair = {
                                state.viewRefusal = null
                                start(refusal.machine, Viewer.Intent.PAIR)
                            },
                            onWatch = {
                                state.viewRefusal = null
                                start(refusal.machine, Viewer.Intent.UNVERIFIED)
                            }
                        )
                    }
                    state.deviceAsk?.let { request ->
                        DeviceDialog(request) { allow ->
                            Cast.answerDevice(request.id, allow)
                            state.deviceAsk = null
                        }
                    }
                }
            }
        }
        // An overlay drawn by another application cannot tap through to a question here.
        window.decorView.filterTouchesWhenObscured = true
    }

    // ------------------------------------------------------------------
    // Settings: SharedPreferences "wss", nothing else
    // ------------------------------------------------------------------

    private fun preferences() = getSharedPreferences("wss", MODE_PRIVATE)

    /** Older versions kept the addresses of the PCs they connected to: that list is removed. */
    private fun forgetOldAddresses() {
        val p = preferences()
        if (p.contains("saved")) p.edit().remove("saved").apply()
    }

    private fun loadSettings() {
        val p = preferences()
        state.wantsInput = p.getBoolean("input", false)
        state.controlOnly = p.getBoolean("controlOnly", false)
        state.dynamicColour = p.getBoolean("dynamicColour", true)
        state.debug = p.getBoolean("debug", false)
        state.techLog = p.getBoolean(TechLog.PREFERENCE, false)
        TechLog.apply(state.techLog)
        state.haptics = p.getBoolean("haptics", true)
        state.calmMotion = p.getBoolean("calmMotion", false)
        state.systemCalm = animationsOff()
        state.barX = p.getFloat("barX", 0.04f)
        state.barY = p.getFloat("barY", 0.94f)
        state.sound = p.getBoolean("sound", true)
        state.neverCompress = p.getBoolean("neverCompress", false)
        state.rxProfile = p.getString("rxProfile", "")?.takeIf { key -> key.isEmpty() || WfssProfile.entries.any { it.key == key } } ?: ""
        state.deviceName = WssText.clean(p.getString("name", ""))
        state.txWatch = p.getString("txWatch", "ask")?.takeIf { it in listOf("ask", "paired", "open") } ?: "ask"
        state.txSound = p.getBoolean("txSound", false)
        state.txSoundOpen = p.getBoolean("txSoundOpen", false)
        state.txHevc = p.getBoolean("txHevc", false)
        state.txProfile = WfssProfile.named(p.getString("txProfile", null)).key
        state.txPort = p.getInt("txPort", 5000).coerceIn(1024, 65535)
    }

    private fun setting(key: String, value: Any) {
        val edit = preferences().edit()
        when (key) {
            "sound" -> (value as Boolean).also { state.sound = it; edit.putBoolean(key, it) }
            "neverCompress" -> (value as Boolean).also { state.neverCompress = it; edit.putBoolean(key, it) }
            "rxProfile" -> (value as String).also { state.rxProfile = it; edit.putString(key, it) }
            "name" -> WssText.clean(value as String).also { state.deviceName = it; edit.putString(key, it) }
            "txWatch" -> (value as String).also { state.txWatch = it; edit.putString(key, it) }
            "txSound" -> (value as Boolean).also { on ->
                state.txSound = on
                edit.putBoolean(key, on)
                if (!on) {
                    state.txSoundOpen = false
                    edit.putBoolean("txSoundOpen", false)
                }
            }
            "txSoundOpen" -> (value as Boolean).also { state.txSoundOpen = it; edit.putBoolean(key, it) }
            "txHevc" -> (value as Boolean).also { state.txHevc = it; edit.putBoolean(key, it) }
            "txProfile" -> (value as String).also { state.txProfile = it; edit.putString(key, it) }
            "calmMotion" -> (value as Boolean).also { state.calmMotion = it; edit.putBoolean(key, it) }
            else -> return
        }
        edit.apply()
    }

    /** Android's animations turned off (developer options or accessibility): calm motion follows. */
    private fun animationsOff(): Boolean = runCatching {
        android.provider.Settings.Global.getFloat(contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    }.getOrDefault(false)

    private fun refreshStored() {
        state.stored = trust.stored()
        val (watching, watched) = trust.pairedOnDisk()
        state.pairedTransmitters = watching
        state.pairedReceivers = watched
    }

    /** Removes the key of this device, every pairing and the settings. */
    private fun eraseAll() {
        viewer.stop()
        CastService.stop(this)
        trust.eraseAll()
        preferences().edit().clear().apply()
        loadSettings()
        refreshStored()
        status("everything this application had stored was deleted")
    }

    // ------------------------------------------------------------------
    // Actions of the screens
    // ------------------------------------------------------------------

    private fun home(): HomeActions = HomeActions(
        look = { watchNetwork() },
        link = { machine -> start(machine) },
        forget = { machine -> state.machines.removeAll { it.address == machine.address } },
        manual = { open -> state.manualOpen = open },
        manualGo = {
            val host = state.manualHost.trim()
            // Only numeric addresses of the local network: a name is never looked up.
            if (Lan.parse(host) == null || !Lan.isLocal(Lan.parse(host))) {
                status("\"$host\" is not a numeric address of the local network")
            } else {
                val port = state.manualPort.toIntOrNull()?.coerceIn(1, 65535) ?: 5000
                val machine = Machine(host, host, port, remembered = true)
                if (state.machines.none { it.address == machine.address }) state.machines.add(machine)
                state.manualOpen = false
                start(machine)
            }
        },
        wantsInput = { wanted ->
            state.wantsInput = wanted
            val edit = preferences().edit().putBoolean("input", wanted)
            if (!wanted) {
                state.controlOnly = false
                edit.putBoolean("controlOnly", false)
                remote.detach()
            }
            edit.apply()
        },
        controlOnly = { only ->
            state.controlOnly = only
            preferences().edit().putBoolean("controlOnly", only).apply()
        },
        settings = { open ->
            if (open) refreshStored()
            state.settingsOpen = open
        },
        dynamicColour = { on ->
            state.dynamicColour = on
            preferences().edit().putBoolean("dynamicColour", on).apply()
        },
        debug = { on ->
            state.debug = on
            preferences().edit().putBoolean("debug", on).apply()
        },
        techLog = { on ->
            state.techLog = on
            preferences().edit().putBoolean(TechLog.PREFERENCE, on).apply()
            TechLog.apply(on)
        },
        haptics = { on ->
            state.haptics = on
            preferences().edit().putBoolean("haptics", on).apply()
        },
        share = { share() },
        stopShare = { CastService.stop(this) },
        openPairing = {
            Cast.openPairing()
            syncCast()
        },
        closePairing = {
            Cast.closePairing()
            syncCast()
        },
        setting = { key, value -> setting(key, value) },
        eraseAll = { eraseAll() }
    )

    private fun stage(): StageActions = StageActions(
        leave = { stopViewing() },
        escape = { remote.escape() },
        toggleKeyboard = { remote.toggleKeyboard() },
        togglePointer = { remote.togglePointer() },
        barMoved = { x, y -> preferences().edit().putFloat("barX", x).putFloat("barY", y).apply() },
        surfaceReady = { view -> adopt(view) },
        padReady = { view -> adopt(view) },
        surfaceChanged = { holder -> publish(holder?.surface) },
        surfaceGone = { holder -> withdraw(holder.surface) },
        sinkReady = { view -> remote.useSink(view) },
        mute = { on ->
            state.muted = on
            viewer.mute(on)
        }
    )

    // ------------------------------------------------------------------
    // Sharing this screen
    // ------------------------------------------------------------------

    private fun share() {
        if (Cast.running) return
        val wanted = ArrayList<String>()
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            wanted += Manifest.permission.POST_NOTIFICATIONS
        }
        if (state.txSound && Build.VERSION.SDK_INT >= 29 && checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            wanted += Manifest.permission.RECORD_AUDIO
        }
        if (wanted.isEmpty()) {
            val manager = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
            runCatching { askScreen.launch(manager.createScreenCaptureIntent()) }
                .onFailure { state.castNote = "this device cannot share its screen: ${it.message}" }
        } else {
            askPermissions.launch(wanted.toTypedArray())
        }
    }

    /** Copies what the sharing service shows, on the main thread. */
    private fun syncCast() {
        state.castRunning = Cast.running
        state.castAddresses = Cast.addresses
        state.castPort = Cast.port
        state.castViewer = Cast.viewer
        state.castViewerVerified = Cast.viewerVerified
        state.castNote = Cast.note
        state.castPin = Cast.pairingPin
        state.castPinClosesAt = if (Cast.pairingPin != null) Cast.pairingClosesAt else 0L
        state.castSas = Cast.pairingSas
        state.castLive = Cast.live?.let { l ->
            CastStats(l.width, l.height, l.fps, Wfss.codecName(l.codec), l.sentBps / 1_000_000.0, l.rttMs, l.starved)
        }
        state.watchAsk = Cast.watchRequest
        state.deviceAsk = Cast.deviceRequest
        // The service stored a pairing: the lists on disk changed.
        if (Cast.pairings != seenPairings) {
            seenPairings = Cast.pairings
            refreshStored()
        }
        protect()
    }

    /**
     * Nothing secret ends up in a screenshot or in this device's own screen
     * sharing: the pairing PIN while it is shown, and the other device's
     * screen while it is watched (from Android 13 the recent apps are
     * covered by setRecentsScreenshotEnabled instead).
     */
    private fun protect() {
        val secure = state.castPin != null || state.phase == Phase.Live
        if (secure) {
            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
    }

    // ------------------------------------------------------------------
    // Watching another device
    // ------------------------------------------------------------------

    private val viewerUi = object : Viewer.Ui {
        override fun note(text: String) = status(text)

        override fun audio(text: String) = runOnUiThread { if (!gone) state.audio = text.ifBlank { null } }

        override fun askPin(): String? = remote.askPin()

        override fun confirmSas(sas: String): Boolean = remote.confirmSas(sas)

        override fun opened(name: String, verified: Boolean, sas: String, picture: Boolean, refusal: String?, session: WfssReceiver) {
            runOnUiThread {
                if (gone) return@runOnUiThread
                state.phase = Phase.Live
                state.verified = verified
                state.sas = if (verified) null else sas
                state.refusal = refusal
                state.padOnly = !picture
                if (!picture) {
                    state.video = null
                    state.geometry = null
                }
                window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                protect()
                goFullScreen()
            }
            // Control only on a verified session the transmitter granted it to.
            if (verified && session.inputGranted) remote.attach(session) else remote.detach()
        }

        override fun shape(shape: WfssDescriptor) = runOnUiThread {
            if (!gone) state.video = shape.width to shape.height
        }

        override fun view(snapshot: WfssView) = runOnUiThread {
            if (gone) return@runOnUiThread
            val s = snapshot.state
            state.rxStats = RxStats(
                fps = snapshot.shownFps.toInt(),
                mbps = snapshot.receivedBps / 1_000_000.0,
                rttMs = s?.let { it.rttUs / 1000 },
                lossPercent = (s?.lossPermille ?: 0) / 10.0,
                behindMs = snapshot.decoderBehindMs,
                frozen = snapshot.frozen,
                starved = s?.starved == true,
                paused = s?.paused == true
            )
            state.stats = buildString {
                append("%.0f fps".format(snapshot.shownFps))
                append("  %.1f Mbps".format(snapshot.receivedBps / 1_000_000.0))
                if (s != null) {
                    append("  rtt ${s.rttUs / 1000} ms")
                    if (s.lossPermille > 0) append("  loss %.1f%%".format(s.lossPermille / 10.0))
                    if (s.starved) append("  network too slow")
                    if (s.paused) append("  paused by the transmitter")
                }
                if (snapshot.lostFrames > 0) append("  ${snapshot.lostFrames} lost")
                if (snapshot.decoderBehindMs > 40) append("  decoder ${snapshot.decoderBehindMs} ms behind")
                if (snapshot.frozen) append("  waiting for a clean frame")
            }
        }

        override fun profile(profile: WfssProfile) = Unit

        override fun paired() = runOnUiThread { if (!gone) refreshStored() }

        override fun refused(why: String, fingerprint: String?, suspicious: Boolean) = runOnUiThread {
            if (gone) return@runOnUiThread
            val machine = state.current ?: return@runOnUiThread
            state.viewRefusal = ViewRefusal(machine, why, fingerprint, suspicious)
        }

        override fun closed(lost: Boolean, reason: String) {
            remote.detach()
            runOnUiThread {
                if (gone) return@runOnUiThread
                // A question still open belongs to the session that just ended.
                state.pinAsk?.finish(null)
                state.sasAsk?.finish(false)
                state.pinAsk = null
                state.sasAsk = null
                // What happened stays on screen until the next attempt.
                state.phase = when {
                    state.phase == Phase.Live -> if (lost) Phase.Lost else Phase.Closed
                    lost -> Phase.Failed
                    state.viewRefusal != null -> Phase.Refused
                    else -> Phase.Idle
                }
                state.video = null
                state.stats = null
                state.rxStats = null
                state.muted = false
                state.padOnly = false
                state.verified = false
                state.sas = null
                if (reason.isNotBlank()) state.note = reason
                window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                protect()
                goFullScreen()
                runCatching { watchNetwork() }
            }
        }
    }

    private fun start(machine: Machine, intent: Viewer.Intent = Viewer.Intent.PAIRED) {
        state.viewRefusal = null
        if (viewer.isRunning) {
            stopViewing()
            return
        }
        restNetwork()
        state.current = machine
        state.phase = Phase.Linking
        status("connecting to ${machine.host}:${machine.port}")
        val display = runCatching { resources.displayMetrics }.getOrNull()
        val longest = display?.let { maxOf(it.widthPixels, it.heightPixels) } ?: 0
        viewer.start(
            machine.host,
            machine.port,
            Viewer.Wishes(
                name = state.deviceName.ifBlank { WssText.clean(Build.MODEL ?: "").ifBlank { "Android" } },
                intent = intent,
                // A typed address has no name to compare with the paired transmitters.
                listedAs = machine.name.takeIf { it != machine.host },
                control = state.wantsInput,
                controlOnly = state.wantsInput && state.controlOnly,
                sound = state.sound,
                neverCompress = state.neverCompress,
                profile = state.rxProfile.takeIf { it.isNotEmpty() }?.let { WfssProfile.named(it) },
                maxWidth = longest,
                maxHeight = longest,
                maxFps = 0
            )
        )
    }

    private fun stopViewing() {
        viewer.stop()
        remote.detach()
    }

    // ------------------------------------------------------------------
    // The stage's surface and input
    // ------------------------------------------------------------------

    private fun adopt(view: View) {
        if (view is SurfaceView) surfaceView = view
        view.isFocusable = false
        view.isFocusableInTouchMode = false
        view.defaultFocusHighlightEnabled = false
        view.setOnGenericMotionListener { target, event -> remote.active && remote.onGeneric(target, event) }
        view.setOnTouchListener { target, event ->
            if (remote.active) {
                remote.onTouch(target, event)
            } else {
                if (event.actionMasked == MotionEvent.ACTION_UP) {
                    if (remote.expected) remote.explainDead()
                    target.performClick()
                }
                true
            }
        }
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (::remote.isInitialized && remote.active && !state.overlayOpen && remote.onPhysicalKey(event)) return true
        return super.dispatchKeyEvent(event)
    }

    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        val view = surfaceView
        if (::remote.isInitialized && view != null && remote.active && PhysicalInput.fromMouse(event)) {
            val copy = MotionEvent.obtain(event)
            try {
                copy.offsetLocation(-view.left.toFloat(), -view.top.toFloat())
                if (remote.onGeneric(view, copy)) return true
            } finally {
                copy.recycle()
            }
        }
        return super.onGenericMotionEvent(event)
    }

    private fun publish(value: Surface?) {
        synchronized(surfaceLock) {
            surface = value
            surfaceLock.notifyAll()
        }
        WfssLog.d("stage") { "surface ${if (value == null) "none" else "ready, valid ${value.isValid}"}" }
        if (value == null && ::viewer.isInitialized) viewer.surfaceLost()
    }

    /**
     * A surface is going away. Only that one is forgotten: when a new one
     * came first, it stays. The decoder stops drawing at once, as Android
     * wants before surfaceDestroyed returns, and opens again on the live
     * surface at the next keyframe. The same Surface object comes back
     * after a destroy: the decoder is told it is not the same window.
     */
    private fun withdraw(gone: Surface?) {
        val forgotten = synchronized(surfaceLock) {
            val same = surface === gone
            if (same) surface = null
            surfaceLock.notifyAll()
            same
        }
        WfssLog.d("stage") { "surface destroyed (${if (forgotten) "it was the current one" else "a newer one is already there"})" }
        if (::viewer.isInitialized) viewer.surfaceLost()
    }

    private fun liveSurface(): Surface? = synchronized(surfaceLock) { surface?.takeIf { it.isValid } }

    private fun awaitSurface(timeoutMs: Long): Surface? {
        val deadline = System.currentTimeMillis() + timeoutMs
        synchronized(surfaceLock) {
            while (true) {
                surface?.let { if (it.isValid) return it }
                val left = deadline - System.currentTimeMillis()
                if (left <= 0) return null
                surfaceLock.wait(left)
            }
        }
    }

    fun goFullScreen() {
        WindowCompat.setDecorFitsSystemWindows(window, false)
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        val dark = resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK ==
            android.content.res.Configuration.UI_MODE_NIGHT_YES
        if (state.phase == Phase.Live) {
            controller.hide(WindowInsetsCompat.Type.systemBars())
            controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller.isAppearanceLightStatusBars = false
            controller.isAppearanceLightNavigationBars = false
        } else {
            controller.show(WindowInsetsCompat.Type.systemBars())
            controller.isAppearanceLightStatusBars = !dark
            controller.isAppearanceLightNavigationBars = !dark
        }
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
    }

    // ------------------------------------------------------------------
    // Finding transmitters: only while the application is in front
    // ------------------------------------------------------------------

    private fun watchNetwork() {
        if (gone) return
        sweeper.removeCallbacks(sweep)
        sweeper.postDelayed(sweep, REDISCOVER_MS)
        if (discovery != null) return
        val instance = Discovery(
            this,
            onFound = { found -> runOnUiThread { if (!gone) sighted(found) } },
            onLost = { key -> runOnUiThread { if (!gone) vanished(key) } },
            onStatus = { message -> status(message) }
        )
        discovery = instance
        runCatching { instance.start() }
    }

    private fun restNetwork() {
        sweeper.removeCallbacks(sweep)
        runCatching { discovery?.stop() }
        discovery = null
        if (state.phase == Phase.Looking) state.phase = Phase.Idle
    }

    private fun sighted(found: Found) {
        val address = "${found.host}:${found.port}"
        lastSighted[address] = System.currentTimeMillis()
        val fresh = Machine(name = found.name, host = found.host, port = found.port, online = true)
        val known = state.machines.indexOfFirst { it.address == address }
        if (known >= 0) {
            state.machines[known] = fresh.copy(remembered = state.machines[known].remembered)
        } else if (state.machines.size < MAX_MACHINES) {
            state.machines.add(fresh)
        }
        if (state.phase == Phase.Looking) state.phase = Phase.Idle
    }

    private fun vanished(address: String) {
        lastSighted.remove(address)
        val index = state.machines.indexOfFirst { it.address == address }
        if (index < 0) return
        val machine = state.machines[index]
        if (machine.remembered) state.machines[index] = machine.copy(online = false) else state.machines.removeAt(index)
    }

    private fun status(text: String) = runOnUiThread { if (!gone) state.note = text }

    // ------------------------------------------------------------------
    // Lifecycle
    // ------------------------------------------------------------------

    override fun onStart() {
        super.onStart()
        state.systemCalm = animationsOff()
        if (!viewer.isRunning) runCatching { watchNetwork() }
        syncCast()
    }

    override fun onStop() {
        super.onStop()
        restNetwork()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) goFullScreen()
    }

    override fun onDestroy() {
        gone = true
        if (Cast.listener === castListener) Cast.listener = null
        viewer.stop()
        remote.detach()
        sweeper.removeCallbacksAndMessages(null)
        runCatching { discovery?.stop() }
        discovery = null
        // Found and typed transmitters are not kept: the list goes with the activity.
        state.machines.clear()
        lastSighted.clear()
        super.onDestroy()
    }

    private companion object {
        const val REDISCOVER_MS = 12_000L
        const val STALE_MS = 30_000L
        const val MAX_MACHINES = 64
    }
}
