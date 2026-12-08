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
import android.annotation.SuppressLint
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
import com.cuscus.wifiscreenstreaming.core.MosaicView
import com.cuscus.wifiscreenstreaming.core.WfssDescriptor
import com.cuscus.wifiscreenstreaming.core.WfssLog
import com.cuscus.wifiscreenstreaming.core.WfssPair
import com.cuscus.wifiscreenstreaming.input.PhysicalInput
import com.cuscus.wifiscreenstreaming.input.RemoteControl
import com.cuscus.wifiscreenstreaming.input.PadSettings
import com.cuscus.wifiscreenstreaming.ui.CastStats
import com.cuscus.wifiscreenstreaming.ui.SOUND_DELAY_DEFAULT
import com.cuscus.wifiscreenstreaming.ui.ClientPairingDialog
import com.cuscus.wifiscreenstreaming.ui.CodeEntryDialog
import com.cuscus.wifiscreenstreaming.ui.ForgetDialog
import com.cuscus.wifiscreenstreaming.ui.HomeActions
import com.cuscus.wifiscreenstreaming.ui.HomeScreen
import com.cuscus.wifiscreenstreaming.ui.HomeState
import com.cuscus.wifiscreenstreaming.ui.LocalCalmMotion
import com.cuscus.wifiscreenstreaming.ui.LocalHapticsEnabled
import com.cuscus.wifiscreenstreaming.ui.Mode
import com.cuscus.wifiscreenstreaming.ui.PairWay
import com.cuscus.wifiscreenstreaming.ui.Phase
import com.cuscus.wifiscreenstreaming.ui.PinEntryDialog
import com.cuscus.wifiscreenstreaming.ui.QuestionDialog
import com.cuscus.wifiscreenstreaming.ui.RxStats
import com.cuscus.wifiscreenstreaming.ui.StageActions
import com.cuscus.wifiscreenstreaming.ui.StageScreen
import com.cuscus.wifiscreenstreaming.ui.StatusHaptics
import com.cuscus.wifiscreenstreaming.ui.theme.WiFiScreenStreamingTheme
import java.io.File

/*
 * Module: app/shell (Android)
 *
 * The one activity: it draws the screens (ui), watches through Viewer,
 * shares through CastService, pairs through Protocol, and keeps the
 * settings. It holds no session state of its own beyond what the screens
 * show.
 *
 * Privacy rules kept here:
 *  - the pairs live only in the archive of WFSS (Protocol); what the
 *    devices near by show is kept in memory only; the files of the
 *    previous protocol are erased on start;
 *  - the screen of the other device, the code and the PIN of a pairing
 *    never end up in a screenshot, in the recent apps or in this device's
 *    own screen sharing (FLAG_SECURE and setRecentsScreenshotEnabled);
 *  - touches are ignored while another window covers this one, so an overlay
 *    cannot trick the person into a yes;
 *  - the sharing service starts only from an explicit tap, through Android's
 *    own consent dialog.
 */
class MainActivity : ComponentActivity() {

    private val state = HomeState()
    private var surfaceView: SurfaceView? = null
    private var touchLayer: View? = null
    private lateinit var remote: RemoteControl
    private lateinit var viewer: Viewer

    // Set once onDestroy started: a viewer thread that ends later must not touch this activity.
    @Volatile
    private var gone = false

    private val ticker = android.os.Handler(android.os.Looper.getMainLooper())

    private val tick = object : Runnable {
        override fun run() {
            if (gone) return
            Protocol.tick()
            sync()
            ticker.postDelayed(this, TICK_MS)
        }
    }

    // A monitor with wait/notify: only java.lang.Object has them.
    @Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")
    private val surfaceLock = java.lang.Object()
    private var surface: Surface? = null

    // Only this instance's listeners are ever removed by this instance.
    private val listener: () -> Unit = { runOnUiThread { if (!gone) sync() } }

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

        remote = RemoteControl(this, state) { message -> status(message) }
        viewer = Viewer({ liveSurface() ?: awaitSurface(3_000) }, viewerUi, WifiAwake(this, "watch")) { state.wantsInput && state.controlByItself }

        forgetPreviousProtocol()
        // A volume silenced by a sharing that ended with the process comes back.
        if (!Cast.running) LocalMute.restoreAfterCrash(this)
        loadSettings()
        Protocol.listener = listener
        Cast.listener = listener
        Protocol.onGuestPaired = { pair -> if (!gone) Protocol.pairs.firstOrNull { it.id == pair }?.let { watch(it) } }
        Protocol.start(this)
        sync()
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
                    Dialogs()
                }
            }
        }
        // An overlay drawn by another application cannot tap through to a question here.
        window.decorView.filterTouchesWhenObscured = true
    }

    /** What asks the person something, over every screen; one at a time, the question of the host first. */
    @androidx.compose.runtime.Composable
    private fun Dialogs() {
        val asked = state.question
        val pairing = state.clientPairing
        val forget = state.forgetAsked
        when {
            asked != null -> QuestionDialog(asked) { yes -> Protocol.answer(asked, yes) }
            pairing != null -> ClientPairingDialog(
                pairing,
                onSame = { same -> Protocol.confirmPairCode(same) },
                onClose = { Protocol.cancelClientPairing() }
            )
            state.pairWay == PairWay.Code -> CodeEntryDialog(
                onPair = { code, guest ->
                    state.pairWay = null
                    Protocol.pairWithCode(code, guest)
                },
                onClose = { state.pairWay = null }
            )
            state.pairWay == PairWay.Pin -> PinEntryDialog(
                state.beacons,
                onPair = { beacon, pin, guest ->
                    state.pairWay = null
                    Protocol.pairWithPin(beacon, pin, guest)
                },
                onClose = {
                    state.pairWay = null
                    Protocol.stopBeacons()
                }
            )
            forget != null -> ForgetDialog(state.pairs.firstOrNull { it.id == forget }) { remove -> Protocol.answerForget(forget, remove) }
        }
    }

    // ------------------------------------------------------------------
    // Settings: SharedPreferences "wss", nothing else
    // ------------------------------------------------------------------

    private fun preferences() = getSharedPreferences("wss", MODE_PRIVATE)

    /**
     * The previous protocol (WSS and WFAS v2) kept an identity key, the
     * paired devices and some settings that mean nothing to WFSS: they are
     * erased, and every device pairs again.
     */
    private fun forgetPreviousProtocol() {
        val p = preferences()
        // "trackpad": the pointer mode of before the trackpad settings (now "pad.mode").
        val old = listOf("saved", "txWatch", "txPort", "txSoundOpen", "txHevc", "txProfile", "neverCompress", "rxProfile", "controlOnly", "trackpad")
        if (old.any { p.contains(it) }) {
            val edit = p.edit()
            old.forEach { edit.remove(it) }
            edit.apply()
        }
        val dir = File(filesDir, "wss")
        val files = dir.listFiles()?.toList() ?: emptyList()
        if (files.isNotEmpty() || dir.exists()) {
            for (f in files) {
                runCatching { ArchiveKey.overwrite(f) }
                runCatching { f.delete() }
            }
            runCatching { dir.delete() }
            runCatching {
                java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.deleteEntry("wss-identity-wrap")
            }
            if (files.isNotEmpty()) Protocol.say("the files of the previous protocol were deleted: pair your devices again")
        }
    }

    private fun loadSettings() {
        val p = preferences()
        state.wantsInput = p.getBoolean("input", false)
        state.dynamicColour = p.getBoolean("dynamicColour", true)
        splashColours(state.dynamicColour)
        state.debug = p.getBoolean("debug", false)
        state.techLog = p.getBoolean(TechLog.PREFERENCE, false)
        TechLog.apply(state.techLog)
        state.haptics = p.getBoolean("haptics", true)
        state.calmMotion = p.getBoolean("calmMotion", false)
        state.systemCalm = animationsOff()
        state.barX = p.getFloat("barX", 0.04f)
        state.barY = p.getFloat("barY", 0.94f)
        state.sound = p.getBoolean("sound", true)
        state.controlByItself = p.getBoolean("controlByItself", false)
        state.soundDelay = p.getInt("soundDelay", SOUND_DELAY_DEFAULT).coerceIn(20, 500)
        state.pad = PadSettings.load(p)
        state.deviceName = Protocol.cleanName(p.getString("name", "") ?: "")
        state.txSound = p.getBoolean("txSound", false)
        state.muteWhileSending = p.getBoolean("muteWhileSending", true)
    }

    /** The noes of control of each pair, as seen from here (elapsedRealtime, ms): section 31.4. */
    private val controlNoes = HashMap<Int, MutableList<Long>>()

    /** Until when each pair most likely refuses the requests of control of this device. */
    private val controlPause = HashMap<Int, Long>()

    /**
     * The answer to a request of control, in words, after the request stops
     * waiting. A no (or no answer in 30 s, three wrong codes, a request
     * withdrawn) makes the other device refuse the requests of this pair for
     * 60 s, or 10 minutes after three in 10 minutes (section 31.4); an answer
     * that comes at once is that pause, or a condition that fails there, and
     * is not itself a no.
     */
    private fun controlAnswer(answer: Int, waited: Long, now: Long): String? {
        val name = state.current?.name?.ifEmpty { null } ?: "the other device"
        val pair = state.current?.id ?: return null
        fun no(): Boolean {
            val noes = controlNoes.getOrPut(pair) { mutableListOf() }
            noes.removeAll { now - it > 600_000L }
            noes.add(now)
            val long = noes.size >= 3
            val until = maxOf(controlPause[pair] ?: 0L, now + if (long) 600_000L else 60_000L)
            controlPause[pair] = until
            state.controlPauseUntil = until
            return long
        }
        return when (answer) {
            1 -> null
            0 -> {
                val long = no()
                "Request cancelled. It counts as a no: $name refuses the requests of this device for " +
                    (if (long) "10 minutes." else "60 s.")
            }
            2 -> if (waited < 1_500L) {
                "$name said no at once. After a no, or a code not typed within 30 s, it refuses the requests of this " +
                    "device for 60 s (10 minutes after three); or control cannot be granted there right now. On $name, " +
                    "the page of this device has \"accept the requests again\"."
            } else {
                val long = no()
                "No yes on $name: a no, no code typed within 30 s, or three wrong codes. It refuses the requests of " +
                    "this device for " + (if (long) "10 minutes." else "60 s.")
            }
            5 -> "The screen of $name is locked: unlock it, then ask again."
            7 -> "Control of $name is off for this device."
            8 -> "Someone else controls $name, or is asking."
            9 -> "Control cannot be granted on $name right now (link too slow, or its screens changed). Ask again."
            else -> "No control: $answer."
        }
    }

    /**
     * The system splash of the next starts follows Wallpaper colours: the
     * system keeps the theme chosen here (Android 13 and later). Android 12
     * cannot change it, and shows the colours of the wallpaper there.
     */
    private fun splashColours(dynamic: Boolean) {
        if (Build.VERSION.SDK_INT < 33) return
        runCatching {
            splashScreen.setSplashScreenTheme(
                if (dynamic) R.style.Theme_WiFiScreenStreaming_Splash else R.style.Theme_WiFiScreenStreaming_Splash_App
            )
        }
    }

    private fun setting(key: String, value: Any) {
        val edit = preferences().edit()
        when (key) {
            "sound" -> (value as Boolean).also { state.sound = it; edit.putBoolean(key, it) }
            "controlByItself" -> (value as Boolean).also { state.controlByItself = it; edit.putBoolean(key, it) }
            "soundDelay" -> (value as Int).coerceIn(20, 500).also { state.soundDelay = it; edit.putInt(key, it) }
            "pad" -> (value as PadSettings).also {
                state.pad = it
                it.save(edit)
                remote.settingsChanged()
            }
            "name" -> Protocol.cleanName(value as String).also { state.deviceName = it; edit.putString(key, it) }
            "txSound" -> (value as Boolean).also { state.txSound = it; edit.putBoolean(key, it) }
            "muteWhileSending" -> (value as Boolean).also { state.muteWhileSending = it; edit.putBoolean(key, it) }
            "calmMotion" -> (value as Boolean).also { state.calmMotion = it; edit.putBoolean(key, it) }
            else -> return
        }
        edit.apply()
        if (key == "name") Protocol.nameChanged()
    }

    /** Android's animations turned off (developer options or accessibility): calm motion follows. */
    private fun animationsOff(): Boolean = runCatching {
        android.provider.Settings.Global.getFloat(contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    }.getOrDefault(false)

    /** Removes every pair, the key of the archive and the settings. */
    private fun eraseAll() {
        viewer.stop()
        CastService.stop(this)
        val clean = Protocol.eraseEverything(this)
        preferences().edit().clear().apply()
        loadSettings()
        sync()
        status(if (clean) "everything this application had stored was deleted" else "some files could not be deleted")
    }

    // ------------------------------------------------------------------
    // Actions of the screens
    // ------------------------------------------------------------------

    private fun home(): HomeActions = HomeActions(
        watch = { pair -> watch(pair) },
        stopWatching = { stopViewing() },
        pairWay = { way ->
            state.pairWay = way
            if (way == PairWay.Pin) Protocol.startBeacons() else Protocol.stopBeacons()
        },
        pairWithCode = { code, guest -> Protocol.pairWithCode(code, guest) },
        pairWithPin = { beacon, pin, guest -> Protocol.pairWithPin(beacon, pin, guest) },
        confirmPairCode = { same -> Protocol.confirmPairCode(same) },
        cancelPairing = { Protocol.cancelClientPairing() },
        wantsInput = { wanted ->
            state.wantsInput = wanted
            preferences().edit().putBoolean("input", wanted).apply()
        },
        settings = { open ->
            if (open) refreshStored()
            state.settingsOpen = open
        },
        dynamicColour = { on ->
            state.dynamicColour = on
            preferences().edit().putBoolean("dynamicColour", on).apply()
            splashColours(on)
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
        openPairing = { pin -> Protocol.openPairing(pin) },
        closePairing = { Protocol.closePairing() },
        kick = { viewer -> Protocol.kick(viewer) },
        reaccept = { pair -> Protocol.reaccept(pair) },
        rename = { pair, name -> Protocol.rename(pair, name) },
        remove = { pair -> Protocol.remove(pair) },
        screenPermission = { pair, value -> Protocol.setScreenPermission(pair, value) },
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
        touchReady = { view -> adoptTouch(view) },
        keyTap = { vk -> remote.keyWithModifiers(vk) },
        toggleModifier = { vk -> remote.toggleModifier(vk) },
        shortcut = { kind -> remote.shortcut(kind) },
        zoomReset = { remote.zoomReset() },
        surfaceChanged = { holder -> publish(holder?.surface) },
        surfaceGone = { holder -> withdraw(holder.surface) },
        sinkReady = { view -> remote.useSink(view) },
        mute = { on ->
            state.muted = on
            viewer.mute(on)
        },
        askControl = { viewer.requestControl() },
        releaseControl = { viewer.releaseControl() },
        openCells = {
            remote.zoomReset()
            state.cellPicker = true
        },
        closeCells = { state.cellPicker = false },
        pickCell = { choice -> chooseCell(choice) }
    )

    // ------------------------------------------------------------------
    // One each: the own screen in a row of screens (core/MosaicView)
    // ------------------------------------------------------------------

    private val cellClock = android.os.Handler(android.os.Looper.getMainLooper())
    private val cellSettle = Runnable { cellSettled() }

    /** The shape of the picture: a row of screens is recognised, and the own cell found once it settles. Main thread. */
    private fun cellsChanged(width: Int, height: Int) {
        val k = MosaicView.cellsOf(width, height)
        val before = state.cells
        state.cells = k
        if (state.ownCell < 0) {
            // Until the shape stays the same for a moment the own cell may still be on its way.
            state.cellSettling = k >= 2
            cellClock.removeCallbacks(cellSettle)
            cellClock.postDelayed(cellSettle, MosaicView.SETTLE_MS)
        } else if (k != before) {
            remote.zoomReset()
        }
        val pair = state.current?.id ?: return
        if (k >= 2) {
            val known = CellMemory.get(this, pair)
            val next = known.seen(k)
            if (next !== known) CellMemory.put(this, pair, next)
        }
    }

    private fun cellSettled() {
        if (gone || !viewer.isRunning) return
        val k = state.cells
        state.ownCell = MosaicView.ownCell(k)
        state.cellSettling = false
        val pair = state.current?.id
        // The person chose the whole picture for this row of this PC before.
        if (k >= 2 && pair != null && k in CellMemory.get(this, pair).whole) state.cellChoice = -1
        remote.zoomReset()
    }

    /** A cell picked in the overview (null or the own: the own one; -1: the whole picture), kept for this row of this PC. */
    private fun chooseCell(choice: Int?) {
        state.cellPicker = false
        state.cellChoice = if (choice == null || choice == state.ownCell) null else choice
        remote.zoomReset()
        val k = state.cells
        val pair = state.current?.id ?: return
        if (k >= 2) CellMemory.put(this, pair, CellMemory.get(this, pair).wholeFor(k, choice == -1))
    }

    private fun resetCells() {
        cellClock.removeCallbacks(cellSettle)
        state.cells = 1
        state.ownCell = -1
        state.cellChoice = null
        state.cellSettling = false
        state.cellPicker = false
    }

    private fun refreshStored() {
        state.stored = Protocol.storedFiles(this)
    }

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

    /** Copies what the host and the sharing service show, on the main thread. */
    private fun sync() {
        state.protocolError = Protocol.error
        state.protocolReady = Protocol.ready
        // The memory of One each goes with the pair (never before the host has read the pairs).
        if (Protocol.ready && state.pairs != Protocol.pairs) CellMemory.prune(this, Protocol.pairs.map { it.id })
        state.pairs = Protocol.pairs
        state.current = state.current?.let { c -> Protocol.pairs.firstOrNull { it.id == c.id } ?: c }
        state.forgetAsked = Protocol.forgetAsked
        state.beacons = Protocol.beacons
        state.clientPairing = Protocol.clientPairing
        state.window = Protocol.window
        state.question = Protocol.question
        state.viewers = Protocol.viewers
        state.paused = Protocol.paused
        state.castRunning = Cast.running
        state.castAddresses = Protocol.addresses()
        // Only problems the person can act on; Cast.note is technical and goes to the events.
        if (Cast.problem.isNotEmpty() || Cast.running) state.castNote = Cast.problem
        state.castSound = if (Cast.running) Cast.soundNote else ""
        state.castLive = Cast.stats?.let { CastStats(it.width, it.height, it.fps, it.mbps) }
        // The events of the host (keys, protocol) go to Settings > Diagnostics, never to the home.
        state.events = synchronized(Protocol.log) { Protocol.log.toList() }
        protect()
    }

    /**
     * Nothing secret ends up in a screenshot or in this device's own screen
     * sharing: the code or the PIN while a pairing window is open, the
     * digits of a pairing, the question of the host, and the other device's
     * screen while it is watched (from Android 13 the recent apps are
     * covered by setRecentsScreenshotEnabled instead).
     */
    private fun protect() {
        val secure = state.window != null || state.clientPairing != null || state.question != null ||
            state.pairWay != null || state.phase == Phase.Live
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
        override fun status(text: String) = runOnUiThread { if (!gone) state.note = text }

        override fun note(text: String) {
            Protocol.say(text)
            runOnUiThread { if (!gone) state.audio = text.takeIf { it.startsWith("sound") } ?: state.audio }
        }

        override fun opened(waiting: Boolean, controlPossible: Boolean) = runOnUiThread {
            if (gone) return@runOnUiThread
            state.controlPossible = controlPossible
            if (waiting) {
                state.phase = Phase.Linking
                return@runOnUiThread
            }
            state.phase = Phase.Live
            state.audio = if (state.sound) "sound: encrypted, from the other device" else null
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            protect()
            goFullScreen()
        }

        override fun shape(shape: WfssDescriptor) = runOnUiThread {
            if (gone) return@runOnUiThread
            state.video = shape.width to shape.height
            // The buffer keeps the size of the picture; the zoom of the stage scales it, not the decoder.
            surfaceView?.holder?.setFixedSize(shape.width, shape.height)
            remote.pictureChanged()
            cellsChanged(shape.width, shape.height)
        }

        override fun control(state: Int, code: Int?, asking: Boolean) {
            runOnUiThread {
                if (gone) return@runOnUiThread
                val s = this@MainActivity.state
                val now = android.os.SystemClock.elapsedRealtime()
                if (asking && !s.controlAsking) {
                    s.controlAskedAt = now
                    s.controlNote = null
                }
                if (s.controlAsking && !asking) s.controlNote = controlAnswer(state, now - s.controlAskedAt, now)
                if (state == 1) s.controlNote = null
                this@MainActivity.state.controlState = state
                this@MainActivity.state.controlCode = code
                this@MainActivity.state.controlAsking = asking
            }
            // The input goes out only while control is granted (state 1).
            if (state == 1) {
                if (!remote.active) remote.attach { message -> viewer.input(message) }
            } else {
                remote.detach()
            }
        }

        override fun videoLate(late: Boolean) {
            runOnUiThread { if (!gone) state.videoLate = late }
        }

        override fun noPicture(why: String) {
            Protocol.say(why)
            runOnUiThread { if (!gone) state.noPicture = why }
        }

        override fun quality(level: Int, lossPermille: Int, rttMs: Int) = runOnUiThread {
            if (gone) return@runOnUiThread
            state.rxStats = RxStats(level, lossPermille / 10.0, rttMs)
            state.stats = "rtt $rttMs ms  loss %.1f%%".format(lossPermille / 10.0)
        }

        override fun closed(lost: Boolean, reason: String) {
            remote.detach()
            runOnUiThread {
                if (gone) return@runOnUiThread
                // What happened stays on screen until the next attempt.
                state.phase = when {
                    state.phase == Phase.Live -> if (lost) Phase.Lost else Phase.Closed
                    reason.contains("refused") || reason.contains("said no") || reason.contains("does not allow") -> Phase.Refused
                    lost -> Phase.Failed
                    else -> Phase.Idle
                }
                state.video = null
                state.stats = null
                state.rxStats = null
                state.muted = false
                state.audio = null
                state.controlPossible = false
                state.controlState = 0
                state.controlCode = null
                state.controlAsking = false
                state.controlNote = null
                state.noPicture = null
                state.videoLate = false
                state.zoom = 1f
                state.panX = 0f
                state.panY = 0f
                resetCells()
                if (reason.isNotBlank()) state.note = reason
                window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                protect()
                goFullScreen()
            }
        }
    }

    private fun watch(pair: WfssPair) {
        if (viewer.isRunning) {
            stopViewing()
            return
        }
        val display = runCatching { resources.displayMetrics }.getOrNull()
        val longest = display?.let { maxOf(it.widthPixels, it.heightPixels) } ?: 1920
        state.current = pair
        state.controlNote = null
        state.zoom = 1f
        state.panX = 0f
        state.panY = 0f
        state.controlPauseUntil = controlPause[pair.id] ?: 0L
        state.noPicture = null
        resetCells()
        // Wide enough for a row of screens (One each), so that the own one stays sharp (CellMemory.wishWidth).
        val wide = CellMemory.wishWidth(this, pair.id, longest)
        if (!viewer.start(pair.id, Viewer.Wishes(sound = state.sound, control = state.wantsInput, maxWidth = wide, maxHeight = longest, soundDelay = state.soundDelay))) {
            status("watching needs WFSS: ${Protocol.error ?: "not ready"}")
            return
        }
        state.phase = Phase.Looking
        status("looking for ${pair.name.ifEmpty { "the device" }} on this network")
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
                    if (state.controlPossible && !state.controlling) remote.explainDead()
                    target.performClick()
                }
                true
            }
        }
    }

    /** The touch surface over the picture: the trackpad, a mouse, and the explanation while only watching. */
    private fun adoptTouch(view: View) {
        touchLayer = view
        remote.useLayer(view)
        view.setOnGenericMotionListener { target, event -> remote.active && remote.onGeneric(target, event) }
        view.setOnTouchListener { target, event ->
            if (remote.active) {
                remote.onTouch(target, event)
            } else {
                remote.onWatchTouch(event)
                if (event.actionMasked == MotionEvent.ACTION_UP) {
                    if (state.controlPossible && !state.controlling && state.zoom <= 1f) remote.explainDead()
                    target.performClick()
                }
                true
            }
        }
    }

    // Activity.dispatchKeyEvent is public API of Android; androidx.core's
    // ComponentActivity overrides it with @RestrictTo, which lint reports on
    // every override (a known false positive): the call below is the platform's.
    @SuppressLint("RestrictedApi")
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (::remote.isInitialized && remote.active && !state.overlayOpen && remote.onPhysicalKey(event)) return true
        return super.dispatchKeyEvent(event)
    }

    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        val view = touchLayer
        if (::remote.isInitialized && view != null && remote.active && PhysicalInput.fromMouse(event)) {
            val copy = MotionEvent.obtain(event)
            try {
                val at = IntArray(2)
                view.getLocationInWindow(at)
                copy.offsetLocation(-at[0].toFloat(), -at[1].toFloat())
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
     * surface at the next keyframe.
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
        // Under the notch too (Android 9 and later; before, there is no such choice).
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
    }

    private fun status(text: String) = runOnUiThread { if (!gone) state.note = text }

    // ------------------------------------------------------------------
    // Lifecycle
    // ------------------------------------------------------------------

    override fun onStart() {
        super.onStart()
        state.systemCalm = animationsOff()
        Protocol.refreshLinks()
        sync()
        ticker.removeCallbacks(tick)
        ticker.postDelayed(tick, TICK_MS)
    }

    override fun onStop() {
        super.onStop()
        ticker.removeCallbacks(tick)
        // The devices that show a PIN are listened to only while the person looks for one.
        if (state.pairWay == PairWay.Pin) {
            state.pairWay = null
            Protocol.stopBeacons()
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) goFullScreen()
    }

    override fun onDestroy() {
        gone = true
        if (Protocol.listener === listener) Protocol.listener = null
        if (Cast.listener === listener) Cast.listener = null
        Protocol.onGuestPaired = null
        viewer.stop()
        remote.detach()
        ticker.removeCallbacksAndMessages(null)
        super.onDestroy()
    }

    private companion object {
        const val TICK_MS = 1_000L
    }
}
