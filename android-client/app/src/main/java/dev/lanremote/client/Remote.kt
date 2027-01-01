// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.Executors
import kotlin.concurrent.thread

class App : Application() {
    override fun onCreate() {
        super.onCreate()
        Look.update(resources.configuration)
        Panel.init(this)
        Store.open(this)
        Decoders.names().let { (a, b, c) -> Native.decoders(a, b, c) }
        LastPicture.init(this)
        Discovery.init(this)
        Remote.init(this)
        Pads.open(this)
        Transfers.init(this)
        Usb.init(this)
        Updates.init(this)
    }
}

data class Target(val name: String, val address: String, val port: Int, val key: ByteArray?)

enum class Phase { Idle, Connecting, Live, Reconnecting }

/** A finished attempt that needs the user's attention. */
data class Problem(val title: String, val text: String, val target: Target)

data class Pairing(val connection: Long, val target: Target, val fingerprint: String)
data class StreamInfo(val format: Int, val width: Int, val height: Int, val screenWidth: Int, val screenHeight: Int, val fps: Int, val attention: Boolean, val gaming: Boolean) {
    val codec get() = CODECS[format]
}
val CODECS = listOf("HEVC", "H.264", "AV1")
class CursorShape(val bitmap: Bitmap, val hotX: Int, val hotY: Int)

val STEPS = listOf("Find host", "Verify key", "Negotiate codec", "Open channels", "First frame")

/** The connection to the PC: one session at a time, brought back by itself when the network drops. */
object Remote {
    private lateinit var app: Application
    private val main = Handler(Looper.getMainLooper())
    /** Everything that may block on the network, in order. */
    private val io = Executors.newSingleThreadExecutor()
    lateinit var deviceName: String

    var phase by mutableStateOf(Phase.Idle); private set
    var target by mutableStateOf<Target?>(null); private set
    var session by mutableStateOf(0L); private set
    var stream by mutableStateOf<StreamInfo?>(null); private set
    var stats by mutableStateOf<Stats?>(null); private set
    /** The game being streamed, empty if it has no name; null in everyday use. */
    var playing by mutableStateOf<String?>(null); private set
    var timing by mutableStateOf<Timing?>(null); private set
    /** The format and the last numbers of the latest game: behind other pages nothing is played. */
    var played by mutableStateOf<Pair<String, Timing>?>(null); private set
    /** The PC knows Gaming Mode. */
    var canPlay by mutableStateOf(false); private set
    /** Game controllers on the PC: 0 if it is too old for them, 1 if it lacks the driver, 2 if they work. */
    var pads by mutableStateOf(0); private set
    var problem by mutableStateOf<Problem?>(null)
    var pairing by mutableStateOf<Pairing?>(null); private set
    /** The desktop fills the screen; otherwise the session runs behind the other pages. */
    var viewer by mutableStateOf(false); private set
    /** Another page was opened from the desktop's own controls, so one step leads back to it. */
    var aside by mutableStateOf(false); private set
    var asking by mutableStateOf(false); private set
    /** Milliseconds each finished step took. */
    val steps = mutableStateListOf<Int>()
    var stepBegan by mutableStateOf(0L); private set
    var began by mutableStateOf(0L); private set
    var attempt by mutableStateOf(0); private set
    var lostAt by mutableStateOf(0L); private set
    val samples = mutableStateListOf<Sample>()
    var thermal by mutableStateOf(0); private set
    var notice by mutableStateOf<String?>(null); private set
    var decoder by mutableStateOf(""); private set

    /** Pointer updates go straight to the view, bypassing Compose. */
    var onPointer: ((x: Int, y: Int, visible: Boolean, shape: Int, held: Boolean) -> Unit)? = null
    val shapes = HashMap<Int, CursorShape>()

    @Volatile private var generation = 0
    private var startedAt = 0L
    private val wake = Object()
    private var resume = false
    private var foreground = false

    fun init(a: Application) {
        app = a
        main.postDelayed(measure, 3000)
        // Some owners leave the name blank or make it a dot; the PC needs something to show.
        deviceName = Settings.Global.getString(a.contentResolver, Settings.Global.DEVICE_NAME)?.trim()?.takeIf { n -> n.any { it.isLetterOrDigit() } }
            ?: Build.MANUFACTURER.replaceFirstChar { it.uppercase() } + " " + Build.MODEL
        if (Build.VERSION.SDK_INT >= 29) a.getSystemService(PowerManager::class.java).addThermalStatusListener {
            main.post { thermal = it; reportThermal() }
        }
        a.getSystemService(ClipboardManager::class.java).addPrimaryClipChangedListener { shareClipboard() }
        Discovery.onNetwork = { retryNow() }
    }

    /** Finds out how quick the decoders are, as soon as nothing else needs them. */
    private val measure: Runnable = object : Runnable {
        override fun run() {
            if (phase == Phase.Idle && foreground && !waiting) thread(name = "measure") { Decoders.measure(app) }
            if (Store.trialsFor != Build.FINGERPRINT) main.postDelayed(this, 5000)
        }
    }

    // ------------------------------------------------------------ connecting

    /** Opens the desktop, after the screen lock if the user wants that. Set by the activity. */
    var open: (Target) -> Unit = ::connect
    /** The app may connect by itself: from opening it until the user ends or cancels a session. */
    var waiting by mutableStateOf(false); private set
    /** The page behind or instead of the desktop. The desktop opens by itself only from the first one. */
    var page by mutableStateOf(Page.PC)
    /** Set before the app itself opens a screen of Android's; coming back from there is not opening the app. */
    var excursion = false
    private var leftAt = 0L

    fun await(on: Boolean) {
        waiting = on && Store.auto
        main.removeCallbacks(look)
        if (waiting) main.post(look)
    }
    private val look = object : Runnable {
        override fun run() {
            if (!waiting || !foreground) return
            if (phase != Phase.Idle || pairing != null || problem != null || page != Page.PC || Updates.asking) { main.postDelayed(this, 1000); return }
            val hosts = Store.recent
            thread(name = "look") {
                val there = hosts.firstOrNull { h -> runCatching { Socket().use { it.connect(InetSocketAddress(h.address, h.port), 1000) } }.isSuccess }
                main.post {
                    if (!waiting || !foreground || phase != Phase.Idle) return@post
                    if (there == null || pairing != null || problem != null || page != Page.PC || Updates.asking) { main.postDelayed(this, 1000); return@post }
                    waiting = false
                    open(Target(there.name, there.address, there.port, there.keyBytes))
                }
            }
        }
    }

    fun connect(t: Target) {
        waiting = false
        drop()
        down = 0
        behind = 0
        avoid = emptySet()
        problem = null
        target = t
        phase = Phase.Connecting
        steps.clear()
        asking = false
        began = SystemClock.elapsedRealtime()
        stepBegan = began
        viewer = true
        val g = generation
        thread(name = "connect") { attempt(g, t) }
    }

    private fun step(g: Int) = main.post {
        if (g != generation || phase != Phase.Connecting) return@post
        val now = SystemClock.elapsedRealtime()
        steps += (now - stepBegan).toInt()
        stepBegan = now
    }

    /** Blocking. Returns 0 when a session is running, otherwise the error. */
    private fun attempt(g: Int, t: Target): Int {
        Decoders.ready()
        val reachable = runCatching { Socket().use { it.connect(InetSocketAddress(t.address, t.port), 2500) } }.isSuccess
        if (!reachable) return failed(g, t, -1)
        step(g)
        val events = Events(g)
        val c = Native.connect(t.address, t.port, Store.identity, deviceName, Build.MODEL, t.key, 0, events)
        if (c < 0) return failed(g, t, c.toInt())
        val key = Native.hostKey(c)!!
        val name = Native.hostName(c)
        val full = t.copy(name = name, key = key)
        if (!Native.paired(c)) {
            main.post {
                if (g != generation) return@post Native.discard(c)
                phase = Phase.Idle
                viewer = false
                target = full
                pairing = Pairing(c, full, Native.fingerprint(key))
            }
            return -11
        }
        val info = Native.hostInfo(c).split("|", limit = 5)
        step(g)
        val settings = settings(!viewer)
        val s = Native.start(c, settings + screen(), decoders(settings), events)
        if (s < 0) return failed(g, t, s.toInt())
        step(g)
        main.post {
            if (g != generation) { io.execute { Native.close(s) }; return@post }
            Store.remember(SavedHost(Base64.encodeToString(key, Base64.NO_WRAP), Native.beaconId(key), name, t.address, t.port, info[0] == "1", info[1].toIntOrNull() ?: 0, info[4]))
            pads = info[2].toIntOrNull() ?: 0
            target = full
            session = s
            attempt = 0
            sent = settings.toList()
            wished = emptyList()
            playing = null
            applyGaming()
            if (startedAt == 0L) { startedAt = System.currentTimeMillis(); samples.clear() }
            reportThermal()
            waitForPicture(g, SystemClock.elapsedRealtime())
            Transfers.sessionStarted(full)
        }
        return 0
    }

    /** The first pointer report proves the input channel, the first decoded picture the video. */
    private fun waitForPicture(g: Int, since: Long) {
        if (g != generation || session == 0L) return
        if (Native.frames(session) > 0 || !viewer) {
            while (phase == Phase.Connecting && steps.size < STEPS.size) {
                val now = SystemClock.elapsedRealtime()
                steps += (now - stepBegan).toInt()
                stepBegan = now
            }
            phase = Phase.Live
            decoder = Native.decoderName(session)
            main.removeCallbacks(tick)
            main.postDelayed(tick, 1000)
            shareClipboard()
            Pads.announce()
            return
        }
        if (SystemClock.elapsedRealtime() - since > 10_000) {
            val t = target ?: return
            drop()
            problem = Problem("Could not connect", "The PC answered, but the picture did not arrive. Something on the network may be holding it back. Try once more.", t)
            return
        }
        main.postDelayed({ waitForPicture(g, since) }, 8)
    }

    private fun failed(g: Int, t: Target, code: Int): Int {
        main.post {
            if (g != generation || (phase == Phase.Reconnecting && code in RETRY)) return@post
            finish()
            // A paired PC that is off is nothing to report: the first page says so and waits for it.
            if (code == -1 && t.key != null && Store.auto) await(true) else problem = describe(code, t)
        }
        return code
    }
    private val RETRY = setOf(-1, -3, -14, -17)

    fun describe(code: Int, t: Target): Problem {
        val n = t.name
        return when (code) {
            -1 -> Problem("Not found", "Nothing answered at ${t.address}. Check that the PC is awake, runs LAN Remote and is on the same network.", t)
            -2 -> Problem("Not the PC you know", "This PC has another key than the $n you paired with. If you set LAN Remote up again on it, remove the PC under Settings, Safety and pair once more. Otherwise do not connect.", t)
            -10 -> Problem("Update needed", "The app on your PC has another version. Install the same one on both devices.", t)
            -12 -> Problem("Not accepted", "Someone at the PC declined the request.", t)
            -13 -> Problem("Not accepted", "Nobody accepted the request on the PC within 30 seconds.", t)
            -14 -> Problem("In use", "Another device is using this PC right now.", t)
            else -> Problem("Could not connect", "The connection broke off before the desktop opened. Try once more.", t)
        }
    }

    fun retryNow() = synchronized(wake) { wake.notifyAll() }

    // ------------------------------------------------------------ pairing

    /** Answers with 0, or an error code as in [Native.connect]. */
    fun pair(code: String, done: (Int) -> Unit) {
        val p = pairing ?: return
        io.execute {
            val r = Native.pair(p.connection, code)
            main.post {
                if (pairing != p) return@post
                if (r == 0) {
                    val key = p.target.key!!
                    Store.remember(SavedHost(Base64.encodeToString(key, Base64.NO_WRAP), Native.beaconId(key), p.target.name, p.target.address, p.target.port))
                    cancelPairing()
                    connect(p.target)
                }
                done(r)
            }
        }
    }
    fun cancelPairing() {
        val p = pairing ?: return
        pairing = null
        io.execute { Native.discard(p.connection) }
    }

    // ------------------------------------------------------------ session

    private class Events(val g: Int) : SessionEvents {
        private fun ui(f: () -> Unit) { main.post { if (g == generation) f() } }
        override fun onAsking() = ui { asking = true }
        override fun onStream(codec: Int, width: Int, height: Int, screenWidth: Int, screenHeight: Int, fps: Int, attention: Boolean, gaming: Boolean) =
            ui { stream = StreamInfo(codec, width, height, screenWidth, screenHeight, fps, attention, gaming); if (session != 0L) decoder = Native.decoderName(session) }
        override fun onPointer(x: Int, y: Int, visible: Boolean, shape: Int, held: Boolean) = ui { onPointer?.invoke(x, y, visible, shape, held) }
        override fun onPlaying(name: String?) = ui {
            if (playing == null && name != null) say("Gaming Mode") else if (playing != null && name == null) say("Everyday Mode")
            playing = name
            if (name == null) timing = null
        }
        override fun onCursorShape(id: Int, width: Int, height: Int, hotX: Int, hotY: Int, rgba: ByteArray) {
            fun c(i: Int) = rgba[i].toInt() and 255
            val b = Bitmap.createBitmap(IntArray(width * height) { val i = it * 4; Color.argb(c(i + 3), c(i), c(i + 1), c(i + 2)) }, width, height, Bitmap.Config.ARGB_8888)
            ui { shapes[id] = CursorShape(b, hotX, hotY) }
        }
        override fun onClipboard(raw: String) = ui {
            // Windows ends its lines in its own way; everything here uses the plain one.
            val text = raw.replace("\r\n", "\n")
            // The PC repeats its text at the start of a session; by then this device may hold a newer one.
            if (Store.clipboard && !Store.knows(text)) runCatching {
                val m = app.getSystemService(ClipboardManager::class.java)
                m.setPrimaryClip(ClipData.newPlainText("From ${target?.name}", text))
                Store.clip(text, m.primaryClipDescription?.timestamp ?: 0)
            }
        }
        override fun onRunTest() = ui { target?.let { NetTest.seconds = 30; NetTest.every = 200; NetTest.run(it) } }
        override fun onClosed(reason: Int) = ui {
            val t = target ?: return@ui
            when (reason) {
                1 -> { drop(); problem = Problem("Ended at the PC", "Someone ended the session on the PC.", t) }
                5 -> { drop(); problem = Problem("Time is up", "Your PC ends sessions after a set time. Open the desktop again to go on.", t) }
                3, 4 -> if (attempt >= 3) {
                    drop()
                    problem = Problem("No picture", "Your PC could not ${if (reason == 3) "read its screen" else "start its video encoder"}. The reason is in the PC app under Diagnostics.", t)
                } else reconnect(t)
                else -> reconnect(t)
            }
        }
    }

    private fun reconnect(t: Target) {
        val old = session
        val tries = attempt
        generation++
        val g = generation
        session = 0
        main.removeCallbacks(tick)
        io.execute { Native.close(old) }
        phase = Phase.Reconnecting
        lostAt = SystemClock.elapsedRealtime()
        attempt = tries
        thread(name = "reconnect") {
            var n = tries
            while (g == generation) {
                n++
                main.post { if (g == generation) attempt = n }
                val now = Store.hosts.find { it.key == t.key?.let { k -> Base64.encodeToString(k, Base64.NO_WRAP) } }
                val r = attempt(g, if (now != null) t.copy(address = now.address, port = now.port) else t)
                if (r == 0 || r !in RETRY) break
                synchronized(wake) { wake.wait((400L * n).coerceAtMost(4000)) }
            }
        }
    }

    /** Ends everything without touching the history of other sessions. */
    private fun drop() {
        generation++
        finish()
    }
    private fun finish() {
        val s = session
        session = 0
        phase = Phase.Idle
        viewer = false
        aside = false
        asking = false
        attempt = 0
        stats = null
        stream = null
        playing = null
        timing = null
        canPlay = false
        shapes.clear()
        main.removeCallbacks(tick)
        if (s != 0L) io.execute { Native.close(s) }
        record()
        startedAt = 0
        rttSum = 0f
        retryNow()
        Transfers.sessionEnded()
    }
    /** Also called when the app is left: Android may end it without another word. */
    private fun record() {
        if (startedAt != 0L && samples.isNotEmpty()) {
            val t = target
            val every = (samples.size + 399) / 400
            val avg = { f: (Sample) -> Float -> samples.map(f).average().toFloat() }
            Store.addHistory(
                PastSession(startedAt, t?.name ?: "", t?.key?.let { Native.beaconId(it) } ?: "", ((System.currentTimeMillis() - startedAt) / 1000).toInt(), rttSum / samples.size, avg { it.loss }, avg { it.mbps }),
                samples.filterIndexed { i, _ -> i % every == 0 },
            )
        }
    }
    fun disconnect() { waiting = false; drop() }

    /** From the desktop's controls to a page; the session goes on meanwhile. */
    fun aside(p: Page) { page = p; showViewer(false); aside = true }
    fun showViewer(v: Boolean) {
        if (v) aside = false
        if (viewer == v || (v && phase == Phase.Idle)) return
        viewer = v
        if (!v) input(Key.RELEASE_ALL, 0, 0) else Pads.announce()
        applySettings()
    }
    val sessionSeconds: Int get() = if (startedAt == 0L) 0 else ((System.currentTimeMillis() - startedAt) / 1000).toInt()
    val sessionStart: Long get() = startedAt

    private var rttSum = 0f
    private val tick = object : Runnable {
        override fun run() {
            val s = session
            if (s == 0L) return
            Native.stats(s)?.let(::Stats)?.let {
                stats = it
                timing = Native.timing(s)?.let(::Timing)
                timing?.takeIf { t -> t.pictures > 0 }?.let { t -> played = (stream?.codec ?: "–") to t }
                if (stream?.gaming == true) keepUpPlaying(it, timing) else keepUp(it)
                if (it.packets > 0 || it.rtt > 0) {
                    rttSum += it.rtt
                    samples += Sample(System.currentTimeMillis(), it.frameTime, it.total, it.encode, it.network, it.mbps, it.loss, thermal)
                    if (samples.size > 6 * 3600) samples.removeRange(0, 600)
                }
            }
            main.postDelayed(this, 1000)
        }
    }

    // ------------------------------------------------------------ settings and input

    /** Codec, width, height, fps, Mbps, adaptive, preset. While the desktop is hidden a trickle is enough. */
    private fun settings(hidden: Boolean): IntArray {
        val (w, h) = Panel.size(app)
        val h264 = if (0 in broken) true else if (1 in broken) false else Store.h264
        val a = Decoders.best(h264, Decoders.sizes(w, h, Panel.dpi(app), Store.fullResolution), Panel.fps(), down, !Store.modest)
        return intArrayOf(if (a.h264) 1 else 0, a.width, a.height, if (hidden) 15 else a.fps, if (hidden) 5 else Store.mbps, 1, Store.preset)
    }
    /** Width and height the PC's desktop should have to be sharp here, and this screen's highest refresh rate. */
    private fun screen(): IntArray {
        val (w, h) = Panel.size(app).let { Decoders.sharpest(it.first, it.second, Panel.dpi(app)) }
        return intArrayOf(w, h, Panel.hz(Panel.of(app)))
    }
    private fun decoders(settings: IntArray) = Decoders.list(settings[1], settings[2], broken)
    /** Folded, unfolded, or moved to another screen. The PC gets the new shape, and the picture the new size. */
    fun otherScreen() {
        val s = session
        if (s == 0L) return
        down = 0
        applySettings()
        tellDevice()
    }
    private fun tellDevice() {
        val s = session
        if (s == 0L) return
        val (v, d) = screen() to decoders(settings(false))
        io.execute { Native.device(s, v, d) }
    }
    /** Formats whose decoder did not even start, until the app is opened anew. */
    private var broken = setOf<Int>()
    /** How often this device could not keep up with the pictures, and seconds since it last did. */
    private var down = 0
    private var behind = 0
    private fun keepUp(s: Stats) {
        behind = if (s.failed || s.decode > 70 && s.hostFps > 10) behind + 1 else 0
        if (behind < (if (s.failed) 2 else 6) || down >= 4 || !viewer) return
        behind = 0
        val now = stream?.format
        if (s.failed && now != null && now !in broken && (0..1).any { it != now && it !in broken && Decoders.has(it) }) {
            // Another format helps more than a smaller picture that cannot be shown either.
            broken = broken + now
            applySettings()
            tellDevice()
            return say("${CODECS[now]} does not work on this ${Look.device}, so your PC now uses another format")
        }
        // First back to what the maker promises, and for good; then further down for this session.
        val before = settings(false).toList()
        if (!Store.modest) Store.modest(true)
        if (settings(false).toList() == before) down++
        applySettings()
        say("This ${Look.device} could not keep up, so your PC now sends less")
    }
    private var sent = listOf<Int>()
    /** Formats whose decoder could not keep up with a game in this session. */
    private var avoid = setOf<Int>()
    private var slow = 0
    /** A decoder that falls behind in a game is replaced by another one; the PC then picks the format anew. */
    private fun keepUpPlaying(s: Stats, t: Timing?) {
        slow = if (s.failed || t != null && t.pictures + t.dropped > 10 && (t.decode.p90 > 50 || t.dropped > t.pictures / 4)) slow + 1 else 0
        if (slow < (if (s.failed) 2 else 4) || !viewer) return
        slow = 0
        val now = stream?.format ?: return
        if ((0..2).none { it != now && it !in avoid && Decoders.has(it) }) return
        avoid = avoid + now
        applyGaming()
        say("${CODECS[now]} was too slow for this ${Look.device}, so your PC now uses another format")
    }
    private var wished = listOf<Any>()
    fun applyGaming() {
        val s = session
        if (s == 0L) return
        val (w, h) = Panel.size(app).let { Decoders.size(it.first, it.second, Store.gameSize, Store.gameSize * 5 / 8) }
        val fps = if (Store.gameFps > 60) Panel.hz(Panel.of(app)).let { if (Store.held || it < 85) 60 else it.coerceAtMost(120) } else 60
        // Behind other pages even a game gets no more than the trickle of everyday use.
        val whenever = if (viewer) Store.gaming.ordinal else Gaming.Never.ordinal
        val codec = Store.gameCodec.takeIf { it >= 0 && it !in avoid && Decoders.has(it) } ?: -1
        val v = intArrayOf(whenever, codec, w, h, fps, Store.gameMbps, 1, Store.gamePreset, Store.gameWait * 1000)
        val d = Decoders.list(w, h, avoid)
        val all = v.toList() + d
        if (all == wished) return
        wished = all
        io.execute { val known = Native.gaming(s, v, d); main.post { if (s == session) canPlay = known } }
    }
    fun applySettings() {
        applyGaming()
        val s = session
        if (s == 0L) return
        val v = settings(!viewer)
        if (v.toList() == sent) return
        sent = v.toList()
        io.execute { Native.change(s, v) }
    }
    fun reportThermal() {
        val s = session
        if (s != 0L) Native.thermal(s, if (Store.coolDown) thermal else 0)
    }

    private val one = IntArray(3)
    /** Main thread only. Sent at once, ahead of everything else. */
    fun input(kind: Int, a: Int, b: Int) {
        if (session == 0L) return
        one[0] = kind; one[1] = a; one[2] = b
        Native.input(session, one, 3)
    }
    fun input(list: IntArray) { if (session != 0L) Native.input(session, list, list.size) }

    fun secureAttention() { val s = session; io.execute { Native.secureAttention(s) } }

    private fun clip() = runCatching { app.getSystemService(ClipboardManager::class.java).primaryClip?.getItemAt(0)?.coerceToText(app)?.toString()?.replace("\r\n", "\n") }.getOrNull()

    /** Reads Android's clipboard; Android allows that only while the app is in front. */
    fun shareClipboard(always: Boolean = false): Int? {
        val s = session
        if (s == 0L || !foreground || (!always && !Store.clipboard)) return null
        // Android announces every reading of the clipboard on screen. Its age can be asked for silently.
        val time = app.getSystemService(ClipboardManager::class.java).primaryClipDescription?.timestamp ?: return 0
        if (!always && time == Store.clipTime) return null
        val text = clip()
        if (text.isNullOrEmpty()) return 0
        val known = Store.knows(text)
        Store.clip(text, time)
        if (!always && known) return null
        io.execute { Native.sendClipboard(s, text) }
        return text.length
    }

    fun say(t: String) {
        notice = t
        main.removeCallbacks(hush)
        main.postDelayed(hush, 2500)
    }
    private val hush = Runnable { notice = null }

    // ------------------------------------------------------------ app in front or not

    private val sleep = Runnable {
        if (phase == Phase.Live || phase == Phase.Reconnecting) {
            // Android stops apps in the background at will; leaving in order and coming back is quicker.
            val t = target
            val v = viewer
            drop()
            target = t
            resume = v
        }
    }
    fun entered() {
        foreground = true
        main.removeCallbacks(sleep)
        Updates.entered()
        Discovery.start()
        val back = resume
        resume = false
        val fresh = leftAt == 0L || SystemClock.elapsedRealtime() - leftAt > 20_000
        if (Store.auto && fresh && !excursion && phase == Phase.Idle) { problem = null; page = Page.PC; await(true) }
        else if (Store.auto) await(waiting)
        else if (back) target?.let(open)
        excursion = false
    }
    fun left() {
        foreground = false
        leftAt = SystemClock.elapsedRealtime()
        input(Key.RELEASE_ALL, 0, 0)
        Discovery.stop()
        Updates.left()
        record()
        main.postDelayed(sleep, 20_000)
    }
}
