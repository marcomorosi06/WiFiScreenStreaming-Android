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
import android.net.wifi.WifiManager
import android.os.Build
import com.cuscus.wifiscreenstreaming.core.WfssLog

/*
 * Module: app/wifi (Android)
 *
 * Keeps the Wi-Fi radio out of power save while a session runs, sharing or
 * watching. In power save the access point holds what comes for this
 * device and hands it over in bursts, a few times a second: the reports of
 * the receiver arrive late and all at once, the transmitter reads that as
 * a congested network and slows down, and the picture comes in jerks.
 *
 * Held only for the length of a session, never while waiting, because it
 * costs battery. Nothing leaves the device because of it: it changes how
 * the radio sleeps, not where anything goes.
 *  - Android 10 and later: the low-latency lock (the system honours it
 *    while the application is in the foreground);
 *  - the high-performance lock as well, which older versions honour and
 *    newer ones ignore.
 */
class WifiAwake(context: Context, private val tag: String) {

    private val wifi = context.applicationContext.getSystemService(WifiManager::class.java)
    private val locks = ArrayList<WifiManager.WifiLock>()

    @Synchronized
    fun hold() {
        val manager = wifi ?: return
        if (locks.isNotEmpty()) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            runCatching { manager.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "wfss:$tag-low-latency") }
                .getOrNull()?.let { locks += it }
        }
        @Suppress("DEPRECATION")
        runCatching { manager.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "wfss:$tag-high-perf") }
            .getOrNull()?.let { locks += it }
        for (lock in locks) {
            runCatching {
                lock.setReferenceCounted(false)
                lock.acquire()
            }
        }
        WfssLog.d("wifi") { "$tag: power save off for the session (${locks.count { it.isHeld }} of ${locks.size} locks held)" }
    }

    @Synchronized
    fun release() {
        if (locks.isEmpty()) return
        for (lock in locks) runCatching { if (lock.isHeld) lock.release() }
        locks.clear()
        WfssLog.d("wifi") { "$tag: power save allowed again" }
    }
}
