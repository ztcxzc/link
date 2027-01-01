// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.content.Context
import android.hardware.input.InputManager
import android.view.InputDevice
import android.view.KeyEvent
import android.view.KeyEvent.*
import android.view.MotionEvent
import android.view.MotionEvent.*
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.math.roundToInt

/** Game controllers connected to this device. While the desktop is shown they belong to the PC, which shows them to games. */
object Pads : InputManager.InputDeviceListener {
    private class Pad(val number: Int) { var keys = 0; var hat = 0; var left = 0; var right = 0; var said = 0; val sticks = intArrayOf(0, 0) }
    private val pads = HashMap<Int, Pad>()
    /** What this device has, for the settings. */
    var names by mutableStateOf(emptyList<String>()); private set
    private var manager: InputManager? = null

    // As XInput numbers them.
    private const val UP = 1; private const val DOWN = 2; private const val LEFT = 4; private const val RIGHT = 8
    private val buttons = mapOf(
        KEYCODE_DPAD_UP to UP, KEYCODE_DPAD_DOWN to DOWN, KEYCODE_DPAD_LEFT to LEFT, KEYCODE_DPAD_RIGHT to RIGHT,
        KEYCODE_BUTTON_START to 0x10, KEYCODE_MENU to 0x10, KEYCODE_BUTTON_SELECT to 0x20, KEYCODE_BACK to 0x20, KEYCODE_BUTTON_THUMBL to 0x40, KEYCODE_BUTTON_THUMBR to 0x80,
        KEYCODE_BUTTON_L1 to 0x100, KEYCODE_BUTTON_R1 to 0x200, KEYCODE_BUTTON_MODE to 0x400,
        KEYCODE_BUTTON_A to 0x1000, KEYCODE_BUTTON_B to 0x2000, KEYCODE_BUTTON_X to 0x4000, KEYCODE_BUTTON_Y to 0x8000,
    )

    fun open(c: Context) {
        manager = c.getSystemService(InputManager::class.java).also { it.registerInputDeviceListener(this, null) }
        look()
    }
    private fun device(id: Int) = manager?.getInputDevice(id)
    /** Some keyboards and remote controls call themselves controllers as well; those have no sticks or no A. */
    private fun isPad(d: InputDevice?) = d != null && !d.isVirtual && (d.supportsSource(InputDevice.SOURCE_GAMEPAD) || d.supportsSource(InputDevice.SOURCE_JOYSTICK)) &&
        d.getMotionRange(AXIS_X) != null && d.hasKeys(KEYCODE_BUTTON_A)[0]
    private fun look() { names = manager?.inputDeviceIds.orEmpty().map(::device).filter(::isPad).map { it!!.name } }
    private fun IntArray?.orEmpty() = this ?: IntArray(0)

    override fun onInputDeviceAdded(id: Int) { look(); if (isPad(device(id))) announce() }
    override fun onInputDeviceChanged(id: Int) = look()
    override fun onInputDeviceRemoved(id: Int) { look(); pads.remove(id)?.let { send(0, it, 0) } }

    private fun live() = Remote.viewer && Remote.phase == Phase.Live
    private fun send(what: Int, p: Pad, value: Int) = Remote.input(Key.PAD, what shl 8 or p.number, value)
    private fun pad(id: Int): Pad? = pads[id] ?: (0..3).firstOrNull { n -> pads.values.none { it.number == n } }?.let { n -> Pad(n).also { pads[id] = it; send(0, it, 1) } }

    /** A new session, or a new controller: many games only look for one when they start. */
    fun announce() {
        if (!live()) return
        pads.clear()
        manager?.inputDeviceIds.orEmpty().filter { isPad(device(it)) }.forEach { pad(it) }
        if (names.isNotEmpty() && Remote.pads == 1) Remote.say("Your controller needs the free ViGEmBus driver on your PC")
    }

    /** A key on a controller and not on a keyboard. */
    fun owns(e: KeyEvent) = (isGamepadButton(e.keyCode) || e.keyCode in buttons) && isPad(e.device)
    fun key(e: KeyEvent): Boolean {
        if (!live() || !owns(e)) return false
        val p = pad(e.deviceId) ?: return true
        val down = e.action == KeyEvent.ACTION_DOWN
        when (e.keyCode) {
            // Controllers that also report how far these are pulled say so right after.
            KEYCODE_BUTTON_L2 -> if (e.device.getMotionRange(AXIS_LTRIGGER) == null && e.device.getMotionRange(AXIS_BRAKE) == null) p.left = if (down) 255 else 0
            KEYCODE_BUTTON_R2 -> if (e.device.getMotionRange(AXIS_RTRIGGER) == null && e.device.getMotionRange(AXIS_GAS) == null) p.right = if (down) 255 else 0
            else -> buttons[e.keyCode]?.let { p.keys = if (down) p.keys or it else p.keys and it.inv() }
        }
        pressed(p)
        return true
    }
    fun motion(e: MotionEvent): Boolean {
        if (!live() || !e.isFromSource(InputDevice.SOURCE_JOYSTICK) || e.actionMasked != ACTION_MOVE || !isPad(e.device)) return false
        val p = pad(e.deviceId) ?: return true
        val x = e.getAxisValue(AXIS_HAT_X); val y = e.getAxisValue(AXIS_HAT_Y)
        p.hat = (if (y < -.5f) UP else 0) or (if (y > .5f) DOWN else 0) or (if (x < -.5f) LEFT else 0) or (if (x > .5f) RIGHT else 0)
        fun pulled(a: Int, b: Int) = (maxOf(e.getAxisValue(a), e.getAxisValue(b)).coerceIn(0f, 1f) * 255).roundToInt()
        if (e.device.getMotionRange(AXIS_LTRIGGER) != null || e.device.getMotionRange(AXIS_BRAKE) != null) p.left = pulled(AXIS_LTRIGGER, AXIS_BRAKE)
        if (e.device.getMotionRange(AXIS_RTRIGGER) != null || e.device.getMotionRange(AXIS_GAS) != null) p.right = pulled(AXIS_RTRIGGER, AXIS_GAS)
        pressed(p)
        stick(p, 0, e.getAxisValue(AXIS_X), e.getAxisValue(AXIS_Y))
        stick(p, 1, e.getAxisValue(AXIS_Z), e.getAxisValue(AXIS_RZ))
        return true
    }
    private fun pressed(p: Pad) {
        val v = p.keys or p.hat or (p.left shl 16) or (p.right shl 24)
        if (v != p.said) { p.said = v; send(1, p, v) }
    }
    /** Android counts downwards, Windows upwards. */
    private fun stick(p: Pad, which: Int, x: Float, y: Float) {
        fun whole(f: Float) = (f.coerceIn(-1f, 1f) * 32767).roundToInt() and 0xffff
        val v = whole(x) or (whole(-y) shl 16)
        if (v != p.sticks[which]) { p.sticks[which] = v; send(2 + which, p, v) }
    }
}
