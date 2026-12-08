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
package com.cuscus.wifiscreenstreaming.ui

import com.cuscus.wifiscreenstreaming.input.PadSettings

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.cuscus.wifiscreenstreaming.Asked
import com.cuscus.wifiscreenstreaming.ClientPairing
import com.cuscus.wifiscreenstreaming.PairWindow
import com.cuscus.wifiscreenstreaming.core.MosaicView
import com.cuscus.wifiscreenstreaming.core.WfssBeacon
import com.cuscus.wifiscreenstreaming.core.WfssPair
import com.cuscus.wifiscreenstreaming.core.WfssViewer

/*
 * Module: ui/state (Android)
 *
 * Everything the screens show, written on the main thread only. It lives
 * in memory: the pairs are read from the native host (the archive of WFSS
 * is the only place they are kept), and nothing here is saved except the
 * settings the activity writes on purpose.
 */

/** The sound kept ready before the speakers when watching, in milliseconds. */
const val SOUND_DELAY_DEFAULT = 80
val SOUND_DELAYS = listOf(20, 40, 80, 150, 250)

/**
 * Where watching another device stands. Failed, Refused, Lost and Closed stay
 * on screen until the next attempt, so the person can read what happened.
 */
enum class Phase {
    Idle,
    /** The probes of WFAS v3 look for the paired device on this network. */
    Looking,
    /** Found: the session waits for the yes of the person on the other device. */
    Linking,
    Live,
    /** The device was not found, or the session could not be opened. */
    Failed,
    /** The other device said no. */
    Refused,
    /** An open session broke. */
    Lost,
    /** An open session ended normally, from either side. */
    Closed
}

/** The two halves of the home screen. */
enum class Mode { Receive, Send }

/** How this device pairs as the side that types: the code of the other one, or its PIN. */
enum class PairWay { Code, Pin }

/** What the receiver measures, for the stage: the dot and the tiles. */
data class RxStats(
    val level: Int,
    val lossPercent: Double,
    val rttMs: Int
)

/** What the sharing service sends, for the tiles of the send side. */
data class CastStats(
    val width: Int,
    val height: Int,
    val fps: Int,
    val mbps: Double
)

enum class Pointer { Tap, Trackpad }

class HomeState {

    var phase by mutableStateOf(Phase.Idle)
    /** The pair being watched (or last watched), by its name here. */
    var current by mutableStateOf<WfssPair?>(null)
    var note by mutableStateOf("")
    /** The events of this run, newest last, for Settings > Diagnostics. In memory only. */
    var events by mutableStateOf<List<String>>(emptyList())
    var booting by mutableStateOf(true)
    var settingsOpen by mutableStateOf(false)
    var dynamicColour by mutableStateOf(true)
    var debug by mutableStateOf(false)
    var techLog by mutableStateOf(false)
    var haptics by mutableStateOf(true)
    /** Fewer bounces and slower decorations: the setting, or Android's animations turned off. */
    var calmMotion by mutableStateOf(false)
    var systemCalm by mutableStateOf(false)
    var helpOpen by mutableStateOf(false)

    /** Which half of the home screen is shown. In memory only. */
    var mode by mutableStateOf(Mode.Receive)

    // WFSS, from the native host.
    var protocolError by mutableStateOf<String?>(null)
    var protocolReady by mutableStateOf(false)
    var pairs by mutableStateOf<List<WfssPair>>(emptyList())
    var forgetAsked by mutableStateOf<Int?>(null)

    // Watching (R).
    /** The way of pairing open on the receive side, or null. */
    var pairWay by mutableStateOf<PairWay?>(null)
    var beacons by mutableStateOf<List<WfssBeacon>>(emptyList())
    var clientPairing by mutableStateOf<ClientPairing?>(null)
    var stats by mutableStateOf<String?>(null)
    var rxStats by mutableStateOf<RxStats?>(null)
    /** The sound of this session is muted here. Per session, never saved. */
    var muted by mutableStateOf(false)
    var wantsInput by mutableStateOf(false)
    var sound by mutableStateOf(true)

    /** Watching: control is asked by itself when the picture opens and after it expired (Viewer). */
    var controlByItself by mutableStateOf(false)
    /** Milliseconds of sound kept ready before the speakers (SOUND_DELAYS). */
    var soundDelay by mutableStateOf(SOUND_DELAY_DEFAULT)
    /** The other device may grant control in this session (bit 2 of the flows). */
    var controlPossible by mutableStateOf(false)
    /** CONTROL_STATE (section 29.2): 1 while this device controls. */
    var controlState by mutableStateOf(0)
    /** The three digits of a request of control while it waits (section 31.2). */
    var controlCode by mutableStateOf<Int?>(null)
    var controlAsking by mutableStateOf(false)
    /** When the request of control now waiting was sent (elapsedRealtime, ms). */
    var controlAskedAt by mutableStateOf(0L)
    /** What came of the last request of control, in words; null after a grant or a new request. */
    var controlNote by mutableStateOf<String?>(null)
    /**
     * Until when the other device most likely refuses the requests of
     * control of this pair at once (section 31.4: 60 s after a no, 10
     * minutes after three in 10 minutes), as counted here (elapsedRealtime).
     */
    var controlPauseUntil by mutableStateOf(0L)
    /** Never true any more: control needs the picture (section 9). Kept for the touchpad of the stage. */
    var padOnly by mutableStateOf(false)
    /** Why this session has no picture, when the other device sends none. */
    var noPicture by mutableStateOf<String?>(null)

    // This device.
    var deviceName by mutableStateOf("")

    // Sharing this screen (T).
    var castRunning by mutableStateOf(false)
    var castAddresses by mutableStateOf<List<String>>(emptyList())
    var castLive by mutableStateOf<CastStats?>(null)
    /** A problem with sharing, in words for the person; the technical events are in Settings > Diagnostics. */
    var castNote by mutableStateOf("")
    /** Where the sound of this device is while sharing, in words (Cast.soundNote). */
    var castSound by mutableStateOf("")
    var window by mutableStateOf<PairWindow?>(null)
    var question by mutableStateOf<Asked?>(null)
    var viewers by mutableStateOf<List<WfssViewer>>(emptyList())
    var paused by mutableStateOf<Map<Int, Long>>(emptyMap())
    var txSound by mutableStateOf(false)
    /** The speakers of this device are silent while its sound is sent. */
    var muteWhileSending by mutableStateOf(true)

    // What is stored, for the privacy section: path, what it holds, present.
    var stored by mutableStateOf<List<Triple<String, String, Boolean>>>(emptyList())

    var video by mutableStateOf<Pair<Int, Int>?>(null)
    var geometry by mutableStateOf<String?>(null)
    var audio by mutableStateOf<String?>(null)
    var inputLive by mutableStateOf(false)
    var pointer by mutableStateOf(Pointer.Tap)
    var keyboardOpen by mutableStateOf(false)
    var barAtTop by mutableStateOf(false)
    var barExpanded by mutableStateOf(false)
    var barX by mutableStateOf(0.04f)
    var barY by mutableStateOf(0.94f)
    var overlayOpen by mutableStateOf(false)
    /** The zoom of the picture on this device (input/StageZoom): 1 to 4, and its pan in pixels. */
    var zoom by mutableStateOf(1f)
    var panX by mutableStateOf(0f)
    var panY by mutableStateOf(0f)
    /** While controlling, the picture is late and commands are paused (section 35). */
    var videoLate by mutableStateOf(false)

    // One each (core/MosaicView): the other device gives every device a
    // screen of its own, all in one picture. In memory, per session.
    /** The cells of the picture: 1 when it is not a row of screens. */
    var cells by mutableStateOf(1)
    /** The cell that is this device's, -1 until it is known. */
    var ownCell by mutableStateOf(-1)
    /** What the person chose instead: null the own cell, -1 the whole picture. */
    var cellChoice by mutableStateOf<Int?>(null)
    /** The own cell is being found: the shape of the picture has to stay the same for a moment. */
    var cellSettling by mutableStateOf(false)
    /** The overview of every cell is open, to pick one. */
    var cellPicker by mutableStateOf(false)

    /** The cell shown now, or -1 for the whole picture. */
    val shownCell: Int
        get() {
            if (cells < 2 || cellPicker) return -1
            val c = cellChoice ?: ownCell
            return if (c in 0 until cells) c else -1
        }

    /** The part of the picture shown: left, top, right, bottom, as fractions. */
    val crop: FloatArray get() = MosaicView.crop(cells, shownCell)
    /** Modifiers armed on the row of keys: they apply to the next key, then let go. */
    var modifiers by mutableStateOf<Set<Int>>(emptySet())
    /** How the touch surface behaves while controlling. */
    var pad by mutableStateOf(PadSettings())

    val looking: Boolean get() = phase == Phase.Looking
    val busy: Boolean get() = phase == Phase.Looking || phase == Phase.Linking
    val calm: Boolean get() = calmMotion || systemCalm
    val watching: Boolean get() = phase == Phase.Looking || phase == Phase.Linking || phase == Phase.Live
    val controlling: Boolean get() = controlState == 1
    val admitted: List<WfssViewer> get() = viewers.filter { it.admitted }

    val headline: String
        get() = when (phase) {
            Phase.Idle -> if (pairs.isEmpty()) "Pair a device first" else "Choose a device to watch"
            Phase.Looking -> "Looking for ${current?.name?.ifEmpty { null } ?: "the other device"}"
            Phase.Linking -> "Waiting for a yes"
            Phase.Live -> current?.name?.ifEmpty { null } ?: "Streaming"
            Phase.Failed -> "Could not connect"
            Phase.Refused -> "The other device said no"
            Phase.Lost -> "Connection lost"
            Phase.Closed -> "Session ended"
        }

    /** The send side's own headline. */
    val castHeadline: String
        get() = when {
            !castRunning -> "Share this screen"
            question != null -> "Someone asks"
            window != null -> "Pairing is open"
            admitted.isNotEmpty() -> if (admitted.size == 1) "${admitted[0].name.ifEmpty { "A guest" }} is watching" else "${admitted.size} devices are watching"
            else -> "Waiting for a viewer"
        }

    companion object {

        fun demo(): HomeState = HomeState().apply {
            note = "Nothing connected"
        }
    }
}
