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
import android.os.Build
import android.util.Log
import com.cuscus.wifiscreenstreaming.core.WfssLog

/*
 * Module: app/techlog (Android)
 *
 * The technical log (core/WfssLog) on this device: off unless the person
 * turns it on in the settings, and then only to logcat, the in-memory log
 * of the system that a computer reads over USB (adb logcat -s WFSS). Never
 * to a file. Logcat is a ring buffer: the lines go away as new ones come,
 * and with every reboot. What a line may and may not say is in WfssLog.
 */
object TechLog {

    const val PREFERENCE = "techLog"
    private const val TAG = "WFSS"

    /** Reads the setting: used by the activity and by the sharing service, whichever starts first. */
    fun load(context: Context) {
        apply(context.getSharedPreferences("wss", Context.MODE_PRIVATE).getBoolean(PREFERENCE, false))
    }

    fun apply(on: Boolean) {
        if (on == WfssLog.on) return
        WfssLog.sink = if (on) ({ line -> Log.d(TAG, line) }) else null
        if (on) WfssLog.d("debug") { "technical log on: Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT}), ${Build.MANUFACTURER} ${Build.MODEL}" }
    }
}
