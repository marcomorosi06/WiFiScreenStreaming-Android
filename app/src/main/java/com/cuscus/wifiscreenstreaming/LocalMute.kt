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

import android.content.Context
import android.media.AudioManager

/*
 * Module: app/local-mute (Android)
 *
 * While this device sends its sound, its own speakers are silenced, as
 * WiFi Audio Streaming does: the media volume goes to zero, and goes back
 * to what it was when the sound stops. The capture of what the device
 * plays is taken before the volume, so the sound that travels is whole.
 *
 * The volume to give back is also written to the settings, so that a
 * process that dies while the sound is out still gives it back at the next
 * start (restoreAfterCrash). It is a number from 0 to the maximum of the
 * media stream, nothing else.
 */
object LocalMute {

    private const val SAVED = "mutedMediaVolume"
    private const val SETTING = "muteWhileSending"

    @Volatile
    private var saved: Int? = null

    /** The setting: on unless the person turned it off. */
    fun wanted(context: Context): Boolean =
        context.getSharedPreferences("wss", Context.MODE_PRIVATE).getBoolean(SETTING, true)

    @Synchronized
    fun mute(context: Context) {
        if (saved != null || !wanted(context)) return
        val audio = context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return
        runCatching {
            val now = audio.getStreamVolume(AudioManager.STREAM_MUSIC)
            context.getSharedPreferences("wss", Context.MODE_PRIVATE).edit().putInt(SAVED, now).commit()
            saved = now
            audio.setStreamVolume(AudioManager.STREAM_MUSIC, 0, 0)
        }
    }

    @Synchronized
    fun restore(context: Context) {
        val volume = saved ?: return
        saved = null
        give(context, volume)
    }

    /** A volume left at zero by a process that ended while the sound was out. */
    @Synchronized
    fun restoreAfterCrash(context: Context) {
        if (saved != null) return
        val p = context.getSharedPreferences("wss", Context.MODE_PRIVATE)
        if (!p.contains(SAVED)) return
        give(context, p.getInt(SAVED, 0))
    }

    private fun give(context: Context, volume: Int) {
        val audio = context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
        runCatching {
            // Only if it is still zero: a volume the person changed meanwhile is theirs.
            if (audio != null && audio.getStreamVolume(AudioManager.STREAM_MUSIC) == 0) {
                audio.setStreamVolume(AudioManager.STREAM_MUSIC, volume, 0)
            }
        }
        context.getSharedPreferences("wss", Context.MODE_PRIVATE).edit().remove(SAVED).commit()
    }
}
