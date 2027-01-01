// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.annotation.SuppressLint
import android.content.Context
import android.text.InputType
import android.os.Build
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.PointerIcon
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.ImageView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** The remote desktop: the decoder draws straight into the surface, the pointer is laid over it. */
@SuppressLint("ViewConstructor", "ClickableViewAccessibility")
class RemoteView(c: Context) : ViewGroup(c), SurfaceHolder.Callback, Pad {
    private val video = SurfaceView(c)
    private val pointer = ImageView(c).apply { scaleType = ImageView.ScaleType.FIT_XY; visibility = INVISIBLE; pivotX = 0f; pivotY = 0f }
    /** A game has taken the pointer: what counts is how far something moves, not where it is. */
    private var held = false
    private val gestures = Gestures(this, this, { held }) { if (held) Touch.Trackpad else Store.touch }
    private var session = 0L
    private var screenW = 2560
    private var screenH = 1440
    private var custom = 1f
    private var panX = 0f; private var panY = 0f
    private var left = 0f; private var top = 0f; private var w = 1f; private var h = 1f
    private var shape = -1
    private var ready = false
    private var restX = 0f; private var restY = 0f
    private var pointerX = 0; private var pointerY = 0
    /** Called when a touch lands on the desktop. */
    var onTouched: () -> Unit = {}

    init {
        addView(video)
        addView(pointer)
        video.holder.addCallback(this)
        isFocusable = true
        isFocusableInTouchMode = true
        keepScreenOn = false
        pointerIcon = PointerIcon.getSystemIcon(c, PointerIcon.TYPE_NULL)
    }

    fun bind(s: Long, info: StreamInfo?) {
        if (info != null && (info.screenWidth != screenW || info.screenHeight != screenH)) {
            screenW = info.screenWidth; screenH = info.screenHeight
            custom = 1f; panX = 0f; panY = 0f
            place()
        }
        if (s != session) {
            session = s
            if (s != 0L && ready) Native.setSurface(s, video.holder.surface)
        }
    }

    /** Keeps the current picture for the first page. */
    fun keep(id: String) { if (ready) LastPicture.take(video, id) }

    // ------------------------------------------------------------ place on the screen

    private val fit get() = min(width.toFloat() / screenW, height.toFloat() / screenH)
    private val scale get() = when (Store.scale) { Scale.Fit -> fit; Scale.Full -> 1f; Scale.Custom -> fit * custom }

    /** Dots at the bottom hidden by a phone's keyboard; the desktop moves up so far that the pointer stays in sight. */
    var covered = 0
        set(v) { if (field != v) { field = v; lift = 0f; place() } }
    private var lift = 0f
    private fun liftFor(y: Float): Float {
        if (covered == 0) return 0f
        val free = (height - covered).toFloat()
        val seen = y - lift
        return if (seen in free * .2f..free * .75f) lift else (y - free / 2).coerceIn(0f, covered.toFloat())
    }

    fun place() {
        if (width == 0 || height == 0) return
        val s = scale
        w = screenW * s; h = screenH * s
        val roomX = max(0f, (w - width) / 2); val roomY = max(0f, (h - height) / 2)
        panX = panX.coerceIn(-roomX, roomX); panY = panY.coerceIn(-roomY, roomY)
        left = (width - w) / 2 + panX; top = (height - h) / 2 + panY
        lift = liftFor(top + pointerY * h / screenH); top -= lift
        val l = left.roundToInt(); val t = top.roundToInt()
        val vw = w.roundToInt(); val vh = h.roundToInt()
        if (video.width != vw || video.height != vh) video.measure(MeasureSpec.makeMeasureSpec(vw, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(vh, MeasureSpec.EXACTLY))
        video.layout(l, t, l + vw, t + vh)
        placePointer()
    }
    override fun onMeasure(a: Int, b: Int) = setMeasuredDimension(MeasureSpec.getSize(a), MeasureSpec.getSize(b))
    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) = place()

    override fun zoom(factor: Float, x: Float, y: Float, dx: Float, dy: Float) {
        if (Store.scale != Scale.Custom) { custom = scale / fit; Store.scale(Scale.Custom) }
        val before = custom
        custom = (custom * factor).coerceIn(1f, 6f)
        val f = custom / before
        // The point under the fingers stays under the fingers.
        panX = (panX + width / 2f - x) * f + x - width / 2f + dx
        panY = (panY + height / 2f - y) * f + y - height / 2f + dy
        place()
    }

    // ------------------------------------------------------------ pointer

    private val pointerListener = { x: Int, y: Int, visible: Boolean, s: Int, taken: Boolean ->
        if (taken != held) {
            held = taken
            gestures.cancel()
            if (!taken && hasPointerCapture()) releasePointerCapture()
        }
        pointerX = x; pointerY = y
        val c = Remote.shapes[s]
        if (s != shape && c != null) {
            shape = s
            pointer.setImageBitmap(c.bitmap)
            pointer.measure(MeasureSpec.makeMeasureSpec(c.bitmap.width, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(c.bitmap.height, MeasureSpec.EXACTLY))
            pointer.layout(0, 0, c.bitmap.width, c.bitmap.height)
        }
        val v = if (visible && c != null) VISIBLE else INVISIBLE
        if (pointer.visibility != v) pointer.visibility = v
        if (Store.touch == Touch.Trackpad && !held && Store.scale != Scale.Fit) follow()
        if (covered > 0 && liftFor(top + lift + y * h / screenH) != lift) place()
        placePointer()
    }
    private fun placePointer() {
        val c = Remote.shapes[shape] ?: return
        val s = w / screenW
        pointer.scaleX = s; pointer.scaleY = s
        pointer.translationX = left + (pointerX - c.hotX) * s
        pointer.translationY = top + (pointerY - c.hotY) * s
    }
    /** Keeps the pointer in sight while the desktop is larger than the screen. */
    private fun follow() {
        val s = w / screenW
        val x = left + pointerX * s; val y = top + pointerY * s
        val m = 80 * resources.displayMetrics.density
        val dx = if (x < m) m - x else if (x > width - m) width - m - x else 0f
        val dy = if (y < m) m - y else if (y > height - m) height - m - y else 0f
        if (dx != 0f || dy != 0f) { panX += dx; panY += dy; place() }
    }

    override fun move(x: Float, y: Float) {
        if (!held) Remote.input(Key.MOVE, ((x - left) / w * 65536).toInt().coerceIn(0, 65535), ((y - top) / h * 65536).toInt().coerceIn(0, 65535))
    }
    override fun moveBy(dx: Float, dy: Float) {
        val s = w / screenW
        restX += dx / s; restY += dy / s
        val x = restX.toInt(); val y = restY.toInt()
        restX -= x; restY -= y
        if (x != 0 || y != 0) Remote.input(Key.MOVE_BY, x, y)
    }
    override fun button(button: Int, down: Boolean) = Remote.input(Key.BUTTON, button, if (down) 1 else 0)
    override fun wheel(dx: Int, dy: Int) = Remote.input(Key.WHEEL, dx, dy)

    override fun onInterceptTouchEvent(e: MotionEvent) = true
    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (e.actionMasked == MotionEvent.ACTION_DOWN) { onTouched(); if (!isFocused) requestFocus() }
        if (e.isFromSource(InputDevice.SOURCE_MOUSE)) { if (e.actionMasked == MotionEvent.ACTION_DOWN) requestUnbufferedDispatch(e); mouse(e); return true }
        if (e.getToolType(0) == MotionEvent.TOOL_TYPE_STYLUS) return stylus(e)
        return gestures.handle(e)
    }
    override fun onGenericMotionEvent(e: MotionEvent): Boolean {
        if (e.isFromSource(InputDevice.SOURCE_CLASS_POINTER)) { mouse(e); return true }
        return super.onGenericMotionEvent(e)
    }
    /** The mouse itself, no longer the arrow: otherwise it would stop at the edge of this screen. */
    override fun onCapturedPointerEvent(e: MotionEvent): Boolean {
        if (e.actionMasked == MotionEvent.ACTION_MOVE || e.actionMasked == MotionEvent.ACTION_HOVER_MOVE) {
            var x = e.x; var y = e.y
            for (i in 0 until e.historySize) { x += e.getHistoricalX(i); y += e.getHistoricalY(i) }
            turn(x, y)
        } else mouse(e)
        return true
    }
    /** Dots of the mouse, unchanged by the size of the picture. */
    private fun turn(dx: Float, dy: Float) {
        restX += dx; restY += dy
        val x = restX.toInt(); val y = restY.toInt()
        restX -= x; restY -= y
        if (x != 0 || y != 0) Remote.input(Key.MOVE_BY, x, y)
    }
    private fun mouse(e: MotionEvent) {
        if (held && !hasPointerCapture() && e.isFromSource(InputDevice.SOURCE_MOUSE)) requestPointerCapture()
        when (e.actionMasked) {
            MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE, MotionEvent.ACTION_MOVE, MotionEvent.ACTION_DOWN -> move(e.x, e.y)
            MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.ACTION_BUTTON_RELEASE -> {
                val b = when (e.actionButton) { MotionEvent.BUTTON_PRIMARY -> 0; MotionEvent.BUTTON_SECONDARY -> 1; MotionEvent.BUTTON_TERTIARY -> 2; MotionEvent.BUTTON_BACK -> 3; MotionEvent.BUTTON_FORWARD -> 4; else -> return }
                move(e.x, e.y)
                button(b, e.actionMasked == MotionEvent.ACTION_BUTTON_PRESS)
            }
            MotionEvent.ACTION_SCROLL -> wheel((e.getAxisValue(MotionEvent.AXIS_HSCROLL) * 120).roundToInt(), (e.getAxisValue(MotionEvent.AXIS_VSCROLL) * 120).roundToInt())
            MotionEvent.ACTION_CANCEL -> (0..2).forEach { button(it, false) }
        }
    }
    private var penButton = 0
    private fun stylus(e: MotionEvent): Boolean {
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                requestUnbufferedDispatch(e)
                penButton = if (e.buttonState and MotionEvent.BUTTON_STYLUS_PRIMARY != 0) 1 else 0
                move(e.x, e.y); button(penButton, true)
            }
            MotionEvent.ACTION_MOVE -> move(e.x, e.y)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> button(penButton, false)
        }
        return true
    }

    // ------------------------------------------------------------ Android's own keyboard

    fun systemKeyboard(show: Boolean) {
        val m = context.getSystemService(InputMethodManager::class.java)
        if (show) { requestFocus(); m.showSoftInput(this, 0) } else m.hideSoftInputFromWindow(windowToken, 0)
    }
    val systemKeyboardShown get() = ViewCompat.getRootWindowInsets(this)?.isVisible(WindowInsetsCompat.Type.ime()) == true
    /** Keys of a connected keyboard, taken before Android's keyboard app: it would type them as well. */
    override fun dispatchKeyEventPreIme(e: KeyEvent) = Pads.key(e) || Keys.forPc(e) || super.dispatchKeyEventPreIme(e)
    override fun onCheckIsTextEditor() = true
    override fun onCreateInputConnection(out: EditorInfo): InputConnection {
        out.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        out.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_ACTION_NONE
        return Typing()
    }
    /** Words still being composed are typed at once and corrected as they change. */
    private inner class Typing : BaseInputConnection(this, true) {
        private var composing = ""
        private fun replace(new: String) {
            val same = composing.commonPrefixWith(new)
            repeat(composing.codePointCount(same.length, composing.length)) { Keys.tap(0x08) }
            Keys.text(new.substring(same.length))
        }
        override fun setComposingText(t: CharSequence, p: Int): Boolean { replace(t.toString()); composing = t.toString(); return super.setComposingText(t, p) }
        override fun commitText(t: CharSequence, p: Int): Boolean { replace(t.toString()); composing = ""; editable?.clear(); return true }
        override fun finishComposingText(): Boolean { composing = ""; editable?.clear(); return true }
        override fun deleteSurroundingText(b: Int, a: Int): Boolean { repeat(b) { Keys.tap(0x08) }; repeat(a) { Keys.tap(0x2E) }; return true }
        override fun sendKeyEvent(e: KeyEvent): Boolean { Keys.physical(e); return true }
        override fun performEditorAction(a: Int): Boolean { Keys.tap(0x0D); return true }
    }

    // ------------------------------------------------------------ surface and display rhythm

    override fun surfaceCreated(h: SurfaceHolder) {}
    override fun surfaceChanged(h: SurfaceHolder, f: Int, w: Int, hh: Int) {
        if (ready) return // the codec sets its own picture size
        ready = true
        Panel.ask(h.surface)
        if (session != 0L) Native.setSurface(session, h.surface)
    }
    override fun surfaceDestroyed(h: SurfaceHolder) {
        ready = false
        if (session != 0L) Native.setSurface(session, null)
    }
    private val beat = Beat.of({ period }) { deadline, present ->
        if (isAttachedToWindow) {
            Panel.seen(display)
            if (session != 0L) Native.vsync(session, deadline, present, period)
        }
    }
    private val period get() = (1e9 / (display?.refreshRate ?: 60f)).toLong()
    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        // A controller's sticks would otherwise wait for the next refresh of the display.
        if (Build.VERSION.SDK_INT >= 30) requestUnbufferedDispatch(InputDevice.SOURCE_CLASS_JOYSTICK)
        Remote.onPointer = pointerListener
        Panel.radio(context, true)
        beat.start()
        requestFocus()
    }
    override fun onDetachedFromWindow() {
        gestures.cancel()
        Panel.radio(context, false)
        beat.stop()
        if (Remote.onPointer === pointerListener) Remote.onPointer = null
        super.onDetachedFromWindow()
    }
}

/** The lower half in portrait: a plain trackpad. */
@SuppressLint("ViewConstructor", "ClickableViewAccessibility")
class TrackpadView(c: Context) : View(c), Pad {
    private val gestures = Gestures(this, this) { Touch.Trackpad }
    private var restX = 0f; private var restY = 0f
    override fun onTouchEvent(e: MotionEvent) = gestures.handle(e)
    override fun move(x: Float, y: Float) {}
    override fun moveBy(dx: Float, dy: Float) {
        restX += dx; restY += dy
        val x = restX.toInt(); val y = restY.toInt()
        restX -= x; restY -= y
        if (x != 0 || y != 0) Remote.input(Key.MOVE_BY, x, y)
    }
    override fun button(button: Int, down: Boolean) = Remote.input(Key.BUTTON, button, if (down) 1 else 0)
    override fun wheel(dx: Int, dy: Int) = Remote.input(Key.WHEEL, dx, dy)
}
