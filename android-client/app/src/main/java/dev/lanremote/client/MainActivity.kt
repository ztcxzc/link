// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.app.KeyguardManager
import android.content.pm.ActivityInfo
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

enum class Page(val label: String, val icon: ImageVector) { PC("PC", Icons.screen), Files("Files", Icons.folder), Connection("Connection", Icons.wifi), Usb("USB", Icons.usb), Settings("Settings", Icons.settings) }
/** Without a USB host there is nothing to lend. */
private val pages get() = Page.entries.filter { it != Page.Usb || Usb.possible }

class MainActivity : ComponentActivity() {
    private var afterUnlock: (() -> Unit)? = null
    private val unlock = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        if (it.resultCode == RESULT_OK) afterUnlock?.invoke()
        afterUnlock = null
    }
    private val notifications = registerForActivityResult(ActivityResultContracts.RequestPermission()) {}

    override fun onCreate(b: Bundle?) {
        super.onCreate(b)
        enableEdgeToEdge(androidx.activity.SystemBarStyle.dark(0), androidx.activity.SystemBarStyle.dark(0))
        if (Build.VERSION.SDK_INT >= 29) window.isNavigationBarContrastEnforced = false
        Remote.open = ::connect
        where()
        setContent { Root(this) }
    }
    @Suppress("DEPRECATION")
    private fun where() = Panel.use(if (Build.VERSION.SDK_INT >= 30) display else windowManager.defaultDisplay)
    override fun onConfigurationChanged(c: android.content.res.Configuration) { super.onConfigurationChanged(c); where() }
    override fun onStart() { super.onStart(); Remote.entered() }
    override fun onStop() { super.onStop(); inFront = false; Remote.left() }
    override fun onWindowFocusChanged(has: Boolean) { super.onWindowFocusChanged(has); inFront = has; if (has) Remote.shareClipboard() }

    /** While the desktop is shown, a connected keyboard belongs to the PC. */
    override fun dispatchKeyEvent(e: KeyEvent) = Pads.key(e) || Keys.forPc(e) || super.dispatchKeyEvent(e)
    override fun dispatchGenericMotionEvent(e: MotionEvent) = Pads.motion(e) || super.dispatchGenericMotionEvent(e)
    companion object { var inFront = false; private set }

    @Suppress("DEPRECATION")
    fun connect(t: Target) {
        val k = getSystemService(KeyguardManager::class.java)
        if (Store.lock && k.isDeviceSecure) {
            afterUnlock = { Remote.connect(t) }
            Remote.excursion = true
            unlock.launch(k.createConfirmDeviceCredentialIntent("LAN Remote", "Confirm it is you before opening ${t.name}"))
        } else Remote.connect(t)
    }
    fun askForNotifications() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != android.content.pm.PackageManager.PERMISSION_GRANTED) notifications.launch(android.Manifest.permission.POST_NOTIFICATIONS)
    }

    fun window(desktop: Boolean) {
        val c = WindowCompat.getInsetsController(window, window.decorView)
        if (desktop && Store.immersive) {
            c.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            c.hide(WindowInsetsCompat.Type.systemBars())
        } else c.show(WindowInsetsCompat.Type.systemBars())
        if (desktop && Store.keepOn) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val mode = if (desktop && Store.fps > 60) Panel.best(Panel.of(this)).modeId else 0
        window.attributes.let { if (it.preferredDisplayModeId != mode) { it.preferredDisplayModeId = mode; window.attributes = it } }
        requestedOrientation = when {
            desktop && Store.rotate -> ActivityInfo.SCREEN_ORIENTATION_FULL_USER
            desktop || Look.device == "tablet" -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
            else -> ActivityInfo.SCREEN_ORIENTATION_USER
        }
    }
}

@Composable
fun Root(activity: MainActivity) {
    Look.update(LocalConfiguration.current)
    val page = Remote.page
    val phase = Remote.phase
    // From the first moment of connecting, so that the picture does not jump when it arrives.
    val desktop = Remote.viewer && phase != Phase.Idle
    val connecting = Remote.viewer && phase == Phase.Connecting
    LaunchedEffect(desktop, Store.immersive, Store.keepOn, Store.rotate, Store.fps, Look.device) { activity.window(desktop) }

    Box(Modifier.fillMaxSize().background(C.bg)) {
        // Already present while connecting, so that the decoder has a surface for the first picture.
        if (Remote.viewer && Remote.session != 0L || desktop && !connecting) Viewer(Remote::aside)
        AnimatedVisibility(connecting, enter = EnterTransition.None, exit = fadeOut(tween(200))) { Connecting() }
        val pairing = Remote.pairing
        // Without the keyboard: typing only happens in dialogs, and older Androids leave its height behind when one closes.
        if (!desktop) Column(Modifier.fillMaxSize().background(C.bg).windowInsetsPadding(WindowInsets.systemBars.union(WindowInsets.displayCutout))) {
            BackHandler(page != Page.PC || pairing != null || Remote.aside) { if (Remote.aside) Remote.showViewer(true) else if (page != Page.PC) Remote.page = Page.PC else Remote.cancelPairing() }
            if (pairing != null && page == Page.PC) PairPage(pairing)
            else {
                // The very first page of a phone has only one thing to do.
                val first = !Look.wide && page == Page.PC && Store.hosts.isEmpty() && Remote.problem == null
                if (Look.wide) TopBar(page) { Remote.page = it } else if (!Look.upright && !first) LowBar(page) { Remote.page = it }
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    when (page) {
                        Page.PC -> if (first) FirstPc(activity::connect) else PcPage(activity::connect)
                        Page.Files -> Files(activity)
                        Page.Connection -> ConnectionPage()
                        Page.Usb -> UsbPage()
                        Page.Settings -> SettingsPage(activity)
                    }
                    Remote.notice?.let { Notice(it, Modifier.align(Alignment.BottomCenter)) }
                }
                if (!Look.wide && Look.upright && !first) {
                    if (Remote.aside) ToDesktop(52.dp, Modifier.padding(horizontal = 20.dp).padding(bottom = 8.dp).fillMaxWidth())
                    Tabs(page) { Remote.page = it }
                }
            }
        }
        val update = Updates.asking && phase == Phase.Idle && pairing == null
        BackHandler(update) { if (Updates.progress == null) Updates.later() }
        UpdateSheet(update)
    }
}

@Composable
fun Notice(text: String, modifier: Modifier) = Txt(text, T.nav, modifier = modifier.padding(24.dp).clip(round).background(C.high).padding(24.dp, 16.dp))

/** Only there when the page was opened from the desktop. */
@Composable
private fun ToDesktop(height: Dp, modifier: Modifier = Modifier) =
    Row(modifier.height(height).clip(round).background(C.accent).press { Remote.showViewer(true) }.padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
        Icon(Icons.screen, color = C.onAccent); Txt("Back to desktop", T.button, C.onAccent, lines = 1)
    }

@Composable
private fun TopBar(page: Page, onPage: (Page) -> Unit) = Row(Modifier.fillMaxWidth().height(72.dp).padding(horizontal = 48.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
    Row(horizontalArrangement = Arrangement.spacedBy(24.dp), verticalAlignment = Alignment.CenterVertically) {
        Txt("LAN Remote", T.nav)
        if (Remote.aside) ToDesktop(48.dp)
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        pages.forEachIndexed { i, p ->
            val on = p == page
            // The words stand 32 apart; the area that reacts reaches into the gaps.
            Box(Modifier.height(56.dp).press(Role.Tab) { onPage(p) }.padding(start = 12.dp, end = if (i == pages.lastIndex) 0.dp else 12.dp), Alignment.Center) {
                Txt(p.label, T.nav, if (on) C.text else C.muted, lines = 1)
                Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 4.dp).size(24.dp, 3.dp).clip(CircleShape).background(if (on) C.accent else Color.Transparent))
            }
        }
    }
}

/** A phone on its side. */
@Composable
private fun LowBar(page: Page, onPage: (Page) -> Unit) = Row(Modifier.fillMaxWidth().height(48.dp).padding(horizontal = 20.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
    Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
        Txt("LAN Remote", T.nav, lines = 1)
        if (Remote.aside) ToDesktop(40.dp)
    }
    Row {
        pages.forEachIndexed { i, p ->
            Box(Modifier.fillMaxHeight().press(Role.Tab) { onPage(p) }.padding(start = 12.dp, end = if (i == pages.lastIndex) 0.dp else 12.dp), Alignment.Center) { Txt(p.label, T.small, if (p == page) C.accent else C.muted, lines = 1) }
        }
    }
}

/** An upright phone. */
@Composable
private fun Tabs(page: Page, onPage: (Page) -> Unit) = Row(Modifier.fillMaxWidth().height(72.dp)) {
    pages.forEach { p ->
        val ink = if (p == page) C.accent else C.muted
        Column(Modifier.weight(1f).fillMaxHeight().press(Role.Tab) { onPage(p) }.padding(top = 13.dp), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally) { Icon(p.icon, color = ink); Txt(p.label, T.tab, ink, lines = 1) }
    }
}
