// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.app.Application
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInstaller
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import org.json.JSONObject
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlin.concurrent.thread

/**
 * Newer versions, from GitHub. This is the only thing the app uses the internet for, and the question carries nothing
 * about the user or the device. Android itself accepts an update only from whoever signed the installed app.
 */
object Updates {
    class Newer(val version: String, val notes: List<String>, val url: String, val size: Long, val sha256: String)

    private const val LATEST = "https://api.github.com/repos/ztcxzc/link/releases/latest"
    private const val FILE = "LAN-Remote.apk"
    private const val DONE = "dev.lanremote.client.INSTALLED"
    private const val HOUR = 3_600_000L
    private lateinit var app: Application
    private val prefs get() = app.getSharedPreferences("updates", Context.MODE_PRIVATE)
    private val main = Handler(Looper.getMainLooper())

    var newer by mutableStateOf<Newer?>(null); private set
    /** The question is open, or will be as soon as no desktop is in the way. */
    var asking by mutableStateOf(false); private set
    var looking by mutableStateOf(false); private set
    /** What the last look by hand found out. */
    var answer by mutableStateOf<String?>(null); private set
    /** From 0 to 1 while the new version is on its way; 1 while Android installs it. */
    var progress by mutableStateOf<Float?>(null); private set
    var trouble by mutableStateOf<String?>(null); private set
    private var looked = 0L
    @Volatile private var run = 0

    fun init(a: Application) {
        app = a
        newer = prefs.getString("found", null)?.let { runCatching { read(it) }.getOrNull() }
        val filter = IntentFilter(DONE)
        val done = object : BroadcastReceiver() { override fun onReceive(c: Context, i: Intent) = installed(i) }
        if (Build.VERSION.SDK_INT >= 33) a.registerReceiver(done, filter, Context.RECEIVER_NOT_EXPORTED) else @Suppress("UnspecifiedRegisterReceiverFlag") a.registerReceiver(done, filter)
    }

    /** The app came to the front. */
    fun entered() {
        main.removeCallbacks(hourly)
        if (!Store.updates) return
        offer()
        if (looked == 0L || SystemClock.elapsedRealtime() - looked > HOUR / 6) look(false)
        main.postDelayed(hourly, HOUR)
    }
    fun left() = main.removeCallbacks(hourly)
    private val hourly = object : Runnable { override fun run() { look(false); main.postDelayed(this, HOUR) } }

    /** [ask] is a wish of the user, who then hears what came out in any case. */
    fun look(ask: Boolean) {
        if (looking || progress != null) return
        looking = true
        answer = null
        thread(name = "updates") {
            val r = runCatching {
                val c = open(LATEST)
                try { c.inputStream.use { it.readBytes().decodeToString() } } finally { c.disconnect() }
            }.mapCatching { it to read(it) }
            main.post {
                looking = false
                r.onSuccess { (text, n) ->
                    looked = SystemClock.elapsedRealtime()
                    val news = n != null && n.version != newer?.version
                    newer = n
                    prefs.edit().apply { if (n != null) putString("found", text) else remove("found"); if (ask) remove("later") }.apply()
                    if (n != null) offer()
                    if (ask && n == null) answer = "This is the newest version."
                    if (news && asking && Remote.phase != Phase.Idle) Remote.say("Version ${n!!.version} is ready. It waits until you leave the desktop.")
                }.onFailure { if (ask) answer = "GitHub cannot be reached right now." }
            }
        }
    }
    private fun offer() {
        val n = newer ?: return
        val later = prefs.getString("later", null)
        asking = later != n.version || System.currentTimeMillis() - prefs.getLong("since", 0) !in 0..24 * HOUR
    }
    /** From a button: the question again, whatever was said to it before. */
    fun ask() { asking = newer != null }
    fun later() {
        run++
        asking = false
        trouble = null
        progress = null
        newer?.let { prefs.edit().putString("later", it.version).putLong("since", System.currentTimeMillis()).apply() }
    }

    private fun open(url: String) = (URL(url).openConnection() as HttpURLConnection).apply {
        connectTimeout = 10_000
        readTimeout = 20_000
        setRequestProperty("User-Agent", "LAN-Remote")
        if (responseCode != 200) throw IOException("The server answered $responseCode")
    }
    private fun read(json: String): Newer? {
        val o = JSONObject(json)
        val version = o.getString("tag_name").removePrefix("v")
        if (!newer(version, BuildConfig.VERSION_NAME)) return null
        val files = o.getJSONArray("assets")
        val f = (0 until files.length()).map(files::getJSONObject).firstOrNull { it.getString("name") == FILE } ?: return null
        val notes = o.optString("body").lines().map { it.trim() }.filter { it.startsWith("- ") }.map { it.drop(2).replace("**", "").replace("`", "") }.take(3)
        return Newer(version, notes, f.getString("browser_download_url"), f.getLong("size"), f.optString("digest").removePrefix("sha256:"))
    }
    fun newer(a: String, b: String): Boolean {
        fun n(v: String) = v.split(".").map { it.toIntOrNull() ?: return null }.takeIf { it.size == 3 }
        val (x, y) = (n(a) ?: return false) to (n(b) ?: return false)
        return x.zip(y).firstOrNull { (p, q) -> p != q }?.let { (p, q) -> p > q } ?: false
    }

    fun install() {
        val n = newer ?: return
        val mine = ++run
        Remote.disconnect()
        trouble = null
        progress = 0f
        thread(name = "update") {
            val installer = app.packageManager.packageInstaller
            var id = -1
            val r = runCatching {
                // What an earlier try has left behind takes up space.
                installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } }
                id = installer.createSession(PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
                    setAppPackageName(app.packageName)
                    if (n.size > 0) setSize(n.size)
                    // From the second time on Android does not have to ask any more.
                    if (Build.VERSION.SDK_INT >= 31) setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
                })
                installer.openSession(id).use { s ->
                    val hash = MessageDigest.getInstance("SHA-256")
                    val c = open(n.url)
                    try {
                        s.openWrite("app", 0, n.size.takeIf { it > 0 } ?: -1).use { to ->
                            val b = ByteArray(128 shl 10)
                            var done = 0L
                            c.inputStream.use { from ->
                                while (true) {
                                    val l = from.read(b)
                                    if (l < 0) break
                                    if (run != mine) throw InterruptedException()
                                    to.write(b, 0, l)
                                    hash.update(b, 0, l)
                                    done += l
                                    val p = (done.toFloat() / n.size.coerceAtLeast(1)).coerceAtMost(.99f)
                                    if (p - (progress ?: 0f) > .01f) main.post { if (run == mine) progress = p }
                                }
                            }
                            s.fsync(to)
                        }
                    } finally { c.disconnect() }
                    if (n.sha256.length == 64 && hash.digest().joinToString("") { "%02x".format(it) } != n.sha256) throw IOException("The download was damaged on the way")
                    main.post { if (run == mine) progress = 1f }
                    val i = Intent(DONE).setPackage(app.packageName)
                    s.commit(PendingIntent.getBroadcast(app, id, i, PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0).intentSender)
                }
            }
            r.onFailure { e ->
                runCatching { if (id >= 0) installer.abandonSession(id) }
                main.post { if (run == mine) failed(if (e is IOException) "The download did not work. Check the internet connection and try again." else "Android did not accept it: ${e.message}") }
            }
        }
    }
    private fun failed(t: String) { progress = null; trouble = t }

    /** Android's answers. After a success this process has been replaced and hears nothing. */
    private fun installed(i: Intent) {
        when (val s = i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val ask = if (Build.VERSION.SDK_INT >= 33) i.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java) else @Suppress("DEPRECATION") i.getParcelableExtra(Intent.EXTRA_INTENT)
                Remote.excursion = true
                if (ask == null || runCatching { app.startActivity(ask.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isFailure) failed("Android could not show its question. Open the app and try again.")
            }
            PackageInstaller.STATUS_SUCCESS -> { progress = null; asking = false }
            PackageInstaller.STATUS_FAILURE_ABORTED -> failed("Nothing was changed.")
            PackageInstaller.STATUS_FAILURE_STORAGE -> failed("There is not enough free space.")
            else -> failed("Android did not install it: ${i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) ?: "error $s"}")
        }
    }
}

/** Rises from the lower edge of a phone, and stands in the middle of a tablet. */
@Composable
fun UpdateSheet(open: Boolean) = Box(Modifier.fillMaxSize()) {
    AnimatedVisibility(open, enter = fadeIn(tween(200)), exit = fadeOut(tween(200))) {
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = .6f)).press { if (Updates.progress == null) Updates.later() })
    }
    AnimatedVisibility(
        open, Modifier.align(if (Look.wide) Alignment.Center else Alignment.BottomCenter),
        enter = if (Look.wide) fadeIn(tween(200)) else slideInVertically(tween(250, easing = slide)) { it }, exit = if (Look.wide) fadeOut(tween(200)) else slideOutVertically(tween(200, easing = slide)) { it },
    ) {
        val n = Updates.newer
        val p = Updates.progress
        val shape = if (Look.wide) panel else RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp)
        Column(
            Modifier.widthIn(max = 480.dp).fillMaxWidth().clip(shape).background(C.raised).press { }
                .then(if (Look.wide) Modifier.padding(32.dp) else Modifier.navigationBarsPadding().padding(horizontal = 20.dp).padding(top = 24.dp, bottom = 32.dp)),
        ) {
            Txt(if (Updates.trouble != null) "The update did not work" else if (p != null) "Updating to ${n?.version}" else "Version ${n?.version} is ready", T.panel)
            Spacer(Modifier.height(12.dp))
            if (p != null) {
                val at by animateFloatAsState(p, tween(200, easing = slide), label = "")
                Box(Modifier.padding(vertical = 10.dp).fillMaxWidth().height(3.dp).clip(RoundedCornerShape(2.dp)).background(C.pressed)) { Box(Modifier.fillMaxHeight().fillMaxWidth(at).background(C.accent)) }
                Txt(if (p < 1f) "Downloading" else "Android installs it now and closes the app. Open it again afterwards.", T.body, C.muted)
                if (p >= 1f) Btn("Close", Kind.Quiet, Modifier.fillMaxWidth().padding(top = 8.dp)) { Updates.later() }
            } else {
                Updates.trouble?.let { Txt(it, T.body, C.muted) } ?: n?.notes?.forEach { Txt(it, T.body, C.muted) }
                Btn(if (Updates.trouble != null) "Try again" else "Update now", Kind.Primary, Modifier.fillMaxWidth().padding(top = 24.dp)) { Updates.install() }
                Btn("Later", Kind.Quiet, Modifier.fillMaxWidth().padding(top = 8.dp)) { Updates.later() }
            }
        }
    }
}
