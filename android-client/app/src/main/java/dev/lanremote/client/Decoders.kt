// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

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
        private fun quick(c: MediaCodecInfo) = c.name.contains("low_latency") ||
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
    val hasHevc get() = hevc.fast != null

    /** Names for the native side, best first, one list per format. */
    fun names(): Pair<String, String> = hevc.list.joinToString(",") { it.name } to avc.list.joinToString(",") { it.name }

    /** The largest size with the screen's shape that is sharp on it: every dot, or an even share of them. */
    fun size(w: Int, h: Int, maxW: Int, maxH: Int): Pair<Int, Int> {
        for ((n, d) in listOf(1 to 1, 3 to 4, 2 to 3, 1 to 2)) {
            val a = w * n / d and 1.inv(); val b = h * n / d and 1.inv()
            if (a <= maxW && b <= maxH) return a to b
        }
        val s = minOf(maxW / w.toFloat(), maxH / h.toFloat())
        return ((w * s).toInt() and 1.inv()) to ((h * s).toInt() and 1.inv())
    }

    /** [down] counts how often this device could not keep up; each time something gives way. [hope] is over once it has not. */
    fun best(h264: Boolean, screenW: Int, screenH: Int, large: Boolean, fps: Int, down: Int, hope: Boolean): Ask {
        val old = h264 || !hasHevc
        val k = if (old) avc else hevc
        val sizes = (if (large) listOf(2560 to 1600) else emptyList()) + listOf(1920 to 1200, 1280 to 800)
        val all = sizes.map { (w, h) -> size(screenW, screenH, w, h) }.distinct().flatMap { (w, h) -> listOf(fps, 60, 30).filter { it <= fps }.distinct().map { Ask(old, w, h, it) } }
            // Fluent motion is worth more than the last bit of sharpness, but 30 only comes at the very end.
            .sortedBy { it.fps < 60 }
        // Without any hardware decoder a small picture is all a processor can take.
        val fits = all.filter { k.can(it.width, it.height, it.fps, hope) }.ifEmpty { if (k.fast == null) all.filter { it.width <= 1280 && it.fps <= 60 } else all.takeLast(2) }
        return fits[down.coerceAtMost(fits.lastIndex)]
    }
}
