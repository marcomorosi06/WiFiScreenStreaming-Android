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
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import com.cuscus.wifiscreenstreaming.core.MosaicView

/*
 * Module: app/cells (Android)
 *
 * What this device keeps about One each, per paired PC (core/MosaicView):
 * the largest row of screens seen, and the rows for which the person
 * chose the whole picture. A few characters under
 * "cells.<id of the pair>" in the private preferences of the app; nothing
 * that names the PC. Forgotten when the pair goes, and by Erase everything.
 */
object CellMemory {

    private const val PREFIX = "cells."

    private fun prefs(context: Context) = context.getSharedPreferences("wss", Context.MODE_PRIVATE)

    fun get(context: Context, pair: Int): MosaicView.Memory =
        MosaicView.Memory.parse(prefs(context).getString(PREFIX + pair, null))

    fun put(context: Context, pair: Int, memory: MosaicView.Memory) {
        val p = prefs(context)
        if (memory.largest <= 1 && memory.whole.isEmpty()) {
            if (p.contains(PREFIX + pair)) p.edit().remove(PREFIX + pair).apply()
        } else {
            p.edit().putString(PREFIX + pair, memory.format()).apply()
        }
    }

    /** Forgets the PCs that are no longer paired. */
    fun prune(context: Context, pairs: Collection<Int>) {
        val p = prefs(context)
        val gone = p.all.keys.filter { it.startsWith(PREFIX) && it.removePrefix(PREFIX).toIntOrNull() !in pairs }
        if (gone.isNotEmpty()) p.edit().apply { gone.forEach { remove(it) } }.apply()
    }

    /**
     * The widest picture the H.264 decoder of this device takes, preferring
     * the hardware ones: the most a session may ask for when a row of
     * screens is expected.
     */
    val decoderMaxWidth: Int by lazy {
        val infos = runCatching { MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos }.getOrDefault(emptyArray())
        val decoders = infos.filter { info -> !info.isEncoder && info.supportedTypes.any { it.equals(MediaFormat.MIMETYPE_VIDEO_AVC, ignoreCase = true) } }
        val preferred = if (Build.VERSION.SDK_INT >= 29) decoders.filter { it.isHardwareAccelerated }.ifEmpty { decoders } else decoders
        val widest = preferred.maxOfOrNull { info ->
            runCatching { info.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC).videoCapabilities?.supportedWidths?.upper ?: 0 }.getOrDefault(0)
        } ?: 0
        if (widest <= 0) 1920 else widest.coerceIn(1920, 8192)
    }

    /**
     * The widest picture to ask for: up to 4096 (where hardware H.264
     * encoders stop) within the decoder, from the first session. The host
     * takes the smallest wish of all the viewers, and a PC in One each
     * sends its screens side by side: asking only for the width of this
     * screen made every screen of the row arrive at half its size. The
     * height stays the longest side, so a single screen is no larger than
     * before unless it is wider than this screen (a 4K PC can now send 4K).
     */
    @Suppress("UNUSED_PARAMETER")
    fun wishWidth(context: Context, pair: Int, longest: Int): Int =
        minOf(decoderMaxWidth, WIDE).coerceAtLeast(longest)

    private const val WIDE = 4096
}
