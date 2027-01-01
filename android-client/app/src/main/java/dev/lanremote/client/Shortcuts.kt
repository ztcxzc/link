// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.accessibilityservice.AccessibilityService
import android.view.KeyEvent
import android.view.accessibility.AccessibilityEvent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * Android keeps Alt+Tab, the Windows key and others for itself, and no app gets to see them, except for a service the user
 * has switched on in Android's settings. This one only takes the keys of a connected keyboard, only while the desktop is in
 * front, and sends them to the PC. It cannot see what is on the screen, see xml/shortcuts.xml.
 */
class Shortcuts : AccessibilityService() {
    override fun onServiceConnected() { on = true }
    override fun onUnbind(i: android.content.Intent?): Boolean { on = false; return super.onUnbind(i) }
    override fun onKeyEvent(e: KeyEvent) = MainActivity.inFront && !Pads.owns(e) && Keys.forPc(e)
    override fun onAccessibilityEvent(e: AccessibilityEvent?) {}
    override fun onInterrupt() {}

    companion object { var on by mutableStateOf(false); private set }
}
