// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.view.KeyEvent
import android.view.KeyEvent.*

/** Android key codes and characters to Windows virtual keys. */
object Keys {
    const val SHIFT = 0xA0; const val CTRL = 0xA2; const val ALT = 0xA4; const val WIN = 0x5B

    private val map = HashMap<Int, Int>().apply {
        for (i in 0..25) put(KEYCODE_A + i, 0x41 + i)
        for (i in 0..9) { put(KEYCODE_0 + i, 0x30 + i); put(KEYCODE_NUMPAD_0 + i, 0x60 + i) }
        for (i in 0..11) put(KEYCODE_F1 + i, 0x70 + i)
        putAll(mapOf(
            KEYCODE_ENTER to 0x0D, KEYCODE_NUMPAD_ENTER to 0x0D, KEYCODE_SPACE to 0x20, KEYCODE_TAB to 0x09, KEYCODE_ESCAPE to 0x1B,
            KEYCODE_DEL to 0x08, KEYCODE_FORWARD_DEL to 0x2E, KEYCODE_INSERT to 0x2D, KEYCODE_MOVE_HOME to 0x24, KEYCODE_MOVE_END to 0x23,
            KEYCODE_PAGE_UP to 0x21, KEYCODE_PAGE_DOWN to 0x22, KEYCODE_DPAD_LEFT to 0x25, KEYCODE_DPAD_UP to 0x26, KEYCODE_DPAD_RIGHT to 0x27, KEYCODE_DPAD_DOWN to 0x28,
            KEYCODE_SHIFT_LEFT to 0xA0, KEYCODE_SHIFT_RIGHT to 0xA1, KEYCODE_CTRL_LEFT to 0xA2, KEYCODE_CTRL_RIGHT to 0xA3, KEYCODE_ALT_LEFT to 0xA4, KEYCODE_ALT_RIGHT to 0xA5,
            KEYCODE_META_LEFT to 0x5B, KEYCODE_META_RIGHT to 0x5C, KEYCODE_MENU to 0x5D, KEYCODE_CAPS_LOCK to 0x14, KEYCODE_NUM_LOCK to 0x90, KEYCODE_SCROLL_LOCK to 0x91,
            KEYCODE_SYSRQ to 0x2C, KEYCODE_BREAK to 0x13, KEYCODE_SEMICOLON to 0xBA, KEYCODE_EQUALS to 0xBB, KEYCODE_COMMA to 0xBC, KEYCODE_MINUS to 0xBD,
            KEYCODE_PERIOD to 0xBE, KEYCODE_SLASH to 0xBF, KEYCODE_GRAVE to 0xC0, KEYCODE_LEFT_BRACKET to 0xDB, KEYCODE_BACKSLASH to 0xDC, KEYCODE_RIGHT_BRACKET to 0xDD, KEYCODE_APOSTROPHE to 0xDE,
            KEYCODE_NUMPAD_MULTIPLY to 0x6A, KEYCODE_NUMPAD_ADD to 0x6B, KEYCODE_NUMPAD_SUBTRACT to 0x6D, KEYCODE_NUMPAD_DOT to 0x6E, KEYCODE_NUMPAD_DIVIDE to 0x6F,
            KEYCODE_MEDIA_PLAY_PAUSE to 0xB3, KEYCODE_MEDIA_NEXT to 0xB0, KEYCODE_MEDIA_PREVIOUS to 0xB1,
        ))
    }

    private val LOCAL = setOf(KEYCODE_BACK, KEYCODE_VOLUME_UP, KEYCODE_VOLUME_DOWN, KEYCODE_VOLUME_MUTE, KEYCODE_HOME, KEYCODE_POWER)
    /** While the desktop is shown, a connected keyboard belongs to the PC. */
    fun forPc(e: KeyEvent) = Remote.viewer && Remote.phase == Phase.Live && e.keyCode !in LOCAL && physical(e)

    /** A key on a connected keyboard. Volume, power and Android's own Back stay with Android. */
    fun physical(e: KeyEvent): Boolean {
        val vk = map[e.keyCode]
        if (vk != null) {
            if (e.action == ACTION_DOWN) down(vk, true) else if (e.action == ACTION_UP) down(vk, false)
            return true
        }
        @Suppress("DEPRECATION")
        if (e.action == ACTION_MULTIPLE) { e.characters?.let(::text); return true }
        val c = e.unicodeChar
        if (c == 0 || c and KeyCharacterMap_COMBINING != 0) return false
        if (e.action == ACTION_DOWN) Remote.input(Key.CHAR, c, 0)
        return true
    }
    private const val KeyCharacterMap_COMBINING = Int.MIN_VALUE

    fun down(vk: Int, on: Boolean) = Remote.input(Key.KEY, vk, if (on) 1 else 0)
    fun tap(vk: Int) = Remote.input(intArrayOf(Key.KEY, vk, 1, Key.KEY, vk, 0))
    fun together(vks: List<Int>) = Remote.input((vks.flatMap { listOf(Key.KEY, it, 1) } + vks.reversed().flatMap { listOf(Key.KEY, it, 0) }).toIntArray())
    /** Exact characters, whatever keyboard layout the PC uses. */
    fun text(s: String) {
        s.codePoints().toArray().toList().chunked(80).forEach { part ->
            Remote.input(part.flatMap { c -> if (c == '\n'.code) listOf(Key.KEY, 0x0D, 1, Key.KEY, 0x0D, 0) else listOf(Key.CHAR, c, 0) }.toIntArray())
        }
    }
    /** The key that carries this character on a US keyboard, for combinations such as Ctrl+C. */
    fun keyFor(c: Char): Int = when (c.lowercaseChar()) {
        in 'a'..'z' -> c.uppercaseChar().code
        in '0'..'9' -> c.code
        ',' -> 0xBC; '.' -> 0xBE; '-' -> 0xBD; '=', '+' -> 0xBB; ';' -> 0xBA; '/' -> 0xBF; '`' -> 0xC0; '[' -> 0xDB; '\\' -> 0xDC; ']' -> 0xDD; '\'' -> 0xDE; ' ' -> 0x20
        else -> 0
    }
}
