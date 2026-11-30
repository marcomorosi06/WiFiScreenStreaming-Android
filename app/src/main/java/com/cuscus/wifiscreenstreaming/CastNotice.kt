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

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Handler
import android.os.Looper
import com.cuscus.wifiscreenstreaming.core.Wfss

/*
 * Module: app/notice (Android)
 *
 * The notifications of the sharing service, as Live Updates where the
 * system has them (Android 16): promoted to the top of the shade and to a
 * chip in the status bar, so that a shared screen is never out of sight.
 *
 *  - Ready: nobody is watching yet; the chip says "Ready".
 *  - Watching: who watches, what goes out, and for how long (the chip
 *    counts up).
 *  - Pairing: the window that accepts a PIN, as a bar that empties and a
 *    chip that counts down. The PIN itself is never in a notification: it
 *    could be read on a locked screen.
 *  - A request to watch: who asks, the code to compare, Refuse and Let it
 *    watch, as a bar that empties in 45 s; ongoing until answered or over.
 *
 * On a locked screen only a version without names or codes is shown.
 * Before Android 16 the same notifications appear as ordinary ones, with a
 * plain progress bar where Android 16 has its own style.
 *
 * Everything shown is read from Cast (memory only) when something changes;
 * nothing here is stored.
 */
class CastNotice(private val context: Context) {

    private val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    private val main = Handler(Looper.getMainLooper())
    private val lock = Any()

    // What was last posted, to post again only when something visible changed.
    private var lastState = ""
    private var lastStatsAt = 0L
    private var ask: Ask? = null

    private class Ask(val request: WatchRequest, val startedAt: Long, val endsAt: Long)

    // Redraws the bars once a second while a countdown runs (the pairing
    // window, a request to watch), and stops by itself when none does.
    private var ticking = false
    private val ticker = object : Runnable {
        override fun run() {
            val asking = synchronized(lock) { ask != null }
            val pairing = Cast.running && Cast.pairingPin != null
            if (asking) postAsk()
            if (pairing) post()
            synchronized(lock) {
                ticking = asking || pairing
                if (ticking) main.postDelayed(this, TICK_MS)
            }
        }
    }

    private fun startTicking() {
        synchronized(lock) {
            if (ticking) return
            ticking = true
            main.postDelayed(ticker, TICK_MS)
        }
    }

    fun createChannels() {
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_STATE, "Screen sharing", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Shown the whole time this device shares its screen, as a Live Update"
                setShowBadge(false)
            }
        )
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ASK, "Requests to watch", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "A device that never paired asks to watch this screen"
            }
        )
    }

    // ------------------------------------------------------------------
    // The sharing notification
    // ------------------------------------------------------------------

    /** The notification the service starts in the foreground with. */
    fun starting(): Notification = sharing()

    /** Posts the sharing notification again when what it shows changed. Any thread. */
    fun refresh(force: Boolean = false) {
        if (!Cast.running) return
        val now = System.currentTimeMillis()
        val live = Cast.live
        val state = signature()
        synchronized(lock) {
            // Figures change every second: they are redrawn at most every few seconds.
            val statsOnly = state == lastState
            if (!force && statsOnly && (live == null || now - lastStatsAt < STATS_EVERY_MS)) return
            lastState = state
            if (live != null) lastStatsAt = now
        }
        post()
        if (Cast.pairingPin != null) startTicking()
    }

    private fun post() {
        if (Cast.running) runCatching { manager.notify(NOTICE_ID, sharing()) }
    }

    /** What decides the look, apart from the figures. */
    private fun signature(): String =
        "${Cast.viewer}|${Cast.viewerVerified}|${Cast.pairingPin != null}|${Cast.pairingSas != null}|${Cast.addresses.firstOrNull()}"

    private fun sharing(): Notification {
        val viewer = Cast.viewer
        val pairing = Cast.pairingPin != null
        val builder = base(CHANNEL_STATE)
            .setOngoing(true)
            .setContentIntent(openApp())
            .addAction(Notification.Action.Builder(null, "Stop sharing", service(CastService.ACTION_STOP, 1)).build())

        when {
            pairing -> pairingLook(builder)
            viewer != null -> watchingLook(builder, viewer)
            else -> readyLook(builder)
        }
        builder.setPublicVersion(
            base(CHANNEL_STATE)
                .setOngoing(true)
                .setContentTitle(if (viewer != null) "Someone is watching this screen" else "Screen sharing is on")
                .build()
        )
        return builder.build()
    }

    private fun readyLook(builder: Notification.Builder) {
        val address = Cast.addresses.firstOrNull()?.let { "$it:${Cast.port}" }
        builder.setContentTitle("Ready to share this screen")
            .setContentText(if (address != null) "Nobody is watching. Connect to $address" else "Nobody is watching")
            .setShowWhen(false)
        promote(builder, chip = "Ready")
    }

    private fun watchingLook(builder: Notification.Builder, viewer: String) {
        val live = Cast.live
        val trust = if (Cast.viewerVerified) "Paired, verified" else "Not paired: this session only"
        val figures = live?.let {
            "${it.width}x${it.height}, ${it.fps} fps, ${Wfss.codecName(it.codec)}\n" +
                "%.1f Mbit/s, %d ms".format(it.sentBps / 1_000_000.0, it.rttMs)
        }
        builder.setContentTitle("$viewer is watching this screen")
            .setContentText(trust)
            .setStyle(Notification.BigTextStyle().bigText(if (figures != null) "$trust\n$figures" else trust))
        // The chip counts the time watched.
        val since = Cast.watchingSince
        if (since > 0L) builder.setWhen(since).setShowWhen(true).setUsesChronometer(true)
        promote(builder, chip = null)
    }

    private fun pairingLook(builder: Notification.Builder) {
        val now = System.currentTimeMillis()
        val opened = Cast.pairingOpenedAt
        val closes = Cast.pairingClosesAt
        val comparing = Cast.pairingSas != null
        builder.setContentTitle(if (comparing) "Pairing: compare the code" else "Pairing is open")
            .setContentText(
                if (comparing) "Open the app and compare the code with the other device"
                else "Type the PIN shown in the app on the other device"
            )
        if (!comparing && closes > now) {
            builder.setWhen(closes).setShowWhen(true).setUsesChronometer(true).setChronometerCountDown(true)
            countdown(builder, opened, closes, now, R.drawable.notice_key)
        }
        promote(builder, chip = if (comparing) "Code" else null)
    }

    // ------------------------------------------------------------------
    // A request to watch
    // ------------------------------------------------------------------

    /** Shows the question; it stays until answered, refused or over ([seconds]). */
    fun askWatch(request: WatchRequest, seconds: Long) {
        val now = System.currentTimeMillis()
        synchronized(lock) { ask = Ask(request, now, now + seconds * 1000L) }
        postAsk()
        startTicking()
    }

    fun cancelAsk() {
        synchronized(lock) { ask = null }
        runCatching { manager.cancel(ASK_ID) }
    }

    private fun postAsk() {
        val current = synchronized(lock) { ask } ?: return
        val request = current.request
        val now = System.currentTimeMillis()
        if (now >= current.endsAt) {
            cancelAsk()
            return
        }
        val builder = base(CHANNEL_ASK)
            .setOngoing(true)
            .setCategory(Notification.CATEGORY_STATUS)
            .setContentTitle("${request.name} asks to watch this screen")
            .setContentText("Not paired. Code ${request.sas.chunked(3).joinToString(" ")} must match the one it shows.")
            .setContentIntent(openApp())
            .setTimeoutAfter(current.endsAt - now)
            .setOnlyAlertOnce(true)
            .setWhen(current.endsAt)
            .setShowWhen(true)
            .setUsesChronometer(true)
            .setChronometerCountDown(true)
            .addAction(Notification.Action.Builder(null, "Refuse", service(CastService.ACTION_WATCH_NO, 2, request.id)).build())
        // A button of a notification works on a locked device too. Saying yes from here is
        // only offered where the system can ask for the unlock first (Android 12); before
        // that, tapping the notification opens the application, which needs the unlock.
        if (Build.VERSION.SDK_INT >= 31) {
            builder.addAction(
                Notification.Action.Builder(null, "Let it watch", service(CastService.ACTION_WATCH_YES, 3, request.id))
                    .setAuthenticationRequired(true)
                    .build()
            )
        }
        countdown(builder, current.startedAt, current.endsAt, now, R.drawable.notice_eye)
        promote(builder, chip = null)
        builder.setPublicVersion(
            base(CHANNEL_ASK).setContentTitle("A device asks to watch this screen").build()
        )
        runCatching { manager.notify(ASK_ID, builder.build()) }
    }

    // ------------------------------------------------------------------
    // Pieces
    // ------------------------------------------------------------------

    private fun base(channel: String): Notification.Builder =
        Notification.Builder(context, channel)
            .setSmallIcon(R.drawable.logo)
            .setColor(ACCENT)
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setLocalOnly(true)
            .setOnlyAlertOnce(true)

    /**
     * Asks the system to show it as a Live Update (Android 16). The system
     * decides: the person may have turned Live Updates off for this app.
     * Never colorized, no custom view, no group summary: the rules of promotion.
     */
    private fun promote(builder: Notification.Builder, chip: String?) {
        builder.setColorized(false)
        if (Build.VERSION.SDK_INT >= 36) {
            builder.setRequestPromotedOngoing(true)
            if (chip != null) builder.setShortCriticalText(chip)
        }
    }

    /** A bar that empties from [from] to [to]: Android 16's progress style, a plain bar before. */
    private fun countdown(builder: Notification.Builder, from: Long, to: Long, now: Long, tracker: Int) {
        val total = ((to - from) / 1000L).toInt().coerceAtLeast(1)
        val left = ((to - now) / 1000L).toInt().coerceIn(0, total)
        if (Build.VERSION.SDK_INT >= 36) {
            builder.setStyle(
                Notification.ProgressStyle()
                    .setStyledByProgress(true)
                    .setProgressSegments(listOf(Notification.ProgressStyle.Segment(total).setColor(ACCENT)))
                    .setProgress(left)
                    .setProgressTrackerIcon(Icon.createWithResource(context, tracker))
            )
        } else {
            builder.setProgress(total, left, false)
        }
    }

    /** Takes the request down and stops the countdowns: the service is stopping. */
    fun close() {
        main.removeCallbacks(ticker)
        cancelAsk()
        synchronized(lock) {
            ticking = false
            lastState = ""
        }
    }

    private fun service(action: String, request: Int, ask: Long = 0L): PendingIntent =
        PendingIntent.getService(
            context, request,
            Intent(context, CastService::class.java).setAction(action).putExtra(CastService.EXTRA_ASK, ask),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

    private fun openApp(): PendingIntent =
        PendingIntent.getActivity(
            context, 0,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

    companion object {
        const val NOTICE_ID = 41
        const val ASK_ID = 42
        private const val CHANNEL_STATE = "cast-state"
        private const val CHANNEL_ASK = "cast-ask"
        private const val STATS_EVERY_MS = 3_000L
        private const val TICK_MS = 1_000L
        /** The blue of the icon, for the small icon and the bars; never a colorized background. */
        private const val ACCENT = 0xFF3D8FD6.toInt()
    }
}
