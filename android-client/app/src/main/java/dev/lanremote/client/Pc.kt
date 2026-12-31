// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

private class Entry(val id: String, val name: String, val address: String, val port: Int, val saved: SavedHost?, val found: Boolean, val busy: Boolean) {
    val target get() = Target(name, address, port, saved?.keyBytes)
}

/** Words on the left, one large picture on the right: the shape of every calm page. */
@Composable
fun Calm(dot: Color, status: String, title: String, text: String, right: @Composable BoxScope.() -> Unit, tall: Boolean = false, actions: @Composable ColumnScope.() -> Unit) {
    if (!Look.wide) return Small(dot, status, title, text, right, tall, actions)
    Row(Modifier.fillMaxSize().padding(horizontal = 48.dp).padding(bottom = 48.dp), Arrangement.spacedBy(48.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
        Column(Modifier.width(400.dp)) {
            Dot(dot, status)
            Txt(title, T.title, modifier = Modifier.padding(top = 16.dp, bottom = 8.dp), lines = 2)
            Txt(text, T.body, C.muted, Modifier.padding(bottom = 32.dp))
            actions()
        }
        Box(Modifier.weight(1f).widthIn(max = 740.dp).aspectRatio(740f / 462).clip(panel).background(C.raised), Alignment.Center, content = right)
    }
}

/** The same on a phone. [tall] is for a picture that needs more height than a desktop does. */
@Composable
private fun Small(dot: Color, status: String, title: String, text: String, right: @Composable BoxScope.() -> Unit, tall: Boolean, actions: @Composable ColumnScope.() -> Unit) {
    @Composable fun words(gap: Dp, under: Dp) {
        Dot(dot, status)
        Txt(title, T.title, modifier = Modifier.padding(top = gap), lines = 2)
        if (text.isNotEmpty()) Txt(text, T.body, C.muted, Modifier.padding(top = 8.dp))
        Spacer(Modifier.height(under))
    }
    if (Look.upright) Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(top = 16.dp, bottom = 16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Column(Modifier.widthIn(max = 560.dp)) {
            Box(Modifier.fillMaxWidth().then(if (tall) Modifier.height(304.dp) else Modifier.aspectRatio(1.6f)).clip(panel).background(C.raised), Alignment.Center, content = right)
            Spacer(Modifier.height(24.dp))
            words(8.dp, 24.dp)
            actions()
        }
    } else Row(Modifier.fillMaxSize().padding(horizontal = 20.dp), Arrangement.spacedBy(32.dp), Alignment.CenterVertically) {
        Column(Modifier.width(300.dp).verticalScroll(rememberScrollState()).padding(vertical = 8.dp)) { words(4.dp, 16.dp); actions() }
        Box(Modifier.weight(1f).padding(bottom = 16.dp), Alignment.Center) { Box(Modifier.aspectRatio(1.6f).clip(panel).background(C.raised), Alignment.Center, content = right) }
    }
}

@Composable
private fun Drawing(i: ImageVector) = Icon(i, if (Look.wide) 144.dp else 96.dp, C.muted)

/** The last picture of the desktop, or a drawing if there is none. */
@Composable
private fun Desktop(id: String?, onClick: (() -> Unit)?) {
    val b = if (Store.lock) null else LastPicture[id]
    Box(Modifier.fillMaxSize().then(if (onClick != null) Modifier.press(onClick = onClick) else Modifier), Alignment.Center) {
        if (b != null) Image(b, "The last picture of the desktop", Modifier.fillMaxSize(), contentScale = ContentScale.Crop, filterQuality = FilterQuality.Medium) else Drawing(Icons.monitor)
    }
}

@Composable
fun PcPage(connect: (Target) -> Unit) {
    var typing by remember { mutableStateOf(false) }
    val t = Remote.target
    val problem = Remote.problem
    when {
        Remote.phase != Phase.Idle -> Calm(
            if (Remote.phase == Phase.Live) C.ok else C.muted, if (Remote.phase == Phase.Live) "Connected" else "Reconnecting", t?.name ?: "",
            "Your desktop is still open in the background.", { Desktop(t?.key?.let { Native.beaconId(it) }) { Remote.showViewer(true) } },
        ) {
            Btn("Return to desktop", Kind.Primary, Modifier.fillMaxWidth()) { Remote.showViewer(true) }
            Btn("Disconnect", Kind.Quiet, Modifier.fillMaxWidth().padding(top = 8.dp)) { Remote.disconnect() }
        }
        problem != null -> Calm(C.bad, problem.title, problem.target.name, problem.text, { Drawing(Icons.unplugged) }) {
            Btn("Try again", Kind.Primary, Modifier.fillMaxWidth()) { connect(problem.target) }
            Btn("Back", Kind.Quiet, Modifier.fillMaxWidth().padding(top = 8.dp)) { Remote.problem = null }
        }
        else -> Choose({ typing = true }, connect)
    }
    if (typing) AddressDialog({ typing = false }) { typing = false; connect(it) }
}

@Composable
private fun Choose(type: () -> Unit, connect: (Target) -> Unit) {
    var chosen by remember { mutableStateOf<String?>(null) }
    val found = Discovery.found
    val list = Store.recent.map { h -> val f = found[h.id]; Entry(h.id, f?.name ?: h.name, f?.address ?: h.address, f?.port ?: h.port, h, f != null, f?.busy == true) } +
        found.values.filter { f -> Store.hosts.none { it.id == f.id } }.sortedBy { it.name }.map { Entry(it.id, it.name, it.address, it.port, null, true, it.busy) }
    val e = list.find { it.id == chosen } ?: list.firstOrNull { it.found } ?: list.firstOrNull()
    val offline = Discovery.wifi == null

    // Announcements arrive every few seconds; the PC itself answers at once.
    var answers by remember(e?.id, e?.address) { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(e?.id, e?.address, e?.port, Discovery.since) {
        if (e != null) while (true) { answers = withContext(Dispatchers.IO) { Discovery.probe(e.address, e.port) } != null; delay(4000) }
    }
    @Composable fun search() {
        Btn("Search again", modifier = Modifier.fillMaxWidth()) { answers = null; Discovery.restart(); Remote.await(true); Remote.say("Searching your network") }
        Btn("Enter address", Kind.Quiet, Modifier.fillMaxWidth().padding(top = 8.dp), onClick = type)
    }
    @Composable fun others() {
        if (list.size > 1) Row(Modifier.padding(top = 24.dp), Arrangement.spacedBy(8.dp)) {
            list.forEach { o -> Box(Modifier.weight(1f, false).height(48.dp).clip(CircleShape).background(if (o.id == e?.id) C.high else C.raised).press { chosen = o.id }.padding(horizontal = 20.dp), Alignment.Center) { Txt(o.name, T.small, if (o.id == e?.id) C.text else C.muted, lines = 1) } }
        }
    }
    when {
        offline -> Calm(C.muted, "No Wi-Fi", "You are offline", "Connect the ${Look.device} to the same Wi-Fi as your PC.", { Drawing(Icons.unplugged) }) { search() }
        e == null -> Calm(C.muted, "Searching", "Looking for your PC", "Start LAN Remote on your PC and keep both devices on the same network.", { Drawing(Icons.monitor) }) { search() }
        // Nothing is claimed before the first answer or silence.
        answers == null && !e.found -> Calm(C.muted, "Searching", e.name, "Looking for your PC on this network.", { Desktop(e.id, null) }) { search(); others() }
        answers == false -> Calm(
            C.muted, "Not found", e.name,
            "Your PC may be asleep or on another network. " + if (Remote.waiting) "We will connect as soon as it appears." else "It shows up here when it is back.",
            { Drawing(Icons.asleep) },
        ) { search(); others() }
        e.saved == null -> Calm(C.ok, "New PC on your network", e.name, "Pair it once. After that it opens by itself.", { Drawing(Icons.monitor) }) {
            Btn("Pair", Kind.Primary, Modifier.fillMaxWidth()) { connect(e.target) }
            others()
        }
        else -> Calm(C.ok, "On, same network", e.name, if (!Look.wide && !e.busy) "" else if (e.busy) "Another device is using it right now." else if (LastPicture[e.id] != null) "Pick up where you left off." else "Your desktop is ready.", { Desktop(e.id) { connect(e.target) } }) {
            Btn("Open desktop", Kind.Primary, Modifier.fillMaxWidth()) { connect(e.target) }
            Row(Modifier.fillMaxWidth().padding(top = if (Look.wide) 8.dp else 16.dp).height(if (Look.wide || Look.upright) 56.dp else 48.dp).press(androidx.compose.ui.semantics.Role.Switch) { auto(!Store.auto) }, Arrangement.SpaceBetween, Alignment.CenterVertically) { Txt("Connect automatically"); Switch(Store.auto) }
            others()
        }
    }
}
/** Switching it on applies from the next time the app is opened; nothing opens under the user's finger. */
fun auto(on: Boolean) { Store.auto(on); if (!on) Remote.await(false) }

@Composable
fun AddressDialog(close: () -> Unit, done: (Target) -> Unit) {
    var text by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    val m = Regex("""\s*(\d{1,3}(?:\.\d{1,3}){3})(?::(\d{1,5}))?\s*""").matchEntire(text)
    val address = m?.groupValues?.get(1)?.takeIf { a -> a.split(".").all { it.toInt() <= 255 } }
    val port = m?.groupValues?.get(2)?.toIntOrNull() ?: Discovery.PORT
    fun go() { if (address != null && port in 1..65535) done(Store.hosts.find { it.address == address && it.port == port }?.let { Target(it.name, it.address, it.port, it.keyBytes) } ?: Target(address, address, port, null)) }
    Dialog(close) {
        Column(Modifier.widthIn(max = 480.dp).fillMaxWidth().clip(panel).background(C.raised).padding(if (Look.wide) 32.dp else 24.dp)) {
            Txt("Enter address", T.panel)
            Txt("LAN Remote on your PC shows it under Network.", T.body, C.muted, Modifier.padding(top = 4.dp, bottom = 24.dp))
            BasicTextField(
                text, { text = it.take(40) }, Modifier.fillMaxWidth().height(56.dp).clip(round).background(C.high).border(2.dp, C.accent, round).focusRequester(focus), textStyle = T.body, singleLine = true, cursorBrush = SolidColor(C.accent),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go), keyboardActions = KeyboardActions(onGo = { go() }),
                decorationBox = { Box(Modifier.padding(horizontal = 16.dp), Alignment.CenterStart) { if (text.isEmpty()) Txt("192.168.1.20", T.body, C.disabled); it() } },
            )
            Row(Modifier.fillMaxWidth().padding(top = 24.dp), Arrangement.spacedBy(8.dp, Alignment.End)) { Btn("Cancel", Kind.Quiet, onClick = close); Btn("Connect", Kind.Primary, enabled = address != null) { go() } }
        }
    }
    LaunchedEffect(Unit) { focus.requestFocus() }
}

// ---------------------------------------------------------------- pairing

@Composable
fun PairPage(p: Pairing) {
    var code by remember(p) { mutableStateOf("") }
    var error by remember(p) { mutableStateOf<String?>(null) }
    var waiting by remember(p) { mutableStateOf(false) }
    var dead by remember(p) { mutableStateOf(false) }
    fun send() {
        waiting = true
        Remote.pair(code) { r ->
            waiting = false
            if (r == 0) return@pair
            val left = -20 - r
            error = when {
                r <= -20 && left == 0 -> "That was not the code. Make a new one on your PC."
                r <= -20 -> "That was not the code. You have $left more ${if (left == 1) "try" else "tries"}."
                r == -15 -> "Your PC shows no code. Open LAN Remote there."
                r == -16 -> "That code is too old. Make a new one on your PC."
                else -> "Your PC closed the connection. Go back and try again.".also { dead = true }
            }
        }
    }
    fun press(d: String) {
        if (waiting || dead) return
        if (error != null) { error = null; code = "" }
        if (d == "<") code = code.dropLast(1) else if (code.length < 6) code += d
        if (code.length == 6) send()
    }
    if (!Look.wide) return SmallPair(p.target.name, code, error, waiting, ::press)
    Column(Modifier.fillMaxSize().padding(horizontal = 48.dp)) {
        Box(Modifier.height(72.dp), Alignment.Center) { RoundBtn(Icons.back, "Back") { Remote.cancelPairing() } }
        Row(Modifier.weight(1f).fillMaxWidth().padding(bottom = 48.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Column(Modifier.width(560.dp)) {
                Txt("Say hello to ${p.target.name}", T.title, lines = 2)
                Txt("Type the six digits you see on your PC. If there are none, open LAN Remote there.", T.body, C.muted, Modifier.padding(top = 8.dp, bottom = 32.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    repeat(6) { i ->
                        val line = if (error != null) C.bad else if (i == code.length && !waiting) C.accent else Color.Transparent
                        Box(Modifier.size(72.dp, 88.dp).clip(round).background(C.raised).border(2.dp, line, round), Alignment.Center) { Txt(code.getOrNull(i)?.toString() ?: "", T.title, if (waiting) C.muted else C.text) }
                    }
                }
                Txt(error ?: if (waiting) "Checking" else "", T.body, if (error != null) C.bad else C.muted, Modifier.padding(top = 16.dp).heightIn(min = 52.dp))
            }
            Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                listOf("123", "456", "789", " 0<").forEach { row ->
                    Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        row.forEach { k ->
                            if (k == ' ') Spacer(Modifier.size(88.dp))
                            else Box(Modifier.size(88.dp).clip(CircleShape).background(C.raised).press { press(k.toString()) }, Alignment.Center) { if (k == '<') Icon(Icons.erase) else Txt(k.toString(), T.fact) }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SmallPair(name: String, code: String, error: String?, waiting: Boolean, press: (String) -> Unit) {
    @Composable fun words() {
        Arrow { Remote.cancelPairing() }
        Txt("Type the code", T.title, modifier = Modifier.padding(top = if (Look.upright) 8.dp else 4.dp, bottom = if (Look.upright) 8.dp else 4.dp))
        Txt(error ?: if (waiting) "Checking" else "$name shows six digits.", T.body, if (error != null) C.bad else C.muted, lines = 3)
    }
    @Composable fun boxes(modifier: Modifier, gap: Arrangement.Horizontal) = Row(modifier, gap) {
        repeat(6) { i ->
            val line = if (error != null) C.bad else if (i == code.length && !waiting) C.accent else Color.Transparent
            Box(Modifier.size(48.dp, 60.dp).clip(round).background(C.raised).border(2.dp, line, round), Alignment.Center) { Txt(code.getOrNull(i)?.toString() ?: "", T.panel, if (waiting) C.muted else C.text) }
        }
    }
    @Composable fun keys(size: Dp, gap: Dp) = Column(verticalArrangement = Arrangement.spacedBy(gap)) {
        listOf("123", "456", "789", " 0<").forEach { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(gap)) {
                row.forEach { k ->
                    if (k == ' ') Spacer(Modifier.size(size))
                    else {
                        val touch = remember { MutableInteractionSource() }
                        val down by touch.collectIsPressedAsState()
                        val fill = if (down) C.pressed else if (k == '<') Color.Transparent else C.raised
                        Box(Modifier.size(size).clip(CircleShape).background(fill).clickable(touch, null) { press(k.toString()) }, Alignment.Center) { if (k == '<') Icon(Icons.erase) else Txt(k.toString(), T.panel) }
                    }
                }
            }
        }
    }
    if (Look.upright) Column(Modifier.fillMaxSize().padding(horizontal = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Column(Modifier.widthIn(max = 480.dp).fillMaxWidth()) { words(); boxes(Modifier.fillMaxWidth().padding(top = 32.dp), Arrangement.SpaceBetween) }
        Spacer(Modifier.weight(1f))
        keys(72.dp, 16.dp)
        Spacer(Modifier.height(32.dp))
    } else Row(Modifier.fillMaxSize().padding(horizontal = 20.dp), Arrangement.spacedBy(32.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) { words(); boxes(Modifier.padding(top = 24.dp), Arrangement.spacedBy(8.dp)) }
        Box(Modifier.weight(1f), Alignment.Center) { keys(64.dp, 12.dp) }
    }
}

/** The way back on a phone: the arrow stands on the page's edge, the area that reacts reaches over it. */
@Composable
fun Arrow(onClick: () -> Unit) = Box(Modifier.padding(top = if (Look.upright) 8.dp else 0.dp).offset(x = (-12).dp).size(48.dp).press(onClick = onClick), Alignment.Center) { Icon(Icons.back) }

/** A phone that knows no PC yet. */
@Composable
fun FirstPc(connect: (Target) -> Unit) {
    var typing by remember { mutableStateOf(false) }
    val list = Discovery.found.values.sortedBy { it.name }
    Column(Modifier.fillMaxSize().padding(horizontal = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Column(Modifier.weight(1f).widthIn(max = 560.dp).verticalScroll(rememberScrollState())) {
            Txt("Choose your PC", T.title, modifier = Modifier.padding(top = 24.dp, bottom = 8.dp))
            Txt(if (Discovery.wifi == null) "Connect this ${Look.device} to the same Wi-Fi as your PC." else "Both must be on the same Wi-Fi.", T.body, C.muted, Modifier.padding(bottom = 32.dp))
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                list.forEach { f ->
                    Row(Modifier.fillMaxWidth().height(72.dp).clip(panel).background(C.raised).press { connect(Target(f.name, f.address, f.port, null)) }.padding(horizontal = 20.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) { Icon(Icons.screen); Txt(f.name, T.nav, lines = 1) }
                }
                if (list.isEmpty()) {
                    Dot(C.accent, "Looking for your PC")
                    Txt("LAN Remote must be open on your PC. Get it there at github.com/ztcxzc/link.", T.body, C.muted)
                }
            }
        }
        Btn("My PC is not here", Kind.Quiet, Modifier.padding(vertical = if (Look.upright) 32.dp else 8.dp)) { typing = true }
    }
    if (typing) AddressDialog({ typing = false }) { typing = false; connect(it) }
}

// ---------------------------------------------------------------- connecting and lost: the last picture, darkened

/** [progress] from 0 to 1, or null while there is nothing to count. */
@Composable
private fun Veil(picture: ImageBitmap?, title: String, text: String, progress: Float?, button: String, onClick: () -> Unit) =
    Box(Modifier.fillMaxSize().background(Color.Black).pointerInput(Unit) { awaitEachGesture { awaitFirstDown() } }, Alignment.Center) {
        if (picture != null) Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        Box(Modifier.fillMaxSize().background(C.veil))
        Column(Modifier.padding(Look.margin), horizontalAlignment = Alignment.CenterHorizontally) {
            Txt(title, T.title, align = TextAlign.Center)
            Txt(text, T.body, C.muted, Modifier.padding(top = 8.dp, bottom = 24.dp), align = TextAlign.Center)
            val bar = Modifier.size(240.dp, 3.dp)
            if (progress != null) {
                val at by animateFloatAsState(progress, tween(200, easing = slide), label = "")
                Box(bar.drawBehind { track(0f, at) })
            } else {
                val at by rememberInfiniteTransition(label = "").animateFloat(-.35f, 1f, infiniteRepeatable(tween(1400, easing = LinearEasing), RepeatMode.Restart), label = "")
                Box(bar.drawBehind { track(at.coerceAtLeast(0f), (at + .35f).coerceAtMost(1f)) })
            }
            Btn(button, Kind.Quiet, Modifier.padding(top = 16.dp), onClick = onClick)
        }
    }
private fun androidx.compose.ui.graphics.drawscope.DrawScope.track(from: Float, to: Float) {
    val r = CornerRadius(size.height / 2)
    drawRoundRect(C.pressed, cornerRadius = r)
    drawRoundRect(C.accent, Offset(from * size.width, 0f), Size((to - from) * size.width, size.height), r)
}
private fun picture() = LastPicture[Remote.target?.key?.let { Native.beaconId(it) }]

@Composable
fun Connecting(): Unit = Veil(picture(), Remote.target?.name ?: "", if (Remote.asking) "Accept the request on your PC" else "Connecting", (Remote.steps.size + 1f) / (STEPS.size + 1), "Cancel") { Remote.disconnect() }

@Composable
fun Lost(): Unit = Veil(
    picture(), "One moment",
    if (Discovery.wifi == null) "The Wi-Fi dropped. Bringing your desktop back." else "Your PC stopped answering. Bringing your desktop back.",
    null, "Stop trying",
) { Remote.disconnect() }
