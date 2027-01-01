// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.view.Surface

/** The native library: networking, encryption, decoding. Numbers returned here are handles or, when negative, errors. */
object Native {
    init { System.loadLibrary("lanremote") }

    external fun newIdentity(): ByteArray
    /** Decoders to try, best first, separated by commas. */
    external fun decoders(hevc: String, h264: String, av1: String)
    /** Blocking. [codec]: 0 HEVC, 1 H.264, 2 AV1. Microseconds per picture and pictures per second of this decoder, or null if it fails. */
    external fun trial(codec: Int, name: String, clip: ByteArray): IntArray?
    external fun fingerprint(key: ByteArray): String
    external fun beacon(data: ByteArray, length: Int): String?
    external fun beaconId(key: ByteArray): String

    /** Blocking. [purpose]: 0 session, 1 files, 2 network test, 3 USB device. */
    external fun connect(host: String, port: Int, identity: ByteArray, name: String, model: String, known: ByteArray?, purpose: Int, events: SessionEvents): Long
    external fun hostKey(connection: Long): ByteArray?
    external fun hostName(connection: Long): String
    external fun hostInfo(connection: Long): String
    external fun paired(connection: Long): Boolean
    external fun pair(connection: Long, code: String): Int
    external fun discard(connection: Long)
    external fun test(connection: Long, seconds: Int, everyMs: Int, events: TestEvents): IntArray?
    external fun stopTest()

    /** [decoders] as from [Decoders.list]. */
    external fun start(connection: Long, settings: IntArray, decoders: String, events: SessionEvents): Long
    external fun setSurface(session: Long, surface: Surface?)
    external fun input(session: Long, events: IntArray, count: Int)
    external fun change(session: Long, settings: IntArray)
    /** Another screen (width, height, Hz), or other decoders than at the start. */
    external fun device(session: Long, screen: IntArray, decoders: String)
    /** What a game should get, see bridge.rs. False if the PC does not know how. */
    external fun gaming(session: Long, wishes: IntArray, decoders: String): Boolean
    /** See [Timing]; null while no game is streamed. */
    external fun timing(session: Long): IntArray?
    external fun vsync(session: Long, deadline: Long, present: Long, period: Long)
    external fun thermal(session: Long, status: Int)
    external fun sendClipboard(session: Long, text: String)
    external fun secureAttention(session: Long)
    external fun stats(session: Long): IntArray?
    external fun frames(session: Long): Int
    external fun decoderName(session: Long): String
    external fun close(session: Long)

    external fun usbNew(): Long
    /** Blocking. Lends the device behind [descriptor] until one side ends it; the file stays ours. Returns why, see [Usb.why]. */
    external fun usbLend(usb: Long, connection: Long, descriptor: Int, maker: String, name: String, serial: String, events: UsbEvents): Int
    external fun usbStop(usb: Long)
    external fun usbFree(usb: Long)
    /** Requests, failed, cancelled, open, bytes to the device, bytes from it, microseconds per answer. */
    external fun usbStats(usb: Long): LongArray?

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
    fun onStream(codec: Int, width: Int, height: Int, screenWidth: Int, screenHeight: Int, fps: Int, attention: Boolean, gaming: Boolean)
    /** [held]: a game has taken the pointer, so that only movement counts. */
    fun onPointer(x: Int, y: Int, visible: Boolean, shape: Int, held: Boolean)
    /** The game that is streamed, empty if it has no name, or null when it is over. */
    fun onPlaying(name: String?)
    fun onCursorShape(id: Int, width: Int, height: Int, hotX: Int, hotY: Int, rgba: ByteArray)
    fun onClipboard(text: String)
    fun onClosed(reason: Int)
    fun onRunTest()
}
/** 1 the PC's owner is being asked, 2 Windows has the device. */
interface UsbEvents { fun onUsb(state: Int) }
interface FileEvents { fun onFiles() }
interface TestEvents { fun onSample(number: Int, micros: Int) }

object Key {
    const val MOVE = 0; const val MOVE_BY = 1; const val BUTTON = 2; const val WHEEL = 3
    const val KEY = 4; const val CHAR = 5; const val RELEASE_ALL = 6; const val PAD = 7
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

/** Half, 90, 95, 99 of 100 values are at most this, and the largest. Milliseconds. */
class Spread(a: IntArray, at: Int) {
    val half = a[at] / 1000f; val p90 = a[at + 1] / 1000f; val p95 = a[at + 2] / 1000f; val p99 = a[at + 3] / 1000f; val most = a[at + 4] / 1000f
}
/** One second of a game, in the order of bridge.rs. */
class Timing(a: IntArray) {
    val pictures = a[0]; val dropped = a[1]; val breaks = a[2]; val packets = a[3]; val lost = a[4]; val repaired = a[5]
    val sent = a[6]; val skipped = a[7]; val mbps = a[8] / 1000f; val peak = a[9] / 1000f; val target = a[10] / 1000f
    val repair = a[11]; val repeated = a[12]; val bridges = a[13]; val starts = a[14]
    val capture = Spread(a, 15); val colour = Spread(a, 20); val encode = Spread(a, 25); val send = Spread(a, 30)
    val network = Spread(a, 35); val decode = Spread(a, 40); val display = Spread(a, 45); val total = Spread(a, 50)
    val roundTrip = Spread(a, 55); val response = Spread(a, 60); val interval = Spread(a, 65); val input = Spread(a, 70)
    val loss = 100f * lost / (packets + lost).coerceAtLeast(1)
}
