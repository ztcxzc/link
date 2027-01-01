// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** A PC this device has been paired with. */
data class SavedHost(
    val key: String, val id: String, val name: String, val address: String, val port: Int,
    val wireless: Boolean = false, val linkMbps: Int = 0, val folder: String = "",
) {
    val keyBytes: ByteArray get() = Base64.decode(key, Base64.NO_WRAP)
    val fingerprint: String get() = Native.fingerprint(keyBytes)
}

data class PastSession(val start: Long, val host: String, val id: String, val seconds: Int, val rtt: Float, val loss: Float, val mbps: Float)

/** One second of a session, for the charts. */
class Sample(val time: Long, val frameTime: Float, val total: Float, val encode: Float, val network: Float, val mbps: Float, val loss: Float, val thermal: Int)

enum class Touch(val label: String, val text: String) {
    Direct("Touch", "Your finger acts exactly where it lands."), Trackpad("Trackpad", "The whole screen moves the pointer."), Pointer("Pointer", "The pointer follows your finger. Tap to click.")
}
enum class Scale(val label: String, val text: String) {
    Fit("Fit", "The whole desktop on the screen."), Full("Actual size", "One dot on the PC is one dot here."), Custom("Free", "Pinch to zoom, then drag to look around.")
}
enum class Profile(val label: String, val text: String, val preset: Int, val mbps: Int) {
    Fast("Fast", "Smooth motion when your Wi-Fi is busy.", 0, 50), Balanced("Balanced", "Crisp text and steady motion for everyday use.", 1, 80), Sharp("Sharp", "Full clarity for reading and fine detail.", 2, 120)
}

/** When a game gets Gaming Mode. The order is that of the protocol. */
enum class Gaming(val label: String, val text: String) {
    Automatic("Automatic", "Starts with a game and ends with it."), Always("Always", "For every program, also the desktop."), Never("Off", "Games look like everything else.")
}

object Store {
    private lateinit var files: File
    private lateinit var prefs: android.content.SharedPreferences
    lateinit var identity: ByteArray
        private set
    val publicKey: ByteArray get() = identity.copyOf(32)
    val hosts = mutableStateListOf<SavedHost>()
    val history = mutableStateListOf<PastSession>()

    // Settings, each saved as soon as it changes.
    var touch by mutableStateOf(Touch.Direct); private set
    var speed by mutableStateOf(1f); private set
    var naturalScroll by mutableStateOf(true); private set
    var scale by mutableStateOf(Scale.Fit); private set
    var rotate by mutableStateOf(false); private set
    var keepOn by mutableStateOf(true); private set
    var immersive by mutableStateOf(true); private set
    var overlay by mutableStateOf(false); private set
    var preset by mutableStateOf(1); private set
    var fullResolution by mutableStateOf(true); private set
    var fps by mutableStateOf(120); private set
    /** Android keeps this app at 60 Hz although its screen can do more. */
    var held by mutableStateOf(false); private set
    /** This device once could not keep up with more than its decoder promises. */
    var modest by mutableStateOf(false); private set
    var h264 by mutableStateOf(false); private set
    var mbps by mutableStateOf(80); private set
    var coolDown by mutableStateOf(true); private set
    var lock by mutableStateOf(false); private set
    var clipboard by mutableStateOf(true); private set
    /** Open the desktop by itself when the app is opened and the PC is there. */
    var auto by mutableStateOf(true); private set
    /** Ask GitHub for newer versions. */
    var updates by mutableStateOf(true); private set
    /** Keep the last picture of the desktop for the first page. */
    var picture by mutableStateOf(true); private set

    // Gaming Mode. None of this touches the choices above.
    var gaming by mutableStateOf(Gaming.Automatic); private set
    /** 0 HEVC, 1 H.264, 2 AV1, or -1: the one that proves quicker. */
    var gameCodec by mutableStateOf(-1); private set
    /** The longer side of the largest picture. */
    var gameSize by mutableStateOf(2560); private set
    var gameFps by mutableStateOf(120); private set
    var gameMbps by mutableStateOf(150); private set
    var gamePreset by mutableStateOf(1); private set
    /** Milliseconds a picture may wait for the decoder before newer ones are dropped. */
    var gameWait by mutableStateOf(16); private set
    /** Microseconds and pictures per second of each decoder, and the Android they were measured with. */
    var trials = listOf<Int>(); private set
    var trialsFor = ""; private set

    /** Share USB devices that were shared before as soon as they are plugged in. Vendor and product of each. */
    var usbAuto by mutableStateOf(false); private set
    var usbKnown = setOf<String>(); private set
    fun usbAuto(v: Boolean) { usbAuto = v; prefs.edit().putBoolean("usbAuto", v).apply() }
    fun usbKnow(kin: String) { if (kin !in usbKnown) { usbKnown = usbKnown + kin; prefs.edit().putStringSet("usbKnown", usbKnown).apply() } }

    /** Whether the user has met the controls on the desktop. */
    var shown by mutableStateOf(false); private set

    /** The profile the current choices amount to, or null when they were mixed by hand. */
    val profile: Profile? get() = Profile.entries.find { it.preset == preset && it.mbps == mbps }

    /** The text last exchanged with the PC, only as a fingerprint, and when this device got it. */
    var clipTime = 0L; private set
    private var clipHash = ""
    private fun hash(t: String) = Base64.encodeToString(java.security.MessageDigest.getInstance("SHA-256").digest(t.toByteArray()), Base64.NO_WRAP)
    fun knows(text: String) = hash(text) == clipHash
    fun clip(text: String, time: Long) { clipHash = hash(text); clipTime = time; prefs.edit().putString("clipHash", clipHash).putLong("clipTime", time).apply() }

    fun set(change: Store.() -> Unit) { change(); save() }
    fun touch(v: Touch) = set { touch = v }
    fun speed(v: Float) = set { speed = v }
    fun naturalScroll(v: Boolean) = set { naturalScroll = v }
    fun scale(v: Scale) = set { scale = v }
    fun rotate(v: Boolean) = set { rotate = v }
    fun keepOn(v: Boolean) = set { keepOn = v }
    fun immersive(v: Boolean) = set { immersive = v }
    fun overlay(v: Boolean) = set { overlay = v }
    fun profile(p: Profile) = set { preset = p.preset; mbps = p.mbps }
    fun fullResolution(v: Boolean) = set { fullResolution = v; modest = false }
    fun fps(v: Int) = set { fps = v; modest = false }
    fun held(v: Boolean) = set { held = v }
    fun modest(v: Boolean) = set { modest = v }
    fun h264(v: Boolean) = set { h264 = v }
    fun mbps(v: Int) = set { mbps = v }
    fun coolDown(v: Boolean) = set { coolDown = v }
    fun lock(v: Boolean) = set { lock = v }
    fun clipboard(v: Boolean) = set { clipboard = v }
    fun gaming(v: Gaming) = set { gaming = v }
    fun gameCodec(v: Int) = set { gameCodec = v }
    fun gameSize(v: Int) = set { gameSize = v }
    fun gameFps(v: Int) = set { gameFps = v }
    fun gameMbps(v: Int) = set { gameMbps = v }
    fun gamePreset(v: Int) = set { gamePreset = v }
    fun gameWait(v: Int) = set { gameWait = v }
    fun trials(android: String, v: List<Int>) = set { trials = v; trialsFor = android }
    fun shown() = set { shown = true }
    fun auto(v: Boolean) = set { auto = v }
    fun updates(v: Boolean) = set { updates = v }
    fun picture(v: Boolean) { set { picture = v }; if (!v) LastPicture.clear() }

    fun open(c: Context) {
        files = c.filesDir
        prefs = c.getSharedPreferences("settings", Context.MODE_PRIVATE)
        identity = loadIdentity()
        with(prefs) {
            touch = Touch.entries.getOrElse(getInt("touch", 0)) { Touch.Direct }
            speed = getFloat("speed", 1f)
            naturalScroll = getBoolean("naturalScroll", true)
            scale = Scale.entries.getOrElse(getInt("scale", 0)) { Scale.Fit }
            rotate = getBoolean("rotate", false)
            keepOn = getBoolean("keepOn", true)
            immersive = getBoolean("immersive", true)
            overlay = getBoolean("overlay", false)
            preset = getInt("preset", 1)
            fullResolution = getBoolean("fullResolution", true)
            fps = getInt("rate", 120) // "fps" was always 60 before the 120 Hz screen was used
            held = getBoolean("held", false); modest = getBoolean("modest", false)
            h264 = getBoolean("h264", false)
            mbps = getInt("budget", 80) // "mbps" was chosen for 60 pictures per second
            coolDown = getBoolean("coolDown", true)
            lock = getBoolean("lock", false)
            clipboard = getBoolean("clipboard", true)
            auto = getBoolean("auto", true)
            updates = getBoolean("updates", true)
            picture = getBoolean("picture", true)
            shown = getBoolean("shown", false)
            gaming = Gaming.entries.getOrElse(getInt("gaming", 0)) { Gaming.Automatic }
            gameCodec = getInt("gameCodec", -1); gameSize = getInt("gameSize", 2560); gameFps = getInt("gameFps", 120)
            gameMbps = getInt("gameMbps", 150); gamePreset = getInt("gamePreset", 1); gameWait = getInt("gameWait", 16)
            trials = getString("trials", null)?.split(",")?.mapNotNull { it.toIntOrNull() } ?: emptyList(); trialsFor = getString("trialsFor", null) ?: ""
            usbAuto = getBoolean("usbAuto", false); usbKnown = getStringSet("usbKnown", null)?.toSet() ?: emptySet()
            clipTime = getLong("clipTime", 0)
            clipHash = getString("clipHash", null) ?: ""
        }
        read("hosts.json").forEachObject {
            hosts += SavedHost(it.getString("key"), it.getString("id"), it.getString("name"), it.getString("address"), it.getInt("port"), it.optBoolean("wireless"), it.optInt("linkMbps"), it.optString("folder"))
        }
        read("history.json").forEachObject {
            history += PastSession(it.getLong("start"), it.getString("host"), it.optString("id"), it.getInt("seconds"), it.getDouble("rtt").toFloat(), it.getDouble("loss").toFloat(), it.getDouble("mbps").toFloat())
        }
    }

    private fun save() = prefs.edit().apply {
        putInt("touch", touch.ordinal); putFloat("speed", speed); putBoolean("naturalScroll", naturalScroll)
        putInt("scale", scale.ordinal); putBoolean("rotate", rotate); putBoolean("keepOn", keepOn)
        putBoolean("immersive", immersive); putBoolean("overlay", overlay); putInt("preset", preset)
        putBoolean("fullResolution", fullResolution); putInt("rate", fps); putBoolean("held", held); putBoolean("modest", modest); putBoolean("h264", h264); putInt("budget", mbps)
        putBoolean("coolDown", coolDown); putBoolean("lock", lock); putBoolean("clipboard", clipboard)
        putBoolean("auto", auto); putBoolean("updates", updates); putBoolean("picture", picture); putBoolean("shown", shown)
        putInt("gaming", gaming.ordinal); putInt("gameCodec", gameCodec); putInt("gameSize", gameSize); putInt("gameFps", gameFps)
        putInt("gameMbps", gameMbps); putInt("gamePreset", gamePreset); putInt("gameWait", gameWait); putString("trials", trials.joinToString(",")); putString("trialsFor", trialsFor)
    }.apply()

    fun remember(h: SavedHost) {
        val i = hosts.indexOfFirst { it.key == h.key }
        if (i < 0) hosts += h else if (hosts[i] != h) hosts[i] = h else return
        saveHosts()
    }
    /** The PCs, the one used last first. */
    val recent: List<SavedHost> get() = hosts.sortedBy { h -> history.indexOfFirst { it.id == h.id }.let { if (it < 0) Int.MAX_VALUE else it } }

    fun forget(h: SavedHost) {
        LastPicture.forget(h.id)
        hosts.removeAll { it.key == h.key }
        saveHosts()
    }
    private fun saveHosts() = write("hosts.json", hosts.map {
        JSONObject().put("key", it.key).put("id", it.id).put("name", it.name).put("address", it.address).put("port", it.port).put("wireless", it.wireless).put("linkMbps", it.linkMbps).put("folder", it.folder)
    })

    fun addHistory(p: PastSession, samples: List<Sample>) {
        if (history.firstOrNull()?.start == p.start) history[0] = p else history.add(0, p)
        while (history.size > 100) history.removeAt(history.lastIndex)
        write("history.json", history.map {
            JSONObject().put("start", it.start).put("host", it.host).put("id", it.id).put("seconds", it.seconds).put("rtt", it.rtt.toDouble()).put("loss", it.loss.toDouble()).put("mbps", it.mbps.toDouble())
        })
        write("samples.json", samples.map {
            JSONArray(listOf(it.time, it.frameTime.toDouble(), it.total.toDouble(), it.encode.toDouble(), it.network.toDouble(), it.mbps.toDouble(), it.loss.toDouble(), it.thermal))
        })
    }
    fun samples(): List<Sample> = read("samples.json").let { a ->
        List(a.length()) { a.getJSONArray(it) }.map { s ->
            fun f(i: Int) = s.getDouble(i).toFloat()
            Sample(s.getLong(0), f(1), f(2), f(3), f(4), f(5), f(6), s.getInt(7))
        }
    }

    private fun read(name: String): JSONArray = runCatching { JSONArray(File(files, name).readText()) }.getOrDefault(JSONArray())
    private inline fun JSONArray.forEachObject(f: (JSONObject) -> Unit) { for (i in 0 until length()) runCatching { f(getJSONObject(i)) } }
    /** Through a second file, so that a crash cannot leave half a file behind. */
    private fun write(name: String, list: List<Any>) {
        val tmp = File(files, "$name.tmp")
        tmp.writeText(JSONArray(list).toString())
        tmp.renameTo(File(files, name))
    }

    // The private key is stored encrypted; the key for that never leaves Android's keystore.
    private fun master(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey("identity", null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(KeyGenParameterSpec.Builder("identity", KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
            generateKey()
        }
    }
    private fun loadIdentity(): ByteArray {
        val f = File(files, "identity.bin")
        val aes = Cipher.getInstance("AES/GCM/NoPadding")
        if (f.exists()) runCatching {
            val b = f.readBytes()
            aes.init(Cipher.DECRYPT_MODE, master(), GCMParameterSpec(128, b, 0, 12))
            return aes.doFinal(b, 12, b.size - 12).also { check(it.size == 64) }
        }
        val id = Native.newIdentity()
        aes.init(Cipher.ENCRYPT_MODE, master())
        f.writeBytes(aes.iv + aes.doFinal(id))
        return id
    }
}
