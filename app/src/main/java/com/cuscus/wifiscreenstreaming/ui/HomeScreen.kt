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

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.cuscus.wifiscreenstreaming.core.WfssBeacon
import com.cuscus.wifiscreenstreaming.core.WfssPair
import com.cuscus.wifiscreenstreaming.core.WfssViewer
import com.cuscus.wifiscreenstreaming.ui.theme.WiFiScreenStreamingTheme

/*
 * Module: ui/home (Android)
 *
 * The home screen: the state on top, the switch between Receive and Send,
 * and the half that was chosen. The settings open over it as a page of
 * their own and close with Back. Nothing here keeps anything: the activity
 * owns the state and writes the settings.
 */

class HomeActions(
    // Watching another device (R).
    val watch: (WfssPair) -> Unit = {},
    /** Stops the session being opened (looking, waiting for the yes) or watched. */
    val stopWatching: () -> Unit = {},
    val pairWay: (PairWay?) -> Unit = {},
    val pairWithCode: (String, Boolean) -> Unit = { _, _ -> },
    val pairWithPin: (WfssBeacon, String, Boolean) -> Unit = { _, _, _ -> },
    val confirmPairCode: (Boolean) -> Unit = {},
    val cancelPairing: () -> Unit = {},
    val wantsInput: (Boolean) -> Unit = {},
    val settings: (Boolean) -> Unit = {},
    val dynamicColour: (Boolean) -> Unit = {},
    val debug: (Boolean) -> Unit = {},
    val techLog: (Boolean) -> Unit = {},
    val haptics: (Boolean) -> Unit = {},
    // Sharing this screen (T).
    val share: () -> Unit = {},
    val stopShare: () -> Unit = {},
    val openPairing: (Boolean) -> Unit = {},
    val closePairing: () -> Unit = {},
    val kick: (WfssViewer) -> Unit = {},
    val reaccept: (Int) -> Unit = {},
    // The pairs.
    val rename: (WfssPair, String) -> Unit = { _, _ -> },
    val remove: (WfssPair) -> Unit = {},
    val screenPermission: (WfssPair, Int) -> Unit = { _, _ -> },
    /** A setting by its key, written to the settings and to the state at once. */
    val setting: (String, Any) -> Unit = { _, _ -> },
    val eraseAll: () -> Unit = {}
)

@Composable
fun HomeScreen(state: HomeState, actions: HomeActions) {
    BackHandler(enabled = state.settingsOpen) { actions.settings(false) }
    val travel = Motion.slowSpatial<IntOffset>()

    // A Surface, not a plain background: it also sets the colour of every text
    // that does not choose its own (onBackground), in the light and the dark theme.
    Surface(
        modifier = Modifier.fillMaxSize(),
        color = MaterialTheme.colorScheme.background,
        contentColor = MaterialTheme.colorScheme.onBackground
    ) {
        AnimatedContent(
            targetState = state.settingsOpen,
            transitionSpec = {
                if (targetState) {
                    (slideInHorizontally(travel) { it / 3 } + fadeIn(Motion.slowEffects())) togetherWith
                        (scaleOut(Motion.slowEffects(), targetScale = 0.94f) + fadeOut(Motion.defaultEffects()))
                } else {
                    (scaleIn(Motion.slowEffects(), initialScale = 0.94f) + fadeIn(Motion.slowEffects())) togetherWith
                        (slideOutHorizontally(travel) { it / 3 } + fadeOut(Motion.defaultEffects()))
                }
            },
            label = "page"
        ) { settings ->
            if (settings) SettingsScreen(state, actions) else Home(state, actions)
        }
    }
}

@Composable
private fun Home(state: HomeState, actions: HomeActions) {
    val sideways = Motion.defaultSpatial<IntOffset>()
    Column(
        modifier = Modifier
            .fillMaxSize()
            .safeDrawingPadding()
            .verticalScroll(rememberScrollState())
            .padding(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 32.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        TopRow(state, actions)

        val status = Statuses.of(state)
        val send = state.mode == Mode.Send
        StatusHero(
            status = status,
            headline = if (send) state.castHeadline else state.headline,
            note = if (send) sendNote(state) else receiveNote(state)
        )

        ModeSwitch(mode = state.mode, sharing = state.castRunning, onMode = { state.mode = it })

        AnimatedContent(
            targetState = state.mode,
            transitionSpec = {
                // The new half comes from the side of its tab.
                val direction = if (targetState == Mode.Send) 1 else -1
                (slideInHorizontally(sideways) { direction * it / 4 } + fadeIn(Motion.defaultEffects())) togetherWith
                    (slideOutHorizontally(sideways) { -direction * it / 4 } + fadeOut(Motion.fastEffects())) using
                    SizeTransform(clip = false)
            },
            label = "half"
        ) { mode ->
            when (mode) {
                Mode.Receive -> ReceivePane(state, actions)
                Mode.Send -> SendPane(state, actions)
            }
        }
    }
}

/** The line under the headline on the send side. */
/**
 * What the receiving side says under its headline: in words for the
 * person. The technical events (keys, protocol, codecs) are in Settings >
 * Diagnostics, never here.
 */
private fun receiveNote(state: HomeState): String = when (state.phase) {
    Phase.Idle -> when {
        state.protocolError != null -> "Something does not work on this device: Settings > Diagnostics says what."
        state.pairs.isEmpty() -> "Pair a PC or a device first: with a code, or with a PIN."
        else -> "Pick a device to watch its screen."
    }
    Phase.Live -> ""
    // Looking, waiting for the yes, and why a session ended: said by the session itself, in plain words.
    else -> state.note.replaceFirstChar { it.uppercase() }
}

private fun sendNote(state: HomeState): String = when {
    !state.castRunning -> "Show this screen on a paired PC or device of the local network."
    state.admitted.isNotEmpty() -> "Paired, encrypted. They can watch, nothing else."
    state.castAddresses.isEmpty() -> "No local network right now"
    else -> "Only paired devices can ask to watch."
}

@Composable
private fun TopRow(state: HomeState, actions: HomeActions) {
    val touch = rememberAppHaptics()
    val interaction = remember { MutableInteractionSource() }
    val press by rememberPressScale(interaction, 0.88f)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 12.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = "WiFi Screen Streaming",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onSurface
            )
        }
        FilledTonalIconButton(
            onClick = { touch.tap(); actions.settings(true) },
            interactionSource = interaction,
            modifier = Modifier.graphicsLayer {
                scaleX = press
                scaleY = press
                rotationZ = (1f - press) * 240f
            }
        ) {
            Icon(imageVector = Icons.Rounded.Settings, contentDescription = "Settings")
        }
    }
}

@Preview(showBackground = true, widthDp = 420, heightDp = 900)
@Composable
private fun HomePreview() {
    WiFiScreenStreamingTheme(dynamic = false) {
        HomeScreen(HomeState.demo(), HomeActions())
    }
}

@Preview(showBackground = true, widthDp = 420, heightDp = 900)
@Composable
private fun HomeSendPreview() {
    val state = HomeState.demo().apply {
        mode = Mode.Send
        castRunning = true
        castAddresses = listOf("192.168.1.30")
        castLive = CastStats(1920, 1080, 60, 5.6)
    }
    WiFiScreenStreamingTheme(dynamic = false) {
        HomeScreen(state, HomeActions())
    }
}

@Preview(showBackground = true, widthDp = 420, heightDp = 900)
@Composable
private fun SettingsPreview() {
    val state = HomeState.demo().apply { settingsOpen = true }
    WiFiScreenStreamingTheme(dynamic = false) {
        HomeScreen(state, HomeActions())
    }
}
