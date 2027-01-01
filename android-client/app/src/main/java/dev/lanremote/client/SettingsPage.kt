// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.app.KeyguardManager
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

enum class Section { General, Picture, Gaming, Touch, Safety, About }

@Composable
fun SettingsPage(activity: MainActivity) {
    // On a phone there is first the list, then one section.
    var open by remember { mutableStateOf<Section?>(null) }
    var licenses by remember { mutableStateOf(false) }
    if (licenses) return Licenses { licenses = false }
    @Composable fun content(s: Section) = when (s) { Section.General -> General(); Section.Picture -> Picture(activity); Section.Gaming -> Games(activity); Section.Touch -> Touching(activity); Section.Safety -> Safety(activity); Section.About -> About(activity) { licenses = true } }
    if (!Look.wide) {
        val s = open
        BackHandler(s != null) { open = null }
        key(s) {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Column(Modifier.widthIn(max = 560.dp)) {
                    if (s == null) {
                        Txt("Settings", T.title, modifier = Modifier.padding(top = 16.dp, bottom = 24.dp))
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Section.entries.forEach { e ->
                                Row(Modifier.fillMaxWidth().height(64.dp).press { open = e }, Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                                    Column(Modifier.weight(1f)) { Txt(e.name); Txt(summary(e), T.small, C.muted, lines = 1) }
                                    Icon(Icons.next, color = C.muted)
                                }
                            }
                        }
                    } else {
                        Row(Modifier.padding(bottom = 16.dp), verticalAlignment = Alignment.Bottom) { Arrow { open = null }; Box(Modifier.height(48.dp).offset(x = (-4).dp), Alignment.Center) { Txt(s.name, T.title) } }
                        content(s)
                    }
                    Spacer(Modifier.height(24.dp))
                }
            }
        }
        return
    }
    val section = open ?: Section.General
    Column(Modifier.fillMaxSize().padding(horizontal = 48.dp)) {
        Txt("Settings", T.title, modifier = Modifier.padding(top = 8.dp, bottom = 24.dp))
        Row(Modifier.weight(1f), Arrangement.spacedBy(48.dp)) {
            Column(Modifier.width(280.dp), Arrangement.spacedBy(4.dp)) {
                Section.entries.forEach { s ->
                    val on = s == section
                    Box(Modifier.fillMaxWidth().height(56.dp).clip(round).background(if (on) C.raised else C.bg).press(Role.Tab) { open = s }.padding(horizontal = 24.dp), Alignment.CenterStart) { Txt(s.name, T.nav, if (on) C.text else C.muted) }
                }
            }
            key(section) {
                Column(Modifier.weight(1f).fillMaxHeight().verticalScroll(rememberScrollState()).padding(end = 8.dp, bottom = 48.dp)) { content(section) }
            }
        }
    }
}
private fun summary(s: Section) = when (s) {
    Section.General -> if (Store.auto) "Connects by itself" else "Connects when you ask"
    Section.Picture -> "${Store.profile?.label ?: "Your own mix"}, ${Panel.fps()} per second"
    Section.Gaming -> Store.gaming.text.removeSuffix(".")
    Section.Touch -> Store.touch.text.removeSuffix(".")
    Section.Safety -> when (val n = Store.hosts.size) { 0 -> "No PC paired yet"; 1 -> "One PC paired"; else -> "$n PCs paired" }
    Section.About -> "Version ${BuildConfig.VERSION_NAME}"
}

/** On a phone the explanation stays away unless it is [needed]; the name says enough. */
@Composable
private fun Option(name: String, text: String, needed: Boolean = false, control: @Composable () -> Unit) =
    if (Look.wide) Row(Modifier.fillMaxWidth().heightIn(min = 80.dp).padding(vertical = 8.dp), Arrangement.spacedBy(32.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) { Txt(name); Txt(text, T.small, C.muted) }
        Box(Modifier.width(360.dp)) { control() }
    } else Column(Modifier.fillMaxWidth().padding(vertical = 12.dp)) {
        Txt(name)
        if (needed) Txt(text, T.small, C.muted)
        Box(Modifier.fillMaxWidth().padding(top = 12.dp)) { control() }
    }
@Composable
private fun Toggle(name: String, text: String, on: Boolean, enabled: Boolean = true, needed: Boolean = !enabled, set: (Boolean) -> Unit) =
    Row(Modifier.fillMaxWidth().heightIn(min = 80.dp).press(Role.Switch, enabled) { set(!on) }.padding(vertical = 8.dp), Arrangement.spacedBy(32.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) { Txt(name, color = if (enabled) C.text else C.muted); if (Look.wide || needed) Txt(text, T.small, C.muted) }
        Switch(on, enabled)
    }

@Composable
private fun General() {
    Toggle("Connect automatically", "Opens your PC's desktop when you open this app on the same network.", Store.auto) { auto(it) }
    Toggle("Keep the screen on", "The ${Look.device} does not dim while the desktop is open.", Store.keepOn) { Store.keepOn(it) }
    Toggle("Use the full screen", "Hides Android's bars while the desktop is open.", Store.immersive) { Store.immersive(it) }
    Toggle("Share the clipboard", "Copy text on one device and paste it on the other.", Store.clipboard) { Store.clipboard(it) }
    Toggle("Look for updates", "Asks GitHub for the newest version when you open the app.", Store.updates) { Store.updates(it) }
    Toggle("Show the last picture", "Keeps one picture of your desktop on this ${Look.device} for the first page.", Store.picture) { Store.picture(it) }
}

@Composable
private fun Picture(activity: MainActivity) {
    fun changed(f: () -> Unit) { f(); Remote.applySettings() }
    val hz = Panel.hz(Panel.of(activity))
    val (long, short) = Panel.size(activity)
    fun size(w: Int, h: Int) = Decoders.size(long, short, w, h).let { "${it.first} × ${it.second}" }
    Option("Quality", Store.profile?.text ?: "Your own mix of the choices below.") { Choice(Profile.entries, Store.profile, { it.label }, Modifier.fillMaxWidth()) { changed { Store.profile(it) } } }
    Option("Size on the ${Look.device}", "Pinch with two fingers for any other size.") { Choice(Scale.entries, Store.scale, { it.label }, Modifier.fillMaxWidth()) { Store.scale(it) } }
    Toggle("Turn with the ${Look.device}", "Held upright, the lower half becomes a trackpad.", Store.rotate) { Store.rotate(it) }
    Toggle("Show live numbers", "Delay and pictures per second in the corner of the desktop.", Store.overlay) { Store.overlay(it) }
    if (size(2560, 1600) != size(1920, 1200)) Option("Largest picture", "The PC never sends more than its own screen shows.") { Choice(listOf(false, true), Store.fullResolution, { if (it) size(2560, 1600) else size(1920, 1200) }, Modifier.fillMaxWidth()) { changed { Store.fullResolution(it) } } }
    val most = if (hz < 85) 120 else hz.coerceAtMost(120)
    Option("Pictures per second", if (hz < 85) "This ${Look.device}'s screen shows $hz." else "More is smoother and quicker, and uses more battery.", hz < 85) { Choice(listOf(60, most), if (Store.fps > 60 && hz >= 85) most else 60, { "$it" }, Modifier.fillMaxWidth(), off = { it > 60 && hz < 85 }) { changed { Store.fps(if (it > 60) 120 else 60) } } }
    if (Store.held && Store.fps > 60) Option("Your ${Look.device} holds this app at 60", "Allow LAN Remote in Android's list of apps with a high refresh rate.", true) {
        Btn("Open the list", modifier = Modifier.fillMaxWidth()) { Remote.excursion = true; runCatching { activity.startActivity(Intent("android.settings.HIGH_REFRESH_SETTINGS")) }.onFailure { activity.startActivity(Intent(android.provider.Settings.ACTION_DISPLAY_SETTINGS)) } }
    }
    Option("Video format", if (Decoders.hasHevc) "HEVC looks better at the same speed." else "This ${Look.device} has no HEVC decoder.", !Decoders.hasHevc) { Choice(listOf(false, true), Store.h264 || !Decoders.hasHevc, { if (it) "H.264" else "HEVC" }, Modifier.fillMaxWidth(), off = { !it && !Decoders.hasHevc }) { changed { Store.h264(it) } } }
    Option("Most data", "Mbit per second. Lower it if others need the Wi-Fi.", true) { Choice(listOf(35, 50, 80, 120), Store.mbps, { "$it" }, Modifier.fillMaxWidth()) { changed { Store.mbps(it) } } }
    Toggle("Cool down when hot", "Sends less data if the ${Look.device} gets very warm.", Store.coolDown) { Store.coolDown(it); Remote.reportThermal() }
}

/** None of this changes anything about everyday use. */
@Composable
private fun Games(activity: MainActivity) {
    fun changed(f: () -> Unit) { f(); Remote.applyGaming() }
    val hz = Panel.hz(Panel.of(activity))
    val (long, short) = Panel.size(activity)
    Option("Gaming Mode", Store.gaming.text, true) { Choice(Gaming.entries, Store.gaming, { it.label }, Modifier.fillMaxWidth()) { changed { Store.gaming(it) } } }
    Option("Quality", listOf("The PC spends the least time on each picture.", "Clear pictures with little delay.", "The PC spends more time on each picture.")[Store.gamePreset]) { Choice(listOf(0, 1, 2), Store.gamePreset, { Profile.entries[it].label }, Modifier.fillMaxWidth()) { changed { Store.gamePreset(it) } } }
    val sizes = listOf(1280, 1920, 2560).distinctBy { Decoders.size(long, short, it, it * 5 / 8) }
    val size = sizes.firstOrNull { it >= Store.gameSize } ?: sizes.last()
    if (sizes.size > 1) Option("Largest picture", "Smaller ones arrive sooner.") { Choice(sizes, size, { n -> Decoders.size(long, short, n, n * 5 / 8).let { "${it.first} × ${it.second}" } }, Modifier.fillMaxWidth()) { changed { Store.gameSize(it) } } }
    val most = if (hz < 85) 120 else hz.coerceAtMost(120)
    Option("Pictures per second", if (hz < 85) "This ${Look.device}'s screen shows $hz." else "More means less delay.", hz < 85) { Choice(listOf(60, most), if (Store.gameFps > 60 && hz >= 85) most else 60, { "$it" }, Modifier.fillMaxWidth(), off = { it > 60 && hz < 85 }) { changed { Store.gameFps(if (it > 60) 120 else 60) } } }
    Option("Most data", "Mbit per second. It stays inside your own network.", true) { Choice(listOf(60, 100, 150, 250), Store.gameMbps, { "$it" }, Modifier.fillMaxWidth()) { changed { Store.gameMbps(it) } } }
    Option("Video format", "Best takes what is quickest on both devices.", true) { Choice(listOf(-1, 0, 2, 1), Store.gameCodec.takeIf { it < 0 || Decoders.has(it) } ?: -1, { if (it < 0) "Best" else CODECS[it] }, Modifier.fillMaxWidth(), off = { it >= 0 && !Decoders.has(it) }) { changed { Store.gameCodec(it) } } }
    Option("Skip late pictures", "Newer ones come first when this ${Look.device} falls behind by this much.", true) { Choice(listOf(8, 16, 33), Store.gameWait, { "$it ms" }, Modifier.fillMaxWidth()) { changed { Store.gameWait(it) } } }
    if (Remote.phase == Phase.Live && !Remote.canPlay) Txt("The app on your PC is older and does not know Gaming Mode yet.", T.small, C.muted, Modifier.padding(top = 16.dp))
}

@Composable
private fun Touching(activity: MainActivity) {
    Option("Your finger", Store.touch.text) { Choice(Touch.entries, Store.touch, { it.label }, Modifier.fillMaxWidth()) { Store.touch(it) } }
    Option("Pointer speed", "For the trackpad.") { Choice(listOf(0.75f, 1f, 1.25f, 1.5f), Store.speed, { if (it == 1f) "Normal" else "%.2f ×".format(it) }, Modifier.fillMaxWidth()) { Store.speed(it) } }
    Option("Scrolling", if (Store.naturalScroll) "The page follows your fingers." else "The page moves against your fingers.") { Choice(listOf(true, false), Store.naturalScroll, { if (it) "Natural" else "Reversed" }, Modifier.fillMaxWidth()) { Store.naturalScroll(it) } }
    val open = { Remote.excursion = true; activity.startActivity(Intent(android.provider.Settings.ACTION_ACCESSIBILITY_SETTINGS)) }
    Toggle("Keyboard shortcuts go to the PC", if (Shortcuts.on) "Alt+Tab and the Windows key work on your PC while its desktop is in front." else "For a connected keyboard: Alt+Tab, the Windows key and others that Android keeps for itself. Switch on LAN Remote in the list that opens. If Android refuses, open its page about this app and allow restricted settings there.", Shortcuts.on, needed = true) { open() }
    Option("Game controller", when {
        Pads.names.isEmpty() -> "Connect one to this ${Look.device}. Games on your PC see it as an Xbox controller."
        Remote.phase != Phase.Live -> "Games on your PC see it as an Xbox controller."
        Remote.pads == 2 -> "Works with the games on your PC."
        Remote.pads == 1 -> "Your PC needs the free ViGEmBus driver for it. Install it there, then connect again."
        else -> "The app on your PC is older and does not know controllers yet."
    }, true) { Txt(Pads.names.joinToString().ifEmpty { "None connected" }, T.body, C.muted) }
    Txt("What your fingers do", T.panel, modifier = Modifier.padding(top = 24.dp, bottom = 8.dp))
    Fact("Tap", "Click"); Fact("Tap with two fingers", "Right click"); Fact("Tap with three fingers", "Middle click")
    Fact("Drag two fingers", "Scroll"); Fact("Pinch", "Zoom"); Fact("Pinch, then drag", "Move the enlarged picture")
    if (Store.touch == Touch.Direct) { Fact("Drag", "Drag on the PC"); Fact("Hold", "Right click") }
    else { Fact("Tap twice and drag", "Drag on the PC"); Fact("Hold", "Hold the button down") }
}

@Composable
private fun Safety(activity: MainActivity) {
    val secure = remember { activity.getSystemService(KeyguardManager::class.java).isDeviceSecure }
    Toggle("Ask for the screen lock", if (secure) "Your PIN or fingerprint is needed before the desktop opens." else "Set a screen lock in Android's settings first.", Store.lock && secure, secure) { Store.lock(it) }
    var keys by remember { mutableStateOf(false) }
    var adding by remember { mutableStateOf(false) }
    var sure by remember { mutableStateOf<String?>(null) }
    Row(Modifier.fillMaxWidth().padding(top = 24.dp, bottom = 8.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Txt("Your PCs", T.panel)
        Btn("Add a PC") { adding = true }
    }
    if (Store.hosts.isEmpty()) Txt("No PC has been paired yet.", T.body, C.muted, Modifier.padding(vertical = 16.dp))
    Store.hosts.toList().forEach { h ->
        Row(Modifier.fillMaxWidth().heightIn(min = 80.dp).padding(vertical = 8.dp), Arrangement.spacedBy(24.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) { Txt(h.name, lines = 1); Txt(if (keys) h.fingerprint else h.address, T.small, C.muted) }
            Btn(if (sure == h.key) "Remove for good?" else "Remove", Kind.Bad) {
                if (sure != h.key) sure = h.key
                else { if (Remote.target?.key?.contentEquals(h.keyBytes) == true) Remote.disconnect(); Store.forget(h); sure = null }
            }
        }
    }
    Txt("Remove this ${Look.device} on the PC as well if it should no longer be let in there.", T.small, C.muted, Modifier.padding(top = 8.dp))
    Toggle("Show security keys", if (keys) "This ${Look.device}: ${remember { Native.fingerprint(Store.publicKey) }}" else "To compare them with the ones your PC shows.", keys, needed = keys) { keys = it }
    if (adding) AddressDialog({ adding = false }) { adding = false; Remote.page = Page.PC; activity.connect(it) }
}

@Composable
private fun About(activity: MainActivity, licenses: () -> Unit) {
    Txt("LAN Remote ${BuildConfig.VERSION_NAME}", T.panel, modifier = Modifier.padding(top = 16.dp, bottom = 4.dp))
    Txt("Your picture, your keys and your files travel straight from one device to the other, encrypted. The internet is only used to look for a newer version, and nothing about you is sent.", T.body, C.muted, Modifier.padding(bottom = 16.dp))
    val n = Updates.newer
    Row(Modifier.fillMaxWidth().padding(bottom = 16.dp), Arrangement.spacedBy(24.dp), Alignment.CenterVertically) {
        if (n != null) Btn("Update to ${n.version}", Kind.Primary) { Remote.disconnect(); Updates.ask() } else Btn("Look for updates", enabled = !Updates.looking) { Updates.look(true) }
        Txt(if (Updates.looking) "Looking" else Updates.answer ?: "", T.small, C.muted, Modifier.weight(1f))
    }
    Fact("Device", "${android.os.Build.MODEL}, Android ${android.os.Build.VERSION.RELEASE}")
    if (android.os.Build.VERSION.SDK_INT >= 31) Fact("Processor", "${android.os.Build.SOC_MANUFACTURER} ${android.os.Build.SOC_MODEL}")
    Fact("Screen", Panel.size(activity).let { "${it.first} × ${it.second}" } + ", up to ${Panel.hz(Panel.of(activity))} Hz")
    Fact("Video decoder", Remote.decoder.ifEmpty { "Shown after the first session" })
    Fact("Encryption", "Noise XX, X25519, ChaCha20-Poly1305 and AES-128-GCM")
    Fact("Font", "Schibsted Grotesk, SIL Open Font License 1.1")
    Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).press(onClick = licenses).padding(vertical = 8.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) { Txt("Open source licenses"); Txt("Free software under the GNU GPL, version 3, with the work of others.", T.small, C.muted) }
        Icon(Icons.next, color = C.muted)
    }
}
