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
 *  - Watching: who watches (the names given to the pairs here), what goes
 *    out, and for how long (the chip counts up).
 *  - Pairing: the window of WFAS v3, as a bar that empties and a chip that
 *    counts down, and "video stopped: pairing window open" (section 40.3).
 *    The code and the PIN are never in a notification: they could be read
 *    on a locked screen.
 *  - A question of the host (a paired device asks to watch, a guest, a
 *    pairing): who asks and Refuse; the answer yes is given only in the
 *    application, where the question is shown whole, the buttons wait 1 s
 *    and No is first (section 40.1). No answer in 30 s is a no.
 *
 * On a locked screen only a version without names or codes is shown.
 * Before Android 16 the same notifications appear as ordinary ones, with a
 * plain progress bar where Android 16 has its own style.
 *
 * Everything shown is read from Cast and Protocol (memory only) when
 * something changes; nothing here is stored.
 */
class CastNotice(private val context: Context) {

    private val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    private val main = Handler(Looper.getMainLooper())
    private val lock = Any()

    // What was last posted, to post again only when something visible changed.
    private var lastState = ""
    private var lastStatsAt = 0L
    private var askShown: Long? = null

    // Redraws the bars once a second while a countdown runs (the pairing
    // window, a question), and stops by itself when none does.
    private var ticking = false
    private val ticker = object : Runnable {
        override fun run() {
            val asking = Protocol.question != null
            val pairing = Cast.running && Protocol.window != null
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
                description = "A paired device, a guest or a pairing asks for an answer on this device"
            }
        )
    }

    // ------------------------------------------------------------------
    // The sharing notification
    // ------------------------------------------------------------------

    /** The notification the service starts in the foreground with. */
    fun starting(): Notification = sharing()

    /** Posts the notifications again when what they show changed. Any thread. */
    fun refresh(force: Boolean = false) {
        if (!Cast.running) return
        val now = System.currentTimeMillis()
        val stats = Cast.stats
        val state = signature()
        val post = synchronized(lock) {
            // Figures change every second: they are redrawn at most every few seconds.
            val statsOnly = state == lastState
            if (!force && statsOnly && (stats == null || now - lastStatsAt < STATS_EVERY_MS)) {
                false
            } else {
                lastState = state
                if (stats != null) lastStatsAt = now
                true
            }
        }
        if (post) post()
        val q = Protocol.question
        if (q != null) {
            if (askShown != q.q.id) postAsk()
            startTicking()
        } else if (askShown != null) {
            cancelAsk()
        }
        if (Protocol.window != null) startTicking()
    }

    private fun post() {
        if (Cast.running) runCatching { manager.notify(NOTICE_ID, sharing()) }
    }

    /** What decides the look, apart from the figures. */
    private fun signature(): String =
        "${Protocol.viewers.joinToString { it.name + it.admitted }}|${Protocol.window != null}|${Protocol.question?.q?.id}|${Cast.stats?.width}"

    private fun sharing(): Notification {
        val watching = Protocol.viewers.filter { it.admitted }
        val pairing = Protocol.window != null || Protocol.question?.q?.kind == Wfss.Q_PAIRING
        val builder = base(CHANNEL_STATE)
            .setOngoing(true)
            .setContentIntent(openApp())
            .addAction(Notification.Action.Builder(null, "Stop sharing", service(CastService.ACTION_STOP, 1)).build())

        when {
            pairing -> pairingLook(builder)
            watching.isNotEmpty() -> watchingLook(builder, watching.map { it.name.ifEmpty { "a guest" } })
            else -> readyLook(builder)
        }
        builder.setPublicVersion(
            base(CHANNEL_STATE)
                .setOngoing(true)
                .setContentTitle(if (watching.isNotEmpty()) "Someone is watching this screen" else "Screen sharing is on")
                .build()
        )
        return builder.build()
    }

    private fun readyLook(builder: Notification.Builder) {
        builder.setContentTitle("Ready to share this screen")
            .setContentText("Nobody is watching. Only paired devices can ask to.")
            .setShowWhen(false)
        promote(builder, chip = "Ready")
    }

    private fun watchingLook(builder: Notification.Builder, names: List<String>) {
        val stats = Cast.stats
        val who = names.joinToString(", ")
        val figures = stats?.let { "${it.width}x${it.height}, ${it.fps} fps, %.1f Mbit/s".format(it.mbps) }
        builder.setContentTitle(if (names.size == 1) "$who is watching this screen" else "$who are watching this screen")
            .setContentText(figures ?: "Encrypted, paired")
        if (figures != null) builder.setStyle(Notification.BigTextStyle().bigText("Encrypted, paired\n$figures"))
        // The chip counts the time watched.
        val since = Cast.watchingSince
        if (since > 0L) builder.setWhen(since).setShowWhen(true).setUsesChronometer(true)
        promote(builder, chip = null)
    }

    private fun pairingLook(builder: Notification.Builder) {
        val now = System.currentTimeMillis()
        val w = Protocol.window
        // Section 40.3: the indicator while a window or a question of approval is open.
        builder.setContentTitle("video stopped: pairing window open")
            .setContentText("Open the app to see the code or the PIN")
        if (w != null && w.closesAt > now) {
            builder.setWhen(w.closesAt).setShowWhen(true).setUsesChronometer(true).setChronometerCountDown(true)
            countdown(builder, w.openedAt, w.closesAt, now, R.drawable.notice_key)
        }
        promote(builder, chip = "Pairing")
    }

    // ------------------------------------------------------------------
    // A question
    // ------------------------------------------------------------------

    private fun askText(q: com.cuscus.wifiscreenstreaming.core.WfssEvent.Question): Pair<String, String> {
        val name = q.name.ifEmpty { "(no name)" }
        return when (q.kind) {
            Wfss.Q_SCREEN -> "$name wants to watch this screen" to
                "Code of the pair ${q.code}" + (if (q.audio) ", with the audio" else "") + ". Open the app to answer."
            Wfss.Q_GUEST -> "A guest asks to watch this screen" to
                "$name, declared, not verified, from ${q.address}. Open the app to answer."
            else -> "A device asks to pair" to "$name, declared, not verified, from ${q.address}. Open the app to answer."
        }
    }

    private fun postAsk() {
        val asked = Protocol.question ?: return cancelAsk()
        val q = asked.q
        val now = System.currentTimeMillis()
        val endsAt = asked.shownAt + ASK_MS
        if (now >= endsAt) {
            cancelAsk()
            return
        }
        val (title, text) = askText(q)
        val builder = base(CHANNEL_ASK)
            .setOngoing(true)
            .setCategory(Notification.CATEGORY_STATUS)
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(openApp())
            .setTimeoutAfter(endsAt - now)
            .setOnlyAlertOnce(true)
            .setWhen(endsAt)
            .setShowWhen(true)
            .setUsesChronometer(true)
            .setChronometerCountDown(true)
            .addAction(Notification.Action.Builder(null, "Refuse", service(CastService.ACTION_REFUSE, 2, q.id)).build())
        countdown(builder, asked.shownAt, endsAt, now, R.drawable.notice_eye)
        promote(builder, chip = null)
        builder.setPublicVersion(
            base(CHANNEL_ASK).setContentTitle("A device asks for an answer on this device").build()
        )
        askShown = q.id
        runCatching { manager.notify(ASK_ID, builder.build()) }
    }

    fun cancelAsk() {
        askShown = null
        runCatching { manager.cancel(ASK_ID) }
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
        // setRequestPromotedOngoing came with Android 16 QPR2 (API 36.1), the
        // short text of the chip with Android 16 (API 36).
        if (Build.VERSION.SDK_INT_FULL >= Build.VERSION_CODES_FULL.BAKLAVA_1) builder.setRequestPromotedOngoing(true)
        if (Build.VERSION.SDK_INT >= 36 && chip != null) builder.setShortCriticalText(chip)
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

    /** Takes the question down and stops the countdowns: the service is stopping. */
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

        /** No answer in 30 s is a no (section 40.1): the host counts it, the notification follows. */
        private const val ASK_MS = 30_000L

        /** The blue of the icon, for the small icon and the bars; never a colorized background. */
        private const val ACCENT = 0xFF3D8FD6.toInt()
    }
}
