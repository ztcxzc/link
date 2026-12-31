// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Modifier keys stay armed until the next key. Tapping an armed one again sends it alone, which opens Start with Win. */
@Composable
fun Keyboard(own: Boolean, onOwn: () -> Unit, onClose: () -> Unit) {
    val armed = remember { mutableStateListOf<Int>() }
    var symbols by remember { mutableStateOf(false) }
    var functions by remember { mutableStateOf(false) }

    fun with(f: () -> Unit) {
        armed.forEach { Keys.down(it, true) }
        f()
        armed.reversed().forEach { Keys.down(it, false) }
        armed.clear()
    }
    fun key(vk: Int) = with { Keys.tap(vk) }
    fun type(c: Char) {
        val shift = Keys.SHIFT in armed
        val vk = Keys.keyFor(c)
        if (armed.any { it != Keys.SHIFT } && vk != 0) key(vk)
        else { Keys.text((if (shift) c.uppercaseChar() else c).toString()); armed.clear() }
    }
    fun arm(vk: Int) { if (vk in armed) { armed -= vk; key(vk) } else armed += vk }

    @Composable fun RowScope.special(label: String, vk: Int, repeat: Boolean = false, weight: Float = 1f) = Cap(label, weight, small = true, repeat = repeat) { key(vk) }
    @Composable fun RowScope.hold(label: String, vk: Int) = Cap(label, small = true, on = vk in armed) { arm(vk) }
    @Composable fun RowScope.arrow(i: ImageVector, name: String, vk: Int) = Cap(name, icon = i, repeat = true) { key(vk) }

    // A phone has no room for keys of ours below; its own keyboard is better there.
    if (!Look.wide) return Row(Modifier.fillMaxWidth().background(C.bg).horizontalScroll(rememberScrollState()).padding(8.dp, 6.dp), Arrangement.spacedBy(6.dp)) {
        @Composable fun wide(content: @Composable RowScope.() -> Unit) = Row(Modifier.width(52.dp), content = content)
        wide { special("Esc", 0x1B) }; wide { special("Tab", 0x09) }
        wide { hold("Ctrl", Keys.CTRL) }; wide { hold("Alt", Keys.ALT) }; wide { hold("Win", Keys.WIN) }; wide { special("Del", 0x2E, true) }
        wide { arrow(Icons.back, "Left", 0x25) }; wide { arrow(Icons.up, "Up", 0x26) }; wide { arrow(Icons.down, "Down", 0x28) }; wide { arrow(Icons.right, "Right", 0x27) }
        for (i in 1..12) wide { special("F$i", 0x6F + i) }
        listOf("Ins" to 0x2D, "Home" to 0x24, "End" to 0x23, "PgUp" to 0x21, "PgDn" to 0x22).forEach { (n, vk) -> wide { special(n, vk, true) } }
    }
    Column(Modifier.fillMaxWidth().background(C.bg).padding(24.dp, 16.dp), Arrangement.spacedBy(8.dp)) {
        @Composable fun line(indent: Int = 0, content: @Composable RowScope.() -> Unit) = Row(Modifier.fillMaxWidth().padding(horizontal = indent.dp), Arrangement.spacedBy(8.dp), content = content)
        line {
            if (functions) {
                for (i in 1..12) special("F$i", 0x6F + i)
                listOf("Ins" to 0x2D, "Home" to 0x24, "End" to 0x23, "PgUp" to 0x21, "PgDn" to 0x22).forEach { (n, vk) -> special(n, vk, true) }
            } else {
                special("Esc", 0x1B); special("Tab", 0x09)
                hold("Ctrl", Keys.CTRL); hold("Alt", Keys.ALT); hold("Win", Keys.WIN); special("Del", 0x2E, true)
                arrow(Icons.back, "Left", 0x25); arrow(Icons.up, "Up", 0x26); arrow(Icons.down, "Down", 0x28); arrow(Icons.right, "Right", 0x27)
            }
            Cap("Fn", small = true, on = functions) { functions = !functions }
            if (!functions) { if (Look.wide) Cap("Android's keyboard", icon = Icons.keyboard, on = own) { onOwn() }; Cap("Close the keyboard", icon = Icons.keyboardDown) { onClose() } }
        }
        // Android's own keyboard covers this area; the row above it stays usable.
        if (own) return@Column Spacer(Modifier.fillMaxWidth().height(300.dp))
        val rows = if (symbols) listOf("1234567890", "!@#$%^&*()", "-_=+/\\|~`€") else listOf("qwertyuiop", "asdfghjkl", "zxcvbnm")
        val shift = Keys.SHIFT in armed
        @Composable fun RowScope.letters(s: String) = s.forEach { c -> Cap(if (shift) c.uppercase() else c.toString()) { type(c) } }
        fun toggle() { if (!armed.remove(Keys.SHIFT)) armed += Keys.SHIFT }
        line { letters(rows[0]); Cap("Backspace", 1.1f, icon = Icons.erase, repeat = true) { key(0x08) } }
        line(if (symbols) 0 else 24) { letters(rows[1]); special("Enter", 0x0D, weight = 1.3f) }
        line { if (!symbols) Cap("Shift", 1.25f, small = true, on = shift) { toggle() }; letters(rows[2]); if (symbols) letters("?") else Cap("Shift", 1.25f, small = true, on = shift) { toggle() } }
        line {
            Cap(if (symbols) "abc" else "123", 1.3f, small = true) { symbols = !symbols }
            if (symbols) letters("{}[]<>;:'\"")
            letters(",")
            Cap("Space", if (symbols) 3f else 7f, small = true, repeat = true) { if (armed.isEmpty()) Keys.tap(0x20) else key(0x20) }
            letters(".")
            special("Enter", 0x0D, weight = 1.5f)
        }
    }
}

/** Acts when touched, not when released, and repeats while held if asked to. */
@Composable
private fun RowScope.Cap(label: String, weight: Float = 1f, icon: ImageVector? = null, small: Boolean = false, on: Boolean = false, repeat: Boolean = false, onPress: () -> Unit) {
    var down by remember { mutableStateOf(false) }
    val act by rememberUpdatedState(onPress)
    val scope = rememberCoroutineScope()
    val view = LocalView.current
    val ink = if (on) C.onAccent else C.text
    Box(
        Modifier.weight(weight).height(if (Look.wide) 50.dp else 40.dp).clip(RoundedCornerShape(8.dp)).background(if (on) C.accent else if (down) C.pressed else C.high).semantics { contentDescription = label }.pointerInput(repeat) {
            awaitEachGesture {
                awaitFirstDown()
                down = true
                view.performHapticFeedback(android.view.HapticFeedbackConstants.KEYBOARD_TAP)
                act()
                val again: Job? = if (repeat) scope.launch { delay(400); while (true) { act(); delay(40) } } else null
                waitForUpOrCancellation()
                again?.cancel()
                down = false
            }
        }, Alignment.Center,
    ) { if (icon != null) Icon(icon, color = ink) else Txt(label, if (small) T.small else T.nav, ink, lines = 1) }
}
