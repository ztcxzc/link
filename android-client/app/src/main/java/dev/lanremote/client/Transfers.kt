// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.app.Application
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import kotlin.concurrent.thread

data class Transfer(val id: Long, val outgoing: Boolean, val state: Int, val size: Long, val done: Long, val speed: Long, val name: String, val problem: String) {
    val over get() = state >= 4
}

/** Files travel over their own connection, so that they cannot hold up the picture. */
object Transfers : FileEvents, SessionEvents {
    const val WAITING = 0; const val ACTIVE = 1; const val PAUSED = 2; const val CHECKING = 3; const val VERIFIED = 4; const val FAILED = 5; const val CANCELLED = 6
    lateinit var folder: File
        private set
    private lateinit var app: Application
    private val main = Handler(Looper.getMainLooper())
    private var handle = 0L
    private var target: Target? = null
    private var live = false
    private var runner: Thread? = null
    var list by mutableStateOf(listOf<Transfer>()); private set
    var connected by mutableStateOf(false); private set
    /** Counts finished arrivals, so that the file list knows when to look again. */
    var arrivals by mutableStateOf(0); private set
    private var scheduled = false
    /** When each finished transfer was first seen finished. */
    val finished = HashMap<Long, Long>()

    fun init(a: Application) {
        app = a
        // Before Android 11 the shared folder needs a permission; without it the app's own one is used until the next start.
        val shared = Build.VERSION.SDK_INT >= 30 || a.checkSelfPermission(android.Manifest.permission.WRITE_EXTERNAL_STORAGE) == android.content.pm.PackageManager.PERMISSION_GRANTED
        folder = File(if (shared) Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOCUMENTS) else a.getExternalFilesDir(null) ?: a.filesDir, "LAN Remote")
        folder.mkdirs()
        handle = Native.filesNew(folder.path, this)
    }

    fun sessionStarted(t: Target) { target = t; live = true; run() }
    fun sessionEnded() { live = false }

    /** Keeps the connection up during a session, and after it until everything has been sent. */
    private fun run() {
        if (runner?.isAlive == true) return
        runner = thread(name = "files") {
            while (live || Native.filesPending(handle)) {
                val t = target ?: break
                val c = Native.connect(t.address, t.port, Store.identity, Remote.deviceName, Build.MODEL, t.key, 1, this)
                if (c > 0) {
                    if (!Native.paired(c)) { Native.discard(c); break }
                    main.post { connected = true }
                    Native.filesRun(handle, c)
                    main.post { connected = false }
                }
                Thread.sleep(1000)
            }
        }
    }

    fun send(uris: List<Uri>, to: Target) {
        target = to
        thread {
            for (u in uris) runCatching {
                val (name, size) = app.contentResolver.query(u, null, null, null, null)!!.use {
                    it.moveToFirst()
                    it.getString(it.getColumnIndexOrThrow(OpenableColumns.DISPLAY_NAME)) to it.getLong(it.getColumnIndexOrThrow(OpenableColumns.SIZE))
                }
                val fd = app.contentResolver.openFileDescriptor(u, "r")!!
                Native.filesSend(handle, name, if (size > 0) size else fd.statSize, fd.detachFd())
            }.onFailure { main.post { Remote.say("That file cannot be read") } }
            main.post { began() }
        }
    }
    /** A file, or a folder with everything in it. */
    fun send(f: File, to: Target) {
        target = to
        thread {
            val ok = Native.filesSendPath(handle, f.path)
            main.post { if (ok) began() else Remote.say("${f.name} cannot be read") }
        }
    }
    private fun began() {
        run()
        onFiles()
        runCatching { app.startForegroundService(Intent(app, TransferService::class.java)) }
    }

    private fun control(id: Long, what: Int) = Native.filesControl(handle, id, what).also { onFiles() }
    fun pause(id: Long) = control(id, 0)
    fun resume(id: Long) { control(id, 1); run() }
    fun cancel(id: Long) = control(id, 2)
    fun clear() = control(0, 3)

    override fun onFiles() {
        main.post {
            if (scheduled) return@post
            scheduled = true
            main.postDelayed({ scheduled = false; refresh() }, 200)
        }
    }
    private fun refresh() {
        val before = list.count { it.state == VERIFIED && !it.outgoing }
        list = Native.filesList(handle).lines().filter { it.isNotEmpty() }.map {
            val p = it.split("\t")
            Transfer(p[0].toLong(), p[1] == "1", p[2].toInt(), p[3].toLong(), p[4].toLong(), p[5].toLong(), p[6], p.getOrElse(7) { "" })
        }
        val now = System.currentTimeMillis()
        list.forEach { if (it.over) finished.getOrPut(it.id) { now } }
        if (list.count { it.state == VERIFIED && !it.outgoing } != before) arrivals++
        TransferService.update(app)
    }
    val active get() = list.filter { it.state == ACTIVE || it.state == CHECKING || it.state == WAITING }

    override fun onAsking() {}
    override fun onStream(codec: Int, width: Int, height: Int, screenWidth: Int, screenHeight: Int, fps: Int, attention: Boolean, gaming: Boolean) {}
    override fun onPointer(x: Int, y: Int, visible: Boolean, shape: Int, held: Boolean) {}
    override fun onPlaying(name: String?) {}
    override fun onCursorShape(id: Int, width: Int, height: Int, hotX: Int, hotY: Int, rgba: ByteArray) {}
    override fun onClipboard(text: String) {}
    override fun onClosed(reason: Int) {}
    override fun onRunTest() {}
}

/** Lets transfers finish while another app is in front. */
class TransferService : Service() {
    override fun onBind(i: Intent?): IBinder? = null
    override fun onStartCommand(i: Intent?, flags: Int, id: Int): Int {
        running = true
        getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel(CHANNEL, "File transfers", NotificationManager.IMPORTANCE_LOW))
        startForeground(1, note(this))
        update(this)
        return START_NOT_STICKY
    }
    override fun onDestroy() { running = false }
    override fun onTimeout(startId: Int, type: Int) = stopSelf()

    companion object {
        private const val CHANNEL = "transfers"
        private var running = false
        private fun note(c: Context): Notification {
            val a = Transfers.active
            val total = a.sumOf { it.size }.coerceAtLeast(1)
            return Notification.Builder(c, CHANNEL).setSmallIcon(R.drawable.ic_transfer).setOngoing(true)
                .setContentTitle(if (a.size == 1) a[0].name else "${a.size} files")
                .setProgress(1000, (a.sumOf { it.done } * 1000 / total).toInt(), false)
                .setContentIntent(android.app.PendingIntent.getActivity(c, 0, Intent(c, MainActivity::class.java), android.app.PendingIntent.FLAG_IMMUTABLE)).build()
        }
        fun update(c: Context) {
            if (!running) return
            if (Transfers.active.isEmpty()) c.stopService(Intent(c, TransferService::class.java))
            else c.getSystemService(NotificationManager::class.java).notify(1, note(c))
        }
    }
}
