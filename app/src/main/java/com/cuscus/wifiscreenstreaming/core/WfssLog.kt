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
package com.cuscus.wifiscreenstreaming.core

/*
 * Module: core/log
 *
 * The technical log, for whoever is looking into a problem. Off unless the
 * person turns it on (Settings, or --debug on the desktop), and then it
 * goes only to the console of this run: the terminal on a PC, logcat on
 * Android. Never to a file, and nothing is kept once the program ends.
 *
 * What it says: counts, sizes, timings, states, codec names, local
 * addresses and ports. What it never says: anything of the picture, the
 * sound or what is typed, keys, PINs, verification codes or fingerprints.
 * Whoever adds a line keeps to that.
 *
 * The message is built only when the log is on: a lambda, so that a
 * session that does not log pays nothing for it.
 */
object WfssLog {

    /** Where the lines go; null while the log is off. Set by the platform. */
    @Volatile
    var sink: ((String) -> Unit)? = null

    val on: Boolean get() = sink != null

    private val startNs = System.nanoTime()

    /** One line, with the seconds since the program started and the part that wrote it. */
    fun d(tag: String, message: () -> String) {
        val out = sink ?: return
        val seconds = (System.nanoTime() - startNs) / 1_000_000L / 1000.0
        runCatching { out("%9.3f [%s] %s".format(seconds, tag, message())) }
    }
}

/**
 * Counts things and times one step over a period, for a summary line each
 * period instead of a line per frame. Used by one thread at a time.
 */
class WfssMeter {
    private var count = 0L
    private var totalNs = 0L
    private var maxNs = 0L

    fun add(ns: Long) {
        count++
        totalNs += ns
        if (ns > maxNs) maxNs = ns
    }

    /** "n, avg x ms, max y ms" for the period, and starts a new one. */
    fun take(): String {
        val text = if (count == 0L) "0" else "%d, avg %.1f ms, max %.1f ms".format(count, totalNs / count / 1e6, maxNs / 1e6)
        count = 0
        totalNs = 0
        maxNs = 0
        return text
    }
}
