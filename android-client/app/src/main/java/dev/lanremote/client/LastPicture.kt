// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.view.PixelCopy
import android.view.SurfaceView
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import java.io.File
import java.util.concurrent.Executors

/** What each PC's desktop looked like last. Stays in the app's own storage on this device. */
object LastPicture {
    private lateinit var dir: File
    private val main = Handler(Looper.getMainLooper())
    private val disk = Executors.newSingleThreadExecutor()
    private val pictures = mutableStateMapOf<String, ImageBitmap>()

    operator fun get(id: String?): ImageBitmap? = id?.let { pictures[it] }

    fun init(c: Context) {
        dir = File(c.filesDir, "pictures").apply { mkdirs() }
        disk.execute {
            Store.hosts.toList().forEach { h ->
                val b = BitmapFactory.decodeFile(File(dir, h.id).path)?.asImageBitmap() ?: return@forEach
                main.post { pictures.putIfAbsent(h.id, b) }
            }
        }
    }
    fun take(view: SurfaceView, id: String) {
        if (!Store.picture || view.width == 0 || !view.holder.surface.isValid) return
        val b = Bitmap.createBitmap(1280, (1280L * view.height / view.width).toInt().coerceIn(1, 1280), Bitmap.Config.ARGB_8888)
        runCatching {
            PixelCopy.request(view, b, { r ->
                if (r == PixelCopy.SUCCESS && Store.picture) {
                    pictures[id] = b.asImageBitmap()
                    disk.execute {
                        val tmp = File(dir, "$id.tmp")
                        tmp.outputStream().use { b.compress(if (android.os.Build.VERSION.SDK_INT >= 30) Bitmap.CompressFormat.WEBP_LOSSY else @Suppress("DEPRECATION") Bitmap.CompressFormat.WEBP, 80, it) }
                        tmp.renameTo(File(dir, id))
                    }
                }
            }, main)
        }
    }
    fun forget(id: String) { pictures.remove(id); disk.execute { File(dir, id).delete() } }
    fun clear() { pictures.clear(); disk.execute { dir.listFiles()?.forEach { it.delete() } } }
}
