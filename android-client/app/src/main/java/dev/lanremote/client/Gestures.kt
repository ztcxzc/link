// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.hypot

/** Where recognised gestures go. Positions are in the view's own pixels. */
interface Pad {
    fun move(x: Float, y: Float)
    fun moveBy(dx: Float, dy: Float)
    fun button(button: Int, down: Boolean)
    /** 120 is one notch of a mouse wheel. */
    fun wheel(dx: Int, dy: Int)
    fun zoom(factor: Float, x: Float, y: Float, dx: Float, dy: Float) {}
}

/** Turns touches into mouse actions, in one of the three touch modes. */
class Gestures(private val view: View, private val pad: Pad, private val playing: () -> Boolean = { false }, private val mode: () -> Touch) {
    private enum class Multi { Undecided, Scroll, Pinch }
    private val main = Handler(Looper.getMainLooper())
    private val dp = view.resources.displayMetrics.density
    private val slop = 8 * dp

    private var startX = 0f; private var startY = 0f
    private var lastX = 0f; private var lastY = 0f
    private var began = 0L
    private var fingers = 0
    private var moved = false
    private var held = false
    private var longDone = false
    private var dragNext = false
    private var multi = Multi.Undecided
    private var cx = 0f; private var cy = 0f; private var span = 0f
    private var cx0 = 0f; private var cy0 = 0f; private var span0 = 0f
    private var restX = 0f; private var restY = 0f
    private var takenAt = 0L
    private var tapAt = 0L; private var tapX = 0f; private var tapY = 0f
    private var speed: VelocityTracker? = null

    private val long = Runnable {
        longDone = true
        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        if (mode() == Touch.Direct) click(1) else press()
    }

    private fun click(b: Int) { pad.button(b, true); pad.button(b, false) }
    private fun press() { if (!held) { held = true; pad.button(0, true) } }

    fun handle(e: MotionEvent): Boolean {
        val direct = mode() == Touch.Direct
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                view.requestUnbufferedDispatch(e)
                main.removeCallbacks(fling)
                speed = VelocityTracker.obtain()
                startX = e.x; startY = e.y; lastX = e.x; lastY = e.y
                began = SystemClock.uptimeMillis()
                // Android took a gesture over for itself; what is left of it is no touch for the PC.
                if (began - takenAt < 300) { fingers = 0; moved = true; return true }
                fingers = 1; moved = false; longDone = false; multi = Multi.Undecided
                val again = began - tapAt < 300 && hypot(e.x - tapX, e.y - tapY) < 28 * dp
                dragNext = again && !direct
                // The second tap of a double tap goes exactly where the first one went; Windows insists on that.
                if (direct && again) { startX = tapX; startY = tapY }
                if (mode() != Touch.Trackpad && !dragNext) pad.move(startX, startY)
                main.postDelayed(long, 450)
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                main.removeCallbacks(long)
                fingers = maxOf(fingers, e.pointerCount)
                if (e.pointerCount == 2 && !held) { measure(e); cx0 = cx; cy0 = cy; span0 = span; restX = 0f; restY = 0f }
            }
            MotionEvent.ACTION_MOVE -> {
                speed?.addMovement(e)
                if (fingers == 1 || held) one(e, direct) else if (e.pointerCount == 2 && fingers == 2 && !longDone) two(e)
                else if (hypot(e.x - startX, e.y - startY) > 2 * slop) moved = true // a swipe with more fingers is no tap
            }
            MotionEvent.ACTION_POINTER_UP -> if (fingers == 2 && multi == Multi.Scroll) letGo()
            MotionEvent.ACTION_UP -> {
                main.removeCallbacks(long)
                if (held) { held = false; pad.button(0, false) }
                else if (!moved && !longDone && SystemClock.uptimeMillis() - began < 450) {
                    click(when (fingers) { 1 -> 0; 2 -> 1; else -> 2 })
                    if (fingers == 1) { tapAt = SystemClock.uptimeMillis(); tapX = startX; tapY = startY }
                }
                end()
            }
            MotionEvent.ACTION_CANCEL -> { if (fingers > 1) takenAt = SystemClock.uptimeMillis(); cancel() }
        }
        return true
    }
    fun cancel() {
        main.removeCallbacks(long)
        main.removeCallbacks(fling)
        if (held) { held = false; pad.button(0, false) }
        end()
    }
    private fun end() { speed?.recycle(); speed = null; fingers = 0 }

    private fun one(e: MotionEvent, direct: Boolean) {
        if (longDone && direct) return
        if (!moved) {
            if (hypot(e.x - startX, e.y - startY) < slop) return
            moved = true
            main.removeCallbacks(long)
            if (direct || dragNext) press()
            if (mode() == Touch.Trackpad) { lastX = e.x; lastY = e.y }
        }
        if (mode() != Touch.Trackpad) pad.move(e.x, e.y)
        else {
            // Slow movements stay precise, fast ones cross the screen in one stroke.
            val dx = e.x - lastX; val dy = e.y - lastY
            // A game turns as far as the finger moves, every time; otherwise nobody could aim.
            val gain = Store.speed * if (playing()) 1.2f else 0.7f + (hypot(dx, dy) / dp / 12f).coerceAtMost(1.6f)
            pad.moveBy(dx * gain, dy * gain)
        }
        lastX = e.x; lastY = e.y
    }

    private fun measure(e: MotionEvent) {
        cx = (e.getX(0) + e.getX(1)) / 2; cy = (e.getY(0) + e.getY(1)) / 2
        span = hypot(e.getX(0) - e.getX(1), e.getY(0) - e.getY(1))
    }
    private fun two(e: MotionEvent) {
        val (px, py, ps) = Triple(cx, cy, span)
        measure(e)
        if (multi == Multi.Undecided) {
            if (abs(span - span0) > 2.5f * slop && abs(span - span0) > hypot(cx - cx0, cy - cy0)) multi = Multi.Pinch
            else if (hypot(cx - cx0, cy - cy0) > slop) multi = Multi.Scroll
            else return
            moved = true
        }
        if (multi == Multi.Pinch) pad.zoom(span / ps.coerceAtLeast(1f), cx, cy, cx - px, cy - py)
        else scroll(cx - px, cy - py)
    }
    private fun scroll(dx: Float, dy: Float) {
        val s = if (Store.naturalScroll) 1f else -1f
        // About 50 dp of finger travel make one notch, which moves a page as far as the finger.
        restX -= dx * s * 120 / (50 * dp)
        restY += dy * s * 120 / (50 * dp)
        val x = restX.toInt(); val y = restY.toInt()
        if (x == 0 && y == 0) return
        restX -= x; restY -= y
        pad.wheel(x, y)
    }

    private var vx = 0f; private var vy = 0f; private var flingAt = 0L
    private fun letGo() {
        val v = speed ?: return
        v.computeCurrentVelocity(1000)
        vx = v.xVelocity; vy = v.yVelocity
        fingers = 3 // the finger still down no longer scrolls
        if (hypot(vx, vy) > 300 * dp) { flingAt = SystemClock.uptimeMillis(); main.postDelayed(fling, 8) }
    }
    private val fling = object : Runnable {
        override fun run() {
            val now = SystemClock.uptimeMillis()
            val t = (now - flingAt) / 1000f
            flingAt = now
            scroll(vx * t, vy * t)
            val keep = exp(-3.2f * t)
            vx *= keep; vy *= keep
            if (hypot(vx, vy) > 40 * dp) main.postDelayed(this, 8)
        }
    }
}
