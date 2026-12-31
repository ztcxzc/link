// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.view.Surface

/** The native library: networking, encryption, decoding. Numbers returned here are handles or, when negative, errors. */
object Native {
    init { System.loadLibrary("lanremote") }

    external fun newIdentity(): ByteArray
    /** Decoders to try, best first, separated by commas. */
    external fun decoders(hevc: String, h264: String)
    external fun fingerprint(key: ByteArray): String
    external fun beacon(data: ByteArray, length: Int): String?
    external fun beaconId(key: ByteArray): String

    /** Blocking. [purpose]: 0 session, 1 files, 2 network test. */
    external fun connect(host: String, port: Int, identity: ByteArray, name: String, model: String, known: ByteArray?, purpose: Int, events: SessionEvents): Long
    external fun hostKey(connection: Long): ByteArray?
    external fun hostName(connection: Long): String
    external fun hostInfo(connection: Long): String
    external fun paired(connection: Long): Boolean
    external fun pair(connection: Long, code: String): Int
    external fun discard(connection: Long)
    external fun test(connection: Long, seconds: Int, everyMs: Int, events: TestEvents): IntArray?
    external fun stopTest()

    external fun start(connection: Long, settings: IntArray, events: SessionEvents): Long
    external fun setSurface(session: Long, surface: Surface?)
    external fun input(session: Long, events: IntArray, count: Int)
    external fun change(session: Long, settings: IntArray)
    external fun vsync(session: Long, deadline: Long, present: Long, period: Long)
    external fun thermal(session: Long, status: Int)
    external fun sendClipboard(session: Long, text: String)
    external fun secureAttention(session: Long)
    external fun stats(session: Long): IntArray?
    external fun frames(session: Long): Int
    external fun decoderName(session: Long): String
    external fun close(session: Long)

    external fun filesNew(folder: String, events: FileEvents): Long
    external fun filesRun(files: Long, connection: Long)
    external fun filesSend(files: Long, name: String, size: Long, descriptor: Int)
    external fun filesSendPath(files: Long, path: String): Boolean
    external fun filesPending(files: Long): Boolean
    external fun filesControl(files: Long, id: Long, action: Int)
    external fun filesList(files: Long): String
}

/** Called from native threads. */
interface SessionEvents {
    fun onAsking()
    fun onStream(h264: Int, width: Int, height: Int, screenWidth: Int, screenHeight: Int, fps: Int, attention: Boolean)
    fun onPointer(x: Int, y: Int, visible: Boolean, shape: Int)
    fun onCursorShape(id: Int, width: Int, height: Int, hotX: Int, hotY: Int, rgba: ByteArray)
    fun onClipboard(text: String)
    fun onClosed(reason: Int)
    fun onRunTest()
}
interface FileEvents { fun onFiles() }
interface TestEvents { fun onSample(number: Int, micros: Int) }

object Key {
    const val MOVE = 0; const val MOVE_BY = 1; const val BUTTON = 2; const val WHEEL = 3
    const val KEY = 4; const val CHAR = 5; const val RELEASE_ALL = 6
}

/** One second of measurements. Times are in milliseconds. */
class Stats(a: IntArray) {
    val rtt = a[0] / 1000f
    val jitter = a[1] / 1000f
    val packets = a[2]
    val repaired = a[3]
    val resends = a[4]
    val lostFrames = a[5]
    val frames = a[6]
    val network = a[7] / 1000f
    val decode = a[8] / 1000f
    val display = a[9] / 1000f
    val total = a[10] / 1000f
    val hostFps = a[11] / 100f
    val capture = a[12] / 1000f
    val encode = a[13] / 1000f
    val mbps = a[14] / 1000f
    val targetMbps = a[15] / 1000f
    val restarts = a[16]
    val failed = a[17] != 0
    /** Packets that did not arrive at first and had to be repaired or sent again. */
    val loss = 100f * (repaired + resends) / (packets + resends).coerceAtLeast(1)
    val frameTime = if (hostFps > 0) 1000f / hostFps else 0f
}
