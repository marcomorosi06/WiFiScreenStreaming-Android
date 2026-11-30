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

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * Round trip of the media channel, from the echo in every REPORT:
 * now - echo - hold.
 */
class WfssRtt {

    @Volatile
    var smoothedUs = 20_000L
        private set

    private var samples = 0

    fun onReport(report: WfssReport, now32: Long) {
        val sample = Bytes.diff32(now32, report.echo) - report.hold * 100L
        if (sample <= 0 || sample > 5_000_000L) return
        smoothedUs = if (samples == 0) sample else (smoothedUs * 7 + sample) / 8
        samples++
    }
}

/**
 * The bandwidth estimate of the transmitter, from the reports of the
 * receiver every 50 ms: queue delay, losses and what really arrived. It
 * belongs to the family of WebRTC's controller, in a simpler form.
 *
 *  - Down: queue delay above an adaptive threshold and growing for three
 *    reports, or losses above 10%: target = 85% of what arrived, at once.
 *  - Hold: losses between 2% and 10% without growing delay are radio
 *    losses, not congestion; retransmission takes care of them.
 *  - Up: delay below half the threshold and losses below 2% for a second:
 *    +8% a second, +2% near the level that last caused congestion.
 *  - Start: doubling every 500 ms while probes find room.
 *  - No report for 250 ms: target halved, once. For 2 s: picture paused.
 */
class WfssBwe(startBps: Long, minBps: Long, maxBps: Long, nowUs: Long) {

    enum class State { STARTUP, STEADY }

    var state = State.STARTUP
        private set

    var target: Long = 0
        private set

    var paused = false
        private set

    /** Set when reports come back after a pause; the caller clears it. */
    var resumed = false

    /** Losses of the last second or so, as a fraction. */
    var loss = 0.0
        private set

    var queueDelayUs = 0L
        private set

    private var floor = minBps
    private var ceiling = max(minBps, maxBps)

    private var lastReportUs = nowUs
    private var halved = false

    private val delays = LongArray(HISTORY)
    private var delayCount = 0
    private var delayAt = 0
    private var growing = 0
    private var previousDelay = 0L
    private var calmSinceUs = 0L
    private var lastUpUs = nowUs
    private var holdUntilUs = 0L
    private var congestedAtBps = 0L
    private var receivedBps = 0L
    private var sentBps = 0L

    private var nextProbeUs = nowUs + PROBE_FIRST_US
    private var probeEndUs = 0L
    private var probeJudgeUs = 0L
    private var probeBaseDelay = 0L
    private var probeWorst = 0L
    private var probeBackoffUs = PROBE_EVERY_US

    /** Rate to send at while a probe runs: twice the target. */
    val probeRateBps: Long get() = min(ceiling * 2, target * 2)

    init {
        target = startBps.coerceIn(floor, ceiling)
    }

    fun limits(minBps: Long, maxBps: Long) {
        floor = minBps
        ceiling = max(minBps, maxBps)
        target = target.coerceIn(floor, ceiling)
    }

    /** True while a probe is running: the sender fills up to probeRateBps with PROBE datagrams. */
    fun probing(nowUs: Long): Boolean = probeEndUs != 0L && nowUs < probeEndUs && !paused

    private fun threshold(): Long {
        if (delayCount < 4) return MIN_THRESHOLD_US
        val n = delayCount
        val values = LongArray(n) { delays[it] }
        values.sort()
        val median = values[n / 2]
        val deviations = LongArray(n) { abs(values[it] - median) }
        deviations.sort()
        val mad = deviations[n / 2]
        // 1.4826 x MAD estimates the standard deviation without being
        // inflated by the very congestion it is meant to detect.
        return max(MIN_THRESHOLD_US, (3.0 * 1.4826 * mad).toLong())
    }

    /**
     * The sender could not put out what the target allows: frames waited in
     * its own queue while it sent [managedBps]. The target comes down to a
     * little less than that, like an overuse seen by the receiver, so the
     * encoder makes no more than this side can send. Returns true when it did.
     */
    fun senderLimited(managedBps: Long, nowUs: Long): Boolean {
        if (paused || nowUs < holdUntilUs || managedBps <= 0L) return false
        val next = (managedBps * 85 / 100).coerceIn(floor, ceiling)
        if (next >= target) return false
        congestedAtBps = target
        target = next
        state = State.STEADY
        growing = 0
        calmSinceUs = 0
        holdUntilUs = nowUs + HOLD_AFTER_DOWN_US
        probeEndUs = 0
        probeBackoffUs = min(MAX_PROBE_BACKOFF_US, probeBackoffUs * 2)
        nextProbeUs = nowUs + probeBackoffUs
        return true
    }

    fun onReport(report: WfssReport, nowUs: Long, rttUs: Long, extraBps: Long, sentBps: Long) {
        val gap = nowUs - lastReportUs
        lastReportUs = nowUs
        halved = false
        this.sentBps = sentBps
        if (paused) {
            paused = false
            resumed = true
        }

        val delay = report.queueDelayUs
        queueDelayUs = delay
        delays[delayAt] = delay
        delayAt = (delayAt + 1) % HISTORY
        if (delayCount < HISTORY) delayCount++

        val total = report.received + report.lost
        // Packets lost across a silence say nothing about congestion.
        val fraction = if (total > 0 && gap < SILENCE_US) report.lost.toDouble() / total else 0.0
        // A few packets per report make single reports noisy: the rules look at the last half second.
        loss = loss * 0.9 + fraction * 0.1

        val interval = max(1, report.intervalMs)
        val arrived = report.bytes * 8L * 1000L / interval + extraBps
        receivedBps = if (receivedBps == 0L) arrived else (receivedBps * 3 + arrived) / 4

        val limit = threshold()
        growing = if (delay > limit && delay > previousDelay) growing + 1 else if (delay > limit) growing else 0
        previousDelay = delay

        if (probeEndUs != 0L) {
            probeWorst = max(probeWorst, delay)
            if (nowUs >= probeJudgeUs) judgeProbe(nowUs, limit, rttUs)
        }

        val overuse = growing >= 3 || loss > 0.10
        if (overuse && nowUs >= holdUntilUs) {
            congestedAtBps = target
            target = (receivedBps * 85 / 100).coerceIn(floor, ceiling)
            state = State.STEADY
            growing = 0
            calmSinceUs = 0
            holdUntilUs = nowUs + max(rttUs, 0L) + HOLD_AFTER_DOWN_US
            probeEndUs = 0
            probeBackoffUs = min(MAX_PROBE_BACKOFF_US, probeBackoffUs * 2)
            nextProbeUs = nowUs + probeBackoffUs
            return
        }

        val calm = delay < limit / 2 && loss < 0.02
        if (!calm) {
            calmSinceUs = 0
            return
        }
        if (calmSinceUs == 0L) calmSinceUs = nowUs
    }

    private fun judgeProbe(nowUs: Long, limit: Long, rttUs: Long) {
        val fine = probeWorst - probeBaseDelay < limit / 2 && loss < 0.02
        probeEndUs = 0
        if (fine) {
            target = if (state == State.STARTUP) {
                min(ceiling, target * 2)
            } else {
                min(ceiling, target * 3 / 2)
            }
            probeBackoffUs = PROBE_EVERY_US
            lastUpUs = nowUs
        } else {
            // A probe that fails makes the next one wait twice as long.
            state = State.STEADY
            probeBackoffUs = min(MAX_PROBE_BACKOFF_US, probeBackoffUs * 2)
        }
        nextProbeUs = nowUs + if (state == State.STARTUP) STARTUP_STEP_US else probeBackoffUs
    }

    fun tick(nowUs: Long) {
        val silent = nowUs - lastReportUs
        if (silent >= PAUSE_AFTER_US) {
            paused = true
            probeEndUs = 0
            return
        }
        if (silent >= HALVE_AFTER_US) {
            if (!halved) {
                halved = true
                target = max(floor, target / 2)
                state = State.STEADY
                probeEndUs = 0
            }
            return
        }

        if (state == State.STARTUP && target >= ceiling) state = State.STEADY

        // Probes: during start-up every 500 ms, later once a second while
        // the estimate may go up. Only when the link is calm.
        val calm = calmSinceUs != 0L
        if (probeEndUs == 0L && nowUs >= nextProbeUs && nowUs >= holdUntilUs && target < ceiling && calm) {
            probeEndUs = nowUs + PROBE_LENGTH_US
            probeBaseDelay = queueDelayUs
            probeWorst = queueDelayUs
            probeJudgeUs = probeEndUs + PROBE_SETTLE_US
        }

        // Slow increase: 8% a second, 2% near where congestion was seen.
        if (state == State.STEADY && calm && nowUs - calmSinceUs >= CALM_US && nowUs >= holdUntilUs) {
            val elapsed = nowUs - lastUpUs
            lastUpUs = nowUs
            // A sender that uses little of the estimate learns nothing about the link: hold.
            if (sentBps * 2 >= target) {
                val near = congestedAtBps > 0 && abs(target - congestedAtBps) * 10 < congestedAtBps
                val rate = if (near) 0.02 else 0.08
                val step = (target * rate * min(elapsed, 200_000L) / 1_000_000.0).toLong()
                target = min(ceiling, target + max(step, 1L))
            }
        } else {
            lastUpUs = nowUs
        }
    }

    private companion object {
        const val HISTORY = 200
        const val MIN_THRESHOLD_US = 20_000L
        const val SILENCE_US = 250_000L
        const val HALVE_AFTER_US = 250_000L
        const val PAUSE_AFTER_US = 2_000_000L
        const val CALM_US = 1_000_000L
        const val HOLD_AFTER_DOWN_US = 300_000L
        const val PROBE_FIRST_US = 500_000L
        const val PROBE_EVERY_US = 1_000_000L
        const val MAX_PROBE_BACKOFF_US = 16_000_000L
        const val PROBE_LENGTH_US = 100_000L
        const val PROBE_SETTLE_US = 150_000L
        const val STARTUP_STEP_US = 400_000L
    }
}
