// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.content.Context
import android.hardware.display.DisplayManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.SystemClock
import android.util.DisplayMetrics
import android.view.Choreographer
import android.view.Display
import android.view.Surface
import androidx.annotation.RequiresApi
import kotlin.math.roundToInt

/** The device's own screen and radio, asked for their best while the desktop is shown. */
object Panel {
    /** The screen the app is on: a foldable's, or one that was connected. */
    private var at = Display.DEFAULT_DISPLAY
    private var last = 0 to 0
    fun of(c: Context): Display = c.getSystemService(DisplayManager::class.java).let { it.getDisplay(at) ?: it.getDisplay(Display.DEFAULT_DISPLAY) }
    fun use(d: Display?) { if (d != null) at = d.displayId; look() }
    private fun look() { val s = size(app); if (s != last) { val first = last.first == 0; last = s; if (!first) Remote.otherScreen() } }
    /** Dots per inch, across the screen as it is made. */
    @Suppress("DEPRECATION")
    fun dpi(c: Context) = DisplayMetrics().also { of(c).getRealMetrics(it) }.let { if (it.xdpi in 100f..900f) it.xdpi else it.densityDpi.toFloat() }
    /** Long side, short side, in dots. */
    fun size(c: Context) = of(c).mode.let { maxOf(it.physicalWidth, it.physicalHeight) to minOf(it.physicalWidth, it.physicalHeight) }
    private lateinit var app: Context
    fun init(c: Context) {
        app = c
        // Folding and unfolding, or another resolution chosen in Android's settings.
        c.getSystemService(DisplayManager::class.java).registerDisplayListener(object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(id: Int) {}
            override fun onDisplayRemoved(id: Int) { if (id == at) at = Display.DEFAULT_DISPLAY }
            override fun onDisplayChanged(id: Int) { if (id == at) look() }
        }, null)
    }
    /** Pictures per second to ask for: what the user wants, if the screen can show it. */
    fun fps(): Int = hz(of(app)).let { if (Store.fps <= 60 || Store.held || it < 85) 60 else it.coerceAtMost(120) }

    /** The fastest mode with the present size. */
    fun best(d: Display): Display.Mode = d.supportedModes.filter { it.physicalWidth == d.mode.physicalWidth && it.physicalHeight == d.mode.physicalHeight }.maxByOrNull { it.refreshRate } ?: d.mode
    fun hz(d: Display) = best(d).refreshRate.roundToInt()

    /** Tells Android how fast the pictures come, so that it runs the screen as fast. */
    fun ask(s: Surface) {
        if (Build.VERSION.SDK_INT >= 30 && s.isValid) runCatching { s.setFrameRate((if (Store.fps > 60) hz(of(app)).coerceIn(60, 120) else 60).toFloat(), Surface.FRAME_RATE_COMPATIBILITY_DEFAULT) }
    }

    private var slowSince = 0L
    /** Called at every refresh. HONOR allows each app more than 60 Hz separately, and says so to nobody; so look. */
    fun seen(d: Display) {
        val wanted = Store.fps > 60 && hz(d) > 60
        val slow = wanted && d.refreshRate < 65
        if (!slow) {
            slowSince = 0
            if (wanted && Store.held) { Store.held(false); Remote.applySettings() }
        } else if (slowSince == 0L) slowSince = SystemClock.uptimeMillis()
        else if (!Store.held && SystemClock.uptimeMillis() - slowSince > 3000) { Store.held(true); Remote.applySettings() }
    }

    private var radio: WifiManager.WifiLock? = null
    /** Otherwise the radio naps between pictures, and what arrives meanwhile is late or lost. */
    fun radio(c: Context, on: Boolean) {
        val l = radio ?: c.applicationContext.getSystemService(WifiManager::class.java)
            .createWifiLock(if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY else @Suppress("DEPRECATION") WifiManager.WIFI_MODE_FULL_HIGH_PERF, "lanremote:desktop").apply { setReferenceCounted(false) }.also { radio = it }
        if (on) l.acquire() else l.release()
    }
}

/** Tells at every refresh until when a picture must be handed over, and when it will then be seen. */
interface Beat {
    fun start()
    fun stop()
    companion object {
        fun of(period: () -> Long, tell: (deadline: Long, present: Long) -> Unit): Beat = if (Build.VERSION.SDK_INT >= 33) Told(tell) else Guessed(period, tell)
    }
}
@RequiresApi(33)
private class Told(val tell: (Long, Long) -> Unit) : Beat, Choreographer.VsyncCallback {
    private var on = false
    override fun start() { on = true; Choreographer.getInstance().postVsyncCallback(this) }
    override fun stop() { on = false; Choreographer.getInstance().removeVsyncCallback(this) }
    override fun onVsync(d: Choreographer.FrameData) {
        if (!on) return
        Choreographer.getInstance().postVsyncCallback(this)
        d.frameTimelines.firstOrNull()?.let { tell(it.deadlineNanos, it.expectedPresentationTimeNanos) }
    }
}
/** Before Android 13 only the start of a refresh is known. What is ready one refresh later is seen another one after that. */
private class Guessed(val period: () -> Long, val tell: (Long, Long) -> Unit) : Beat, Choreographer.FrameCallback {
    private var on = false
    override fun start() { on = true; Choreographer.getInstance().postFrameCallback(this) }
    override fun stop() { on = false; Choreographer.getInstance().removeFrameCallback(this) }
    override fun doFrame(t: Long) {
        if (!on) return
        Choreographer.getInstance().postFrameCallback(this)
        val p = period()
        tell(t + p, t + 2 * p)
    }
}
