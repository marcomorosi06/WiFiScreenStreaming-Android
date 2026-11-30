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

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.cuscus.wifiscreenstreaming.PairRequest
import com.cuscus.wifiscreenstreaming.WatchRequest

/*
 * Module: ui/state (Android)
 *
 * Everything the screens show, written on the main thread only. It lives
 * in memory: transmitters found or typed are forgotten when the
 * application closes, and nothing here is saved except the settings the
 * activity writes on purpose.
 */

/**
 * Where watching another device stands. Failed, Refused, Lost and Closed stay
 * on screen until the next attempt, so the person can read what happened.
 */
enum class Phase {
    Idle,
    Looking,
    Linking,
    Live,
    /** The connection never opened: unreachable, or broken during the handshake. */
    Failed,
    /** The other device did not prove to be a paired one: nothing was opened. */
    Refused,
    /** An open session broke. */
    Lost,
    /** An open session ended normally, from either side. */
    Closed
}

/** The two halves of the home screen. */
enum class Mode { Receive, Send }

/** What the receiver measures, for the stage: the dot, the tiles and the chips. */
data class RxStats(
    val fps: Int,
    val mbps: Double,
    val rttMs: Long?,
    val lossPercent: Double,
    val behindMs: Int,
    val frozen: Boolean,
    val starved: Boolean,
    val paused: Boolean
) {
    /** 0 smooth, 1 struggling a little, 2 waiting or too slow. */
    val level: Int
        get() = when {
            frozen || starved || lossPercent > 5.0 -> 2
            lossPercent > 1.0 || (rttMs ?: 0L) > 120L || behindMs > 100 -> 1
            else -> 0
        }
}

/** What the sharing service measures, for the tiles of the send side. */
data class CastStats(
    val width: Int,
    val height: Int,
    val fps: Int,
    val codec: String,
    val mbps: Double,
    val rttMs: Int,
    val starved: Boolean
)

enum class Pointer { Tap, Trackpad }

data class Machine(
    val name: String,
    val host: String,
    val port: Int,
    val paired: Boolean = false,
    /** Typed by hand in this run: kept in the list (in memory) even when it does not announce itself. */
    val remembered: Boolean = false,
    val online: Boolean = false
) {
    val address: String get() = "$host:$port"
}

class HomeState {

    val machines = mutableStateListOf<Machine>()

    var phase by mutableStateOf(Phase.Idle)
    var current by mutableStateOf<Machine?>(null)
    var note by mutableStateOf("Nothing connected")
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

    var pinAsk by mutableStateOf<PinAsk?>(null)
    var sasAsk by mutableStateOf<SasAsk?>(null)
    var stats by mutableStateOf<String?>(null)
    var rxStats by mutableStateOf<RxStats?>(null)
    /** The sound of this session is muted here. Per session, never saved. */
    var muted by mutableStateOf(false)
    var manualOpen by mutableStateOf(false)
    var manualHost by mutableStateOf("")
    var manualPort by mutableStateOf("5000")
    var wantsInput by mutableStateOf(false)
    var controlOnly by mutableStateOf(false)

    /** Why the last connection was not opened, while the person decides what to do. */
    var viewRefusal by mutableStateOf<ViewRefusal?>(null)

    // The session being watched.
    var verified by mutableStateOf(false)
    var sas by mutableStateOf<String?>(null)
    var refusal by mutableStateOf<String?>(null)
    /** This session has no picture: the stage shows the touchpad. Per session, never saved. */
    var padOnly by mutableStateOf(false)
    var sound by mutableStateOf(true)
    var neverCompress by mutableStateOf(false)
    var rxProfile by mutableStateOf("")

    // This device.
    var deviceName by mutableStateOf("")

    // Sharing this screen.
    var castRunning by mutableStateOf(false)
    var castAddresses by mutableStateOf<List<String>>(emptyList())
    var castPort by mutableStateOf(5000)
    var castViewer by mutableStateOf<String?>(null)
    var castViewerVerified by mutableStateOf(false)
    var castLive by mutableStateOf<CastStats?>(null)
    var castNote by mutableStateOf("")
    var castPin by mutableStateOf<String?>(null)
    /** When the pairing window closes by itself (System.currentTimeMillis), 0 when none is open. */
    var castPinClosesAt by mutableStateOf(0L)
    var castSas by mutableStateOf<String?>(null)
    var watchAsk by mutableStateOf<WatchRequest?>(null)
    var deviceAsk by mutableStateOf<PairRequest?>(null)
    var txWatch by mutableStateOf("ask")
    var txSound by mutableStateOf(false)
    var txSoundOpen by mutableStateOf(false)
    var txHevc by mutableStateOf(false)
    var txProfile by mutableStateOf("smooth")
    var txPort by mutableStateOf(5000)

    // What is stored, for the privacy section.
    var stored by mutableStateOf<List<Pair<String, Boolean>>>(emptyList())
    var pairedTransmitters by mutableStateOf(0)
    var pairedReceivers by mutableStateOf(0)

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

    val looking: Boolean get() = phase == Phase.Looking
    val busy: Boolean get() = phase == Phase.Looking || phase == Phase.Linking
    val calm: Boolean get() = calmMotion || systemCalm

    val headline: String
        get() = when (phase) {
            Phase.Idle -> "Ready when you are"
            Phase.Looking -> "Looking around"
            Phase.Linking -> "Reaching ${current?.name ?: "the other device"}"
            Phase.Live -> current?.name ?: "Streaming"
            Phase.Failed -> "Could not connect"
            Phase.Refused -> "Not verified"
            Phase.Lost -> "Connection lost"
            Phase.Closed -> "Session ended"
        }

    /** The send side's own headline. */
    val castHeadline: String
        get() = when {
            !castRunning -> "Share this screen"
            watchAsk != null -> "Someone asks to watch"
            castSas != null -> "Compare the code"
            castPin != null -> "Pairing is open"
            castViewer != null -> "${castViewer} is watching"
            else -> "Waiting for a viewer"
        }

    companion object {

        fun demo(): HomeState = HomeState().apply {
            machines += Machine("Computer", "192.168.1.174", 5000, remembered = true)
            machines += Machine("Studio", "192.168.1.42", 5000, remembered = true)
            machines += Machine("Laptop", "192.168.1.98", 5000)
            note = "3 machines"
        }
    }
}
