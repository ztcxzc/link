// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.delay

private enum class Menu { Touch, Zoom, Quality, Gaming, Keys, More }

/** What a keyboard without these keys, or Android, would not let through. Pressed together, in this order. */
private val combinations = listOf(
    Triple("Last window", "Alt + Tab", listOf(Keys.ALT, 0x09)), Triple("All windows", "Win + Tab", listOf(Keys.WIN, 0x09)), Triple("Start", "Win", listOf(Keys.WIN)),
    Triple("Show the desktop", "Win + D", listOf(Keys.WIN, 0x44)), Triple("Full screen", "Alt + Enter", listOf(Keys.ALT, 0x0D)), Triple("Close the window", "Alt + F4", listOf(Keys.ALT, 0x73)),
    Triple("Task Manager", "Ctrl + Shift + Esc", listOf(Keys.CTRL, Keys.SHIFT, 0x1B)),
)

@Composable
fun Viewer(go: (Page) -> Unit) {
    // Shown by itself the first time, so that everyone learns that it exists.
    var bar by remember { mutableStateOf(!Store.shown) }
    var menu by remember { mutableStateOf<Menu?>(null) }
    var keyboard by remember { mutableStateOf(false) }
    var own by remember { mutableStateOf(false) }
    var desktop by remember { mutableStateOf<RemoteView?>(null) }
    val session = Remote.session
    val stream = Remote.stream
    val id = Remote.target?.key?.let { Native.beaconId(it) }
    fun close() { bar = false; menu = null; if (!Store.shown) Store.shown() }
    fun keyboard(on: Boolean) {
        keyboard = on
        if (!on) { own = false; desktop?.systemKeyboard(false) } else if (!Look.wide) { own = true; desktop?.systemKeyboard(true) }
    }

    LaunchedEffect(Store.scale, desktop) { desktop?.place() }
    LaunchedEffect(own) {
        // Android decides whether its keyboard shows, and the user can close it with Back.
        var seen = false
        var tries = 0
        while (own) {
            delay(200)
            val shown = desktop?.systemKeyboardShown == true
            if (shown) seen = true
            else if (seen || ++tries == 8) {
                desktop?.systemKeyboard(false)
                own = false
                if (!Look.wide) keyboard = false
                if (!seen) Remote.say("Android hides its keyboard while another one is connected")
            }
        }
    }
    // The picture for the first page: soon after the start, now and then, and when the user is about to leave.
    LaunchedEffect(session, Remote.phase == Phase.Live) {
        if (session != 0L && Remote.phase == Phase.Live && id != null) { delay(2500); while (true) { desktop?.keep(id); delay(60_000) } }
    }
    LaunchedEffect(bar) { if (bar && id != null && Remote.phase == Phase.Live) desktop?.keep(id) }
    BackHandler { if (menu != null) menu = null else if (bar) close() else if (keyboard) keyboard(false) else bar = true }

    BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black)) {
        val portrait = maxHeight > maxWidth
        // On a phone the keyboard lies over the desktop, which moves up as far as needed.
        val under = WindowInsets.ime.getBottom(LocalDensity.current)
        val lies = !Look.wide && keyboard
        val row = with(LocalDensity.current) { 52.dp.roundToPx() }
        val shape = (stream?.screenWidth ?: 16).toFloat() / (stream?.screenHeight ?: 10)
        Column(Modifier.fillMaxSize()) {
            AndroidView(
                { RemoteView(it).also { v -> desktop = v; v.onTouched = { close() } } },
                if (portrait) Modifier.fillMaxWidth().aspectRatio(shape) else Modifier.fillMaxWidth().weight(1f).padding(vertical = if (keyboard && !lies) 8.dp else 0.dp),
            ) { it.bind(session, stream); it.covered = if (lies && !portrait) under + row else 0 }
            if (portrait && !keyboard) Trackpad(Modifier.weight(1f))
            if (portrait && keyboard) Spacer(Modifier.weight(1f))
            if (keyboard && !lies) Keyboard(own, { own = !own; desktop?.systemKeyboard(own) }) { keyboard(false) }
        }
        if (lies) Box(Modifier.align(Alignment.BottomCenter).padding(bottom = with(LocalDensity.current) { under.toDp() })) { Keyboard(true, {}) { keyboard(false) } }
        if (Store.overlay) Numbers(Modifier.padding(if (Look.wide) 24.dp else 12.dp))
        if (!bar && !keyboard) Handle(Modifier.align(Alignment.CenterEnd)) { bar = true }
        AnimatedVisibility(bar, Modifier.align(Alignment.BottomCenter), slideInVertically(tween(200, easing = slide)) { it / 2 } + fadeIn(tween(200)), slideOutVertically(tween(150, easing = slide)) { it / 2 } + fadeOut(tween(120))) {
            Column(Modifier.padding(bottom = if (Look.wide) 24.dp else 12.dp, top = 12.dp), Arrangement.spacedBy(if (Look.wide) 16.dp else 12.dp), Alignment.CenterHorizontally) {
                menu?.let { m ->
                    Column(Modifier.weight(1f, false).width(if (m == Menu.More) 320.dp else 360.dp).heightIn(max = 560.dp).clip(panel).background(C.raised).swallow().verticalScroll(rememberScrollState()).padding(if (m == Menu.More) 8.dp else 24.dp), Arrangement.spacedBy(if (m == Menu.More) 0.dp else 8.dp)) {
                        when (m) {
                            Menu.Touch -> { Head("Touch"); Touch.entries.forEach { t -> Pick(t.label, t.text, t == Store.touch) { Store.touch(t) } } }
                            Menu.Zoom -> { Head("Zoom"); Scale.entries.forEach { s -> Pick(s.label, s.text, s == Store.scale) { Store.scale(s) } } }
                            // While a game is shown, everyday quality has nothing to say.
                            Menu.Gaming -> GamingMenu()
                            Menu.Quality -> if (Remote.playing != null) GamingMenu() else {
                                Head("Quality")
                                Profile.entries.forEach { p -> Pick(p.label, p.text, p == Store.profile) { Store.profile(p); Remote.applySettings() } }
                                LiveNumbers()
                            }
                            Menu.Keys -> {
                                Head("Shortcuts")
                                combinations.forEach { (name, keys, vks) -> Item(Icons.keyboard, name, keys) { close(); Keys.together(vks) } }
                            }
                            Menu.More -> {
                                Item(Icons.lock, "Ctrl Alt Del", if (stream?.attention == true) null else "Needs lock screen access. Switch it on in the PC app under Security.", stream?.attention == true) { Remote.secureAttention(); close() }
                                Item(Icons.keyboard, "Shortcuts", "Alt + Tab, Start and others") { menu = Menu.Keys }
                                val pad = Store.touch == Touch.Trackpad
                                Item(Icons.trackpad, "Trackpad mode", on = pad) { Store.touch(if (pad) Touch.Direct else Touch.Trackpad) }
                                Item(Icons.quality, "Gaming Mode", Store.gaming.label) { menu = Menu.Gaming }
                                Item(Icons.rotate, "Turn with the ${Look.device}", on = Store.rotate) { Store.rotate(!Store.rotate) }
                                Item(Icons.numbers, "Show live numbers", on = Store.overlay) { Store.overlay(!Store.overlay) }
                                Item(Icons.settings, "Settings") { go(Page.Settings) }
                            }
                        }
                    }
                }
                fun open(m: Menu) { menu = if (menu == m) null else m }
                fun paste() {
                    val n = Remote.shareClipboard(true)
                    close()
                    Remote.say(if (n == null || n == 0) "There is no text to paste on this ${Look.device}" else "Copied. Paste it on your PC.")
                }
                fun type() { val on = !keyboard; close(); keyboard(on) }
                if (Look.wide) Row(Modifier.height(88.dp).clip(panel).background(C.raised).swallow().padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    val none = menu == null && !keyboard
                    Tool(Icons.touch, if (menu == null) Store.touch.label else "Touch", menu == Menu.Touch || none) { open(Menu.Touch) }
                    Tool(Icons.keyboard, "Keyboard", keyboard && menu == null) { type() }
                    Tool(Icons.zoom, "Zoom", menu == Menu.Zoom) { open(Menu.Zoom) }
                    Tool(Icons.quality, "Quality", menu == Menu.Quality) { open(Menu.Quality) }
                    Tool(Icons.clipboard, "Clipboard", false) { paste() }
                    Tool(Icons.folder, "Files", false) { go(Page.Files) }
                    Tool(Icons.more, "More", menu == Menu.More) { open(Menu.More) }
                    Spacer(Modifier.width(8.dp))
                    RoundBtn(Icons.leave, "Leave", fill = C.bad, ink = C.onAccent) { Remote.disconnect() }
                } else {
                    @Composable fun tool(i: ImageVector, label: String, on: Boolean = false, onClick: () -> Unit) = RoundBtn(i, label, size = 48.dp, fill = if (on) C.accent else C.high, ink = if (on) C.onAccent else C.text, onClick = onClick)
                    val first: @Composable () -> Unit = {
                        tool(Icons.touch, "Touch", menu == Menu.Touch) { open(Menu.Touch) }
                        tool(Icons.keyboard, "Keyboard") { type() }
                        tool(Icons.zoom, "Zoom", menu == Menu.Zoom) { open(Menu.Zoom) }
                        tool(Icons.quality, "Quality", menu == Menu.Quality) { open(Menu.Quality) }
                    }
                    val second: @Composable () -> Unit = {
                        tool(Icons.clipboard, "Clipboard") { paste() }
                        tool(Icons.folder, "Files") { go(Page.Files) }
                        tool(Icons.more, "More", menu == Menu.More) { open(Menu.More) }
                        RoundBtn(Icons.leave, "Leave", size = 48.dp, ink = C.bad) { Remote.disconnect() }
                    }
                    val across = this@BoxWithConstraints.maxWidth >= 452.dp
                    Column(Modifier.clip(panel).background(C.raised).swallow().padding(8.dp), Arrangement.spacedBy(4.dp)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) { first(); if (across) second() }
                        if (!across) Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) { second() }
                    }
                }
            }
        }
        Remote.notice?.let { Notice(it, Modifier.align(Alignment.BottomCenter)) }
        if (Remote.phase == Phase.Reconnecting) Lost()
    }
}

/** Touches beside the buttons must not reach the desktop below. */
private fun Modifier.swallow() = pointerInput(Unit) { awaitEachGesture { awaitFirstDown(false) } }

/** A slim grip at the right edge. The area that reacts is wider than what shows, and stays clear of the taskbar. */
@Composable
private fun Handle(modifier: Modifier, onClick: () -> Unit) =
    Box(modifier.size(28.dp, 104.dp).press(onClick = onClick).semantics { contentDescription = "Show controls" }, Alignment.CenterEnd) {
        Box(Modifier.padding(end = 6.dp).size(10.dp, 72.dp).clip(CircleShape).background(C.bg.copy(alpha = .55f)), Alignment.Center) { Box(Modifier.size(4.dp, 64.dp).clip(CircleShape).background(C.text.copy(alpha = .85f))) }
    }

@Composable
private fun Tool(i: ImageVector, label: String, on: Boolean, onClick: () -> Unit) = Column(horizontalAlignment = Alignment.CenterHorizontally) {
    if (on) RoundBtn(i, label, size = 52.dp, fill = C.accent, ink = C.onAccent, onClick = onClick) else RoundBtn(i, label, onClick = onClick)
    // As wide as the button, so that nothing moves when another one becomes active.
    if (on) Box(Modifier.width(56.dp), Alignment.Center) { Txt(label, T.small, modifier = Modifier.wrapContentWidth(unbounded = true), lines = 1) }
}

@Composable private fun Head(t: String) = Txt(t, T.panel, modifier = Modifier.padding(bottom = 8.dp))

@Composable
private fun GamingMenu() {
    Txt("Gaming Mode", T.panel)
    val p = Remote.playing
    Txt(when { !Remote.canPlay -> "Update the app on your PC to use it"; p == null -> "Waiting for a game"; p.isEmpty() -> "On"; else -> "On for $p" }, T.small, C.muted, Modifier.padding(bottom = 8.dp), 1)
    Gaming.entries.forEach { g -> Pick(g.label, g.text, g == Store.gaming) { Store.gaming(g); Remote.applyGaming() } }
    LiveNumbers()
}

@Composable
private fun LiveNumbers() = Row(Modifier.fillMaxWidth().height(56.dp).press(Role.Switch) { Store.overlay(!Store.overlay) }, Arrangement.SpaceBetween, Alignment.CenterVertically) { Txt("Show live numbers"); Switch(Store.overlay) }

@Composable
private fun Item(i: ImageVector, name: String, text: String? = null, enabled: Boolean = true, on: Boolean = false, onClick: () -> Unit) =
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clip(round).press(enabled = enabled, onClick = onClick).padding(16.dp, 8.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
        Icon(i, color = if (enabled) C.muted else C.disabled)
        Column(Modifier.weight(1f)) { Txt(name, color = if (enabled) C.text else C.disabled); if (text != null) Txt(text, T.small, C.muted) }
        if (on) Icon(Icons.check, color = C.accent)
    }

@Composable
private fun Numbers(modifier: Modifier) {
    val s = Remote.stats
    val t = Remote.timing.takeIf { Remote.playing != null }
    Column(modifier.width(264.dp).clip(panel).background(C.raised).padding(20.dp, 16.dp)) {
        if (Remote.playing != null) Txt("Gaming Mode", T.small, C.accent, Modifier.padding(bottom = 4.dp))
        Row(Modifier.fillMaxWidth()) {
            @Composable fun big(v: String, n: String) = Column(Modifier.weight(1f)) { Txt(v, T.panel, lines = 1); Txt(n, T.small, C.muted, lines = 1) }
            big((t?.total?.half ?: s?.total)?.takeIf { it > 0 }?.let(::ms) ?: "–", "Delay")
            // Windows sends nothing new while the desktop stands still, so a low number is no fault by itself.
            big(t?.pictures?.toString() ?: s?.let { "%.0f".format(it.hostFps) } ?: "–", "Pictures / s")
        }
        Spacer(Modifier.height(12.dp))
        @Composable fun row(n: String, v: String?, c: Color = C.text) = Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), Arrangement.SpaceBetween) { Txt(n, T.small, C.muted); Txt(v ?: "–", T.small, c) }
        if (t != null) {
            Remote.stream?.let { row("Format", it.codec); row("Size", "${it.width} × ${it.height}") }
            row("On the PC", ms(t.capture.half + t.colour.half + t.encode.half + t.send.half))
            row("On the way", ms(t.network.half)); row("Unpacking", ms(t.decode.half)); row("Showing", ms(t.display.half))
            row("Touch to picture", t.response.half.takeIf { it > 0 }?.let(::ms))
            row("Data", mbps(t.mbps)); row("Lost", percent(t.loss), if (t.loss >= 3) C.bad else C.text); row("Dropped", "${t.dropped}")
            return@Column
        }
        row("On the PC", s?.let { ms(it.capture + it.encode) })
        row("On the way", s?.let { ms(it.network) })
        row("Unpacking", s?.let { ms(it.decode) })
        row("Showing", s?.let { ms(it.display) })
        row("Data", s?.let { mbps(it.mbps) })
        row("Lost", s?.let { percent(it.loss) }, if ((s?.loss ?: 0f) >= 3) C.bad else C.text)
    }
}

@Composable
private fun Trackpad(modifier: Modifier) = Column(modifier.fillMaxWidth().background(C.bg).padding(24.dp), Arrangement.spacedBy(16.dp)) {
    Box(Modifier.fillMaxWidth().weight(1f).clip(panel).background(C.raised), Alignment.Center) {
        AndroidView({ TrackpadView(it) }, Modifier.fillMaxSize())
        Column(horizontalAlignment = Alignment.CenterHorizontally) { Txt("Trackpad", T.panel, C.muted); Txt("One finger moves the pointer, two fingers scroll.", T.small, C.muted) }
    }
    Row(Modifier.fillMaxWidth().height(72.dp), Arrangement.spacedBy(16.dp)) {
        listOf("Left" to 0, "Middle" to 2, "Right" to 1).forEach { (label, b) ->
            var down by remember { mutableStateOf(false) }
            Box(
                Modifier.weight(1f).fillMaxHeight().clip(round).background(if (down) C.pressed else C.high).pointerInput(b) {
                    awaitEachGesture {
                        awaitFirstDown(); down = true; Remote.input(Key.BUTTON, b, 1)
                        try { do { val e = awaitPointerEvent() } while (e.changes.any { it.pressed }) } finally { down = false; Remote.input(Key.BUTTON, b, 0) }
                    }
                }, Alignment.Center,
            ) { Txt(label, T.nav) }
        }
    }
}
