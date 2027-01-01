// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.content.Context
import android.media.MediaCodecInfo
import android.media.MediaCodecInfo.CodecCapabilities
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build

/** Finds out what this device can unpack, so that the PC is only asked for pictures that arrive in time. */
object Decoders {
    /** One way to ask for the picture. */
    data class Ask(val h264: Boolean, val width: Int, val height: Int, val fps: Int)

    private class Kind(val mime: String) {
        val list: List<MediaCodecInfo> = runCatching {
            MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { c -> !c.isEncoder && !c.name.endsWith(".secure") && c.supportedTypes.any { it.equals(mime, true) } }
        }.getOrDefault(emptyList()).sortedBy { rank(it) }
        private fun rank(c: MediaCodecInfo): Int = (if (hardware(c)) 0 else 10) + (if (quick(c)) 0 else 1)
        /** Decoders that hand out each picture at once instead of collecting a few first. */
        fun quick(c: MediaCodecInfo) = c.name.contains("low_latency") ||
            Build.VERSION.SDK_INT >= 30 && runCatching { c.getCapabilitiesForType(mime).isFeatureSupported(CodecCapabilities.FEATURE_LowLatency) }.getOrDefault(false)
        val fast get() = list.firstOrNull()?.takeIf(::hardware)
        /** Makers promise much less than many decoders do: a HONOR Pad 9 shows 1.8 times as much. [hope] for twice. */
        fun can(w: Int, h: Int, fps: Int, hope: Boolean): Boolean {
            val v = runCatching { fast?.getCapabilitiesForType(mime)?.videoCapabilities }.getOrNull() ?: return false
            return runCatching { v.areSizeAndRateSupported(w, h, if (hope) fps / 2.0 else fps.toDouble()) }.getOrDefault(false)
        }
    }
    private fun hardware(c: MediaCodecInfo) =
        if (Build.VERSION.SDK_INT >= 29) c.isHardwareAccelerated else listOf("omx.google.", "c2.android.", "c2.google.").none { c.name.startsWith(it, true) }

    private val hevc by lazy { Kind(MediaFormat.MIMETYPE_VIDEO_HEVC) }
    private val avc by lazy { Kind(MediaFormat.MIMETYPE_VIDEO_AVC) }
    private val av1 by lazy { Kind(MediaFormat.MIMETYPE_VIDEO_AV1) }
    /** In the order of the native side. */
    private val kinds get() = listOf(hevc, avc, av1)
    private val CLIPS = listOf("hevc", "h264", "av1")
    fun has(codec: Int) = kinds[codec].fast != null
    val hasHevc get() = hevc.fast != null

    /** Names for the native side, best first, one list per format. */
    fun names() = kinds.map { k -> k.list.joinToString(",") { it.name } }

    // ------------------------------------------------------------ for games

    /** Decodes a few pictures with each hardware decoder, once per version of Android, and remembers how long it took. */
    fun measure(c: Context) = synchronized(this) {
        if (Store.trialsFor == Build.FINGERPRINT) return
        val found = kinds.mapIndexed { i, k ->
            if (Remote.phase != Phase.Idle) return // the decoders are needed for something better
            val name = k.fast?.name ?: return@mapIndexed listOf(0, 0)
            val clip = runCatching { c.assets.open("clips/${CLIPS[i]}.bin").use { it.readBytes() } }.getOrNull() ?: return@mapIndexed listOf(0, 0)
            Native.trial(i, name, clip)?.toList() ?: listOf(-1, 0)
        }
        Store.trials(Build.FINGERPRINT, found.flatten())
    }
    /** Waits until no measurement is running. */
    fun ready() = synchronized(this) {}

    /** One line per hardware decoder that can show [w] x [h], see gaming() in bridge.rs. Without any, the PC is told of
     *  the program for H.264, the least work of the three. */
    fun list(w: Int, h: Int, without: Set<Int>): String = kinds.mapIndexedNotNull { i, k ->
        val c = (k.fast ?: k.list.firstOrNull().takeIf { k === avc && kinds.all { it.fast == null } })?.takeIf { i !in without } ?: return@mapIndexedNotNull null
        val caps = runCatching { c.getCapabilitiesForType(k.mime) }.getOrNull() ?: return@mapIndexedNotNull null
        val v = caps.videoCapabilities ?: return@mapIndexedNotNull null
        val (us, fps) = Store.trials.let { if (it.size == 6) it[2 * i] to it[2 * i + 1] else 0 to 0 }
        if (us < 0) return@mapIndexedNotNull null // it failed when it was tried
        // The trial's pictures are smaller; decoders take about as much longer as the picture has more dots.
        val more = w * h / (1920f * 1072f)
        val promised = runCatching { v.getSupportedFrameRatesFor(w, h).upper.toFloat() }.getOrDefault(0f)
        val most = maxOf(promised * if (Store.modest) 1 else 2, fps / more).coerceAtMost(1000f)
        listOf(i, c.name, v.supportedWidths.upper, v.supportedHeights.upper, most.toInt(), if (k.quick(c)) 1 else 0, (us * more).toInt()).joinToString("\t")
    }.joinToString("\n")

    // ------------------------------------------------------------ for everyday use

    /** The largest size with the screen's shape that is sharp on it: every dot, or an even share of them. */
    fun size(w: Int, h: Int, maxW: Int, maxH: Int): Pair<Int, Int> {
        for ((n, d) in listOf(1 to 1, 3 to 4, 2 to 3, 1 to 2)) {
            val a = w * n / d and 1.inv(); val b = h * n / d and 1.inv()
            if (a <= maxW && b <= maxH) return a to b
        }
        val s = minOf(maxW / w.toFloat(), maxH / h.toFloat())
        return ((w * s).toInt() and 1.inv()) to ((h * s).toInt() and 1.inv())
    }

    /** The largest size with a use here. Dots too small to see cost time and data, so very fine screens get an even share of them,
     *  but never less than Full HD. */
    fun sharpest(w: Int, h: Int, dpi: Float): Pair<Int, Int> {
        val (n, d) = listOf(1 to 1, 3 to 4, 2 to 3, 1 to 2).let { l -> l.firstOrNull { (n, d) -> dpi * n / d <= 430 || l.drop(l.indexOf(n to d) + 1).none { (a, b) -> h * a / b >= 1080 } } ?: l.last() }
        return size(w * n / d, h * n / d, 4096, 2304)
    }
    /** What to ask for, largest first. */
    fun sizes(w: Int, h: Int, dpi: Float, large: Boolean): List<Pair<Int, Int>> {
        val top = sharpest(w, h, dpi)
        val less = listOf(size(w, h, 1920, 1200), size(w, h, 1280, 800))
        return ((if (large) listOf(top, (top.first * 3 / 4 and 1.inv()) to (top.second * 3 / 4 and 1.inv())) else emptyList()) + less)
            .filter { it.first <= top.first && (large || it.first <= less[0].first) }.distinct().sortedByDescending { it.first }
    }

    /** [down] counts how often this device could not keep up; each time something gives way. [hope] is over once it has not. */
    fun best(h264: Boolean, sizes: List<Pair<Int, Int>>, fps: Int, down: Int, hope: Boolean): Ask {
        val old = h264 || !hasHevc
        val k = if (old) avc else hevc
        val all = sizes.flatMap { (w, h) -> listOf(fps, 60, 30).filter { it <= fps }.distinct().map { Ask(old, w, h, it) } }
            // Fluent motion is worth more than the last bit of sharpness, but 30 only comes at the very end.
            .sortedBy { it.fps < 60 }
        // Without any hardware decoder a small picture is all a processor can take.
        val fits = all.filter { k.can(it.width, it.height, it.fps, hope) }.ifEmpty { if (k.fast == null) all.filter { it.width <= 1280 && it.fps <= 60 } else all.takeLast(2) }
        return fits[down.coerceAtMost(fits.lastIndex)]
    }
}
