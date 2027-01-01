// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

/** Runs outside the page, so that leaving it does not end a test. */
object NetTest : TestEvents, SessionEvents {
    val points = mutableStateListOf<Pair<Float, Float>>()
    var result by mutableStateOf<IntArray?>(null)
    var running by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)
    var seconds by mutableStateOf(30)
    var every by mutableStateOf(200)
    var ran by mutableStateOf(30 to 200)
    private val main = android.os.Handler(android.os.Looper.getMainLooper())

    fun run(t: Target) {
        if (running) return
        running = true; error = null; result = null; points.clear(); ran = seconds to every
        kotlin.concurrent.thread(name = "test") {
            val c = Native.connect(t.address, t.port, Store.identity, android.os.Build.MODEL, android.os.Build.MODEL, t.key, 2, this)
            val r = if (c > 0) Native.test(c, seconds, every, this) else null
            main.post {
                running = false
                if (r != null) result = r else error = if (c < 0) Remote.describe(c.toInt(), t).text else "The test broke off. UDP between the two devices may be blocked."
            }
        }
    }
    override fun onSample(number: Int, micros: Int) { main.post { points += (number * ran.second / 1000f / ran.first).coerceAtMost(1f) to micros / 1000f } }
    override fun onAsking() {}
    override fun onStream(codec: Int, width: Int, height: Int, screenWidth: Int, screenHeight: Int, fps: Int, attention: Boolean, gaming: Boolean) {}
    override fun onPointer(x: Int, y: Int, visible: Boolean, shape: Int, held: Boolean) {}
    override fun onPlaying(name: String?) {}
    override fun onCursorShape(id: Int, width: Int, height: Int, hotX: Int, hotY: Int, rgba: ByteArray) {}
    override fun onClipboard(text: String) {}
    override fun onClosed(reason: Int) {}
    override fun onRunTest() {}
}

/** One word for how good the path is, and what to do about it. */
private class Grade(val word: String, val text: String, val color: Color)

private fun grade(loss: Float, slow: Boolean, breaks: Boolean): Grade {
    val far = if (Discovery.wifi?.band == "2.4 GHz") "Your ${Look.device} is on 2.4 GHz. The 5 GHz Wi-Fi is much steadier." else "Moving the ${Look.device} closer to the router usually helps."
    return when {
        loss >= 3 || breaks -> Grade("Unsteady", "Some of the picture gets lost on the way. $far", C.bad)
        loss >= 0.5f || slow -> Grade("Good", "It works, with a little more delay than this network can do at its best.", C.ok)
        else -> Grade("Excellent", "Your PC and ${Look.device} are talking without any trouble.", C.ok)
    }
}

@Composable
fun ConnectionPage() {
    var details by remember { mutableStateOf(false) }
    if (details) return Details { details = false }
    val host = currentHost()
    val s = Remote.stats?.takeIf { Remote.phase == Phase.Live }
    val r = NetTest.result
    val w = Discovery.wifi
    val signal = when { w == null -> "No network"; !w.wifi -> "By cable"; w.rssi > -60 -> "Strong Wi-Fi"; w.rssi > -72 -> "Fair Wi-Fi"; else -> "Weak Wi-Fi" }
    val old = remember(Store.history.size) { Store.samples().takeLast(60) }

    val g: Grade
    val status: String
    val points: List<Pair<Float, Float>>
    val title: String
    val top: Float
    val facts: List<Pair<String, String>>
    when {
        NetTest.running || r != null -> {
            val answered = r != null && r[0] > r[1]
            val loss = r?.let { 100f * it[1] / it[0].coerceAtLeast(1) }
            g = when {
                NetTest.running -> Grade("Testing", "Small packets travel to your PC and back for ${NetTest.ran.first} seconds. Then the speed is measured.", C.accent)
                !answered -> Grade("No answer", "Nothing came back from your PC. A guest network on the router can keep the two apart.", C.bad)
                else -> grade(loss!!, r!![2] > 12_000 || r[6] in 1..79, r[7] > 0)
            }
            status = if (NetTest.running) "One moment" else "Test result"
            points = NetTest.points; title = "Round trip"; top = scale(points, 60f)
            facts = listOf((if (answered) ms(r!![2] / 1000f) else "–") to "There and back", (if (r != null && r[6] > 0) "${r[6]}" else "–") to "Mbit per second", (loss?.let(::percent) ?: "–") to "Lost on the way")
        }
        s != null || old.isNotEmpty() -> {
            val now = if (s != null) Remote.samples.takeLast(60) else old
            val seen = now.filter { it.total > 0 }
            points = seen.mapIndexed { i, x -> i / (if (s != null) 59f else (seen.size - 1).coerceAtLeast(1).toFloat()) to x.total }
            title = "Delay"; top = scale(points, 60f)
            fun avg(f: (Sample) -> Float) = if (now.isEmpty()) 0f else now.map(f).average().toFloat()
            val total = s?.total?.takeIf { it > 0 } ?: seen.lastOrNull()?.total
            // Judged over a minute; a single lost packet is not a verdict.
            g = grade(avg { it.loss }, (if (seen.isEmpty()) 0f else seen.map { it.total }.average().toFloat()) > 80, false)
            status = if (s != null) "Right now" else "Last time"
            // While the desktop is hidden the PC sends fewer pictures on purpose; that says nothing about the path.
            val fps = seen.lastOrNull { it.frameTime > 0 }?.let { 1000 / it.frameTime }
            facts = listOf((total?.let(::ms) ?: "–") to "Delay", (fps?.let { "%.0f".format(it) } ?: "–") to "Pictures per second", percent(avg { it.loss }) to "Lost on the way")
        }
        else -> {
            g = Grade(if (host == null) "No PC yet" else "Not tested yet", if (host == null) "Pair a PC first. Then the path to it can be tested." else "Test how well this ${Look.device} and ${host.name} reach each other.", C.muted)
            status = "Connection"; points = emptyList(); title = "Delay"; top = 60f
            facts = listOf("–" to "Delay", "–" to "Pictures per second", "–" to "Lost on the way")
        }
    }
    Calm(if (status == "Last time") C.muted else g.color, status, g.word, NetTest.error?.takeIf { !NetTest.running } ?: g.text, {
        val all = facts + ((w?.band ?: "–") to signal)
        if (!Look.wide) Column(Modifier.fillMaxSize().padding(16.dp), Arrangement.spacedBy(12.dp)) {
            Txt(title, T.nav)
            Curve(points, top, "%.0f ms".format(top), "0 ms", Modifier.fillMaxWidth().weight(1f))
            all.chunked(2).forEach { row -> Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) { row.forEach { (v, n) -> Column(Modifier.weight(1f)) { Txt(v, T.fact, lines = 1); Txt(n, T.small, C.muted, lines = 1) } } } }
        } else Column(Modifier.fillMaxSize().padding(32.dp), Arrangement.SpaceBetween) {
            Column(Modifier.weight(1f), Arrangement.spacedBy(16.dp)) {
                Txt(title, T.panel)
                Curve(points, top, "%.0f ms".format(top), "0 ms", Modifier.fillMaxWidth().weight(1f))
            }
            Row(Modifier.padding(top = 24.dp), Arrangement.spacedBy(16.dp)) {
                all.forEach { (v, n) -> Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) { Txt(v, T.fact, lines = 1); Txt(n, T.small, C.muted, lines = 1) } }
            }
        }
    }, tall = true) {
        if (NetTest.running) Btn("Stop", modifier = Modifier.fillMaxWidth()) { Native.stopTest() }
        else Btn("Test connection", Kind.Primary, Modifier.fillMaxWidth(), enabled = host != null && w != null) { NetTest.run(host!!.target()) }
        Btn("Show details", Kind.Quiet, Modifier.fillMaxWidth().padding(top = 8.dp)) { details = true }
    }
}
private fun scale(points: List<Pair<Float, Float>>, least: Float): Float {
    // One late packet must not flatten the whole line.
    val high = points.map { it.second }.sorted().let { if (it.isEmpty()) 0f else it[(it.size * 98 / 100).coerceAtMost(it.lastIndex)] }
    return listOf(least, 100f, 200f, 400f, 800f, 1600f).first { it >= high || it == 1600f }
}

// ---------------------------------------------------------------- details

@Composable
private fun Box(title: String, modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) = Column(modifier.clip(panel).background(C.raised).padding(if (Look.wide) 32.dp else 20.dp, if (Look.wide) 24.dp else 16.dp)) {
    Txt(title, T.panel, modifier = Modifier.padding(bottom = 12.dp)); content()
}

/** Side by side where there is room, otherwise one below the other. */
@Composable
private fun Two(same: Boolean, a: @Composable (Modifier) -> Unit, b: @Composable (Modifier) -> Unit) =
    if (Look.wide) Row(if (same) Modifier.height(IntrinsicSize.Min) else Modifier, Arrangement.spacedBy(24.dp)) { val m = Modifier.weight(1f).then(if (same) Modifier.fillMaxHeight() else Modifier); a(m); b(m) }
    else Column(verticalArrangement = Arrangement.spacedBy(16.dp)) { a(Modifier.fillMaxWidth()); b(Modifier.fillMaxWidth()) }

@Composable
private fun Games(format: String, t: Timing) {
    val end = androidx.compose.ui.text.style.TextAlign.End
    @Composable fun row(name: String, a: String, b: String, c: String, head: Boolean = false) = Row(Modifier.fillMaxWidth().height(40.dp), verticalAlignment = Alignment.CenterVertically) {
        val (style, ink) = if (head) T.small to C.muted else (if (Look.wide) T.body else T.small) to C.text
        Txt(name, style, ink, Modifier.weight(1.4f), 1)
        listOf(a, b, c).forEach { Txt(it, style, ink, Modifier.weight(1f), 1, end) }
    }
    row("", "Half", "95 of 100", "Slowest", true)
    listOf("Taking the picture" to t.capture, "Its colours" to t.colour, "Packing it" to t.encode, "On the way" to t.network, "Unpacking it" to t.decode, "Showing it" to t.display, "Altogether" to t.total, "Touch to picture" to t.response)
        .forEach { (n, v) -> row(n, ms(v.half), ms(v.p95), ms(v.most)) }
    Row(Modifier.fillMaxWidth().padding(top = 16.dp), Arrangement.spacedBy(16.dp)) {
        @Composable fun fact(n: String, v: String) = Column(Modifier.weight(1f)) { Txt(n, T.small, C.muted, lines = 1); Txt(v, if (Look.wide) T.panel else T.body, lines = 1) }
        fact("Format", format); fact("Data", mbps(t.mbps)); fact("Peak", mbps(t.peak)); fact("In one hour", "%.0f GB".format(t.mbps * 3600 / 8 / 1000))
    }
    Txt("From the last second you played. Times across both devices are estimates.", T.small, C.muted, Modifier.padding(top = 16.dp))
}

@Composable
private fun Details(back: () -> Unit) {
    BackHandler(onBack = back)
    val r = NetTest.result
    val w = Discovery.wifi
    val on = w?.wifi == true
    val host = currentHost()
    val live = Remote.samples.isNotEmpty()
    val old = remember(Store.history.size) { Store.samples() }
    val data = if (live) Remote.samples.toList() else old
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Look.margin).padding(top = 8.dp, bottom = Look.margin), Arrangement.spacedBy(if (Look.wide) 24.dp else 16.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) { if (Look.wide) RoundBtn(Icons.back, "Back", onClick = back) else Arrow(back); Txt("Details", T.title) }
        Two(true, { m ->
            Box("Test", m) {
                fun v(i: Int) = r?.let { ms(it[i] / 1000f) } ?: "–"
                Fact("Average, there and back", v(2)); Fact("Fastest", v(3)); Fact("Slowest", v(4)); Fact("Unevenness", v(5))
                Fact("Lost", r?.let { "${it[1]} of ${it[0]}" } ?: "–"); Fact("Speed", r?.let { if (it[6] > 0) "${it[6]} Mbps" else "Not measured" } ?: "–")
                NetTest.error?.let { Txt(it, T.small, C.bad) }
                Row(Modifier.fillMaxWidth().padding(top = 16.dp), Arrangement.spacedBy(16.dp)) {
                    Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) { Txt("How long", T.small, C.muted); Choice(listOf(10, 30, 60), NetTest.seconds, { "$it s" }, Modifier.fillMaxWidth(), C.bg, { NetTest.running }) { NetTest.seconds = it } }
                    Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) { Txt(if (Look.wide) "A packet every" else "Packet every, ms", T.small, C.muted); Choice(listOf(20, 200, 500), NetTest.every, { if (Look.wide) "$it ms" else "$it" }, Modifier.fillMaxWidth(), C.bg, { NetTest.running }) { NetTest.every = it } }
                }
                if (NetTest.running) Btn("Stop", modifier = Modifier.fillMaxWidth().padding(top = 16.dp)) { Native.stopTest() }
                else Btn("Test connection", Kind.Primary, Modifier.fillMaxWidth().padding(top = 16.dp), enabled = host != null && w != null) { NetTest.run(host!!.target()) }
            }
        }, { m ->
            Column(m, Arrangement.spacedBy(if (Look.wide) 24.dp else 16.dp)) {
                Box("Wi-Fi", Modifier.fillMaxWidth()) {
                    Fact("Band", w?.band ?: "Offline")
                    if (on) { Fact("Channel", if (w!!.channel > 0) "${w.channel}" else "–"); Fact("Kind", w.standard); Fact("Signal", "${w.rssi} dBm"); Fact("Link speed", "${w.mbps} Mbps") }
                }
                Box("PC", Modifier.fillMaxWidth().then(if (Look.wide) Modifier.weight(1f) else Modifier)) {
                    Fact("Name", host?.name ?: "None yet")
                    if (host != null) { Fact("Address", host.target().address); Fact("Connected by", if (host.wireless) "Wi-Fi" else "Cable") }
                    Remote.stream?.let { Fact("Picture", "${it.width} × ${it.height}, ${it.codec}") }
                }
            }
        })
        Remote.played?.let { (format, t) -> Box("Gaming Mode", Modifier.fillMaxWidth()) { Games(format, t) } }
        Remote.stats?.takeIf { Remote.phase == Phase.Live }?.let { s ->
            Box("Where the time goes", Modifier.fillMaxWidth()) {
                val parts = listOf("Taking the picture" to s.capture, "Packing it" to s.encode, "On the way" to s.network, "Unpacking it" to s.decode, "Showing it" to s.display)
                val most = parts.maxOf { it.second }.coerceAtLeast(1f)
                parts.forEach { (n, v) ->
                    Row(Modifier.fillMaxWidth().height(44.dp), verticalAlignment = Alignment.CenterVertically) {
                        Txt(n, if (Look.wide) T.body else T.small, C.muted, Modifier.width(if (Look.wide) 200.dp else 120.dp), 1)
                        Box(Modifier.weight(1f)) { Box(Modifier.fillMaxWidth((v / most).coerceIn(.005f, 1f)).height(6.dp).clip(CircleShape).background(C.accent)) }
                        Txt(ms(v), T.nav, modifier = Modifier.width(if (Look.wide) 96.dp else 72.dp), align = androidx.compose.ui.text.style.TextAlign.End)
                    }
                }
            }
        }
        if (data.size > 1) {
            val from = data.first().time
            val span = (data.last().time - from).coerceAtLeast(1000)
            // At most one point per few pixels; more cannot be seen.
            val every = (data.size + 199) / 200
            fun line(of: List<Sample> = data, f: (Sample) -> Float) = of.chunked(every) { g -> (g.last().time - from) / span.toFloat() to g.map(f).average().toFloat() }
            val which = if (live) "This session" else "Last session"
            @Composable fun chart(title: String, points: List<Pair<Float, Float>>, top: Float, a: String, b: String, m: Modifier, step: Boolean = false) = Box(title, m) { Curve(points, top, a, b, Modifier.fillMaxWidth().height(120.dp), step); Txt("$which, ${length(span / 1000)}", T.small, C.muted, Modifier.padding(top = 12.dp)) }
            val d = line(data.filter { it.total > 0 }) { it.total }; val dt = scale(d, 60f)
            val f = line { it.frameTime }; val ft = scale(f, 40f)
            Two(false, { chart("Delay", d, dt, "%.0f ms".format(dt), "0 ms", it) }, { chart("Time between pictures", f, ft, "%.0f ms".format(ft), "0 ms", it) })
            val b = line { it.mbps }; val bt = scale(b, 50f)
            Two(false, { chart("Data", b, bt, "%.0f Mbps".format(bt), "0", it) }, { m -> chart("Temperature", data.map { (it.time - from) / span.toFloat() to it.thermal.toFloat() }, 3f, "Hot", "Cool", m, true) })
        }
        if (Store.history.isNotEmpty()) Box("Earlier sessions", Modifier.fillMaxWidth()) {
            Store.history.take(30).forEach {
                if (!Look.wide) Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
                    Txt("${day(it.start)}, ${hour(it.start)}"); Txt("${it.host}, ${length(it.seconds.toLong())}", T.small, C.muted, lines = 1)
                    Txt("${ms(it.rtt)}, ${percent(it.loss)} lost, ${mbps(it.mbps)}", T.small, C.muted, lines = 1)
                } else Row(Modifier.fillMaxWidth().height(64.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                    Column { Txt("${day(it.start)}, ${hour(it.start)}"); Txt("${it.host}, ${length(it.seconds.toLong())}", T.small, C.muted) }
                    Txt("${ms(it.rtt)} there and back, ${percent(it.loss)} lost, ${mbps(it.mbps)}", T.small, C.muted)
                }
            }
        }
    }
}
