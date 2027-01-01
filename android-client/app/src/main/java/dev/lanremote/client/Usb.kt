// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.app.Application
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.concurrent.thread

enum class UsbState(val text: String) {
    Idle("Not shared"), Permission("Waiting for Android's permission"), Connecting("Connecting to the PC"), Asking("Waiting for a yes on the PC"), Attached("In use by the PC"), Waiting("The PC is out of reach. Trying again")
}

/** A device that is plugged into this one. Android forgets the object when it is unplugged. */
class UsbItem(val device: UsbDevice) {
    val name = device.productName?.trim()?.ifEmpty { null } ?: category(device)
    val maker = device.manufacturerName?.trim() ?: ""
    val title = if (maker.isEmpty() || name.startsWith(maker, true)) name else "$maker $name"
    val numbers = "%04X:%04X".format(device.vendorId, device.productId)
    val category get() = category(device)
    /** As long as the same thing is plugged in, also after it has changed its mode. */
    val kin = "${device.vendorId}:${device.productId}"
    var state by mutableStateOf(UsbState.Idle)
    var problem by mutableStateOf<String?>(null)
    /** See [Native.usbStats]. */
    var stats by mutableStateOf<LongArray?>(null)
    var since = 0L
    var handle = 0L
    @Volatile var wanted = false

    companion object {
        fun classes(d: UsbDevice) = (0 until d.interfaceCount).map { d.getInterface(it).interfaceClass }.toSet() + d.deviceClass
        fun category(d: UsbDevice): String {
            val c = classes(d)
            return when {
                d.vendorId == 0x05ac && (6 in c || 0xff in c) -> "iPhone or iPad"
                UsbConstants.USB_CLASS_VIDEO in c -> "Camera"
                8 in c -> "Storage"; 7 in c -> "Printer"; 6 in c -> "Camera or phone"; 1 in c -> "Sound"; 2 in c || 10 in c -> "Serial or network"
                11 in c -> "Smart card"; 3 in c -> "Keyboard, mouse or other input"; 0xe0 in c -> "Wireless"; else -> "USB device"
            }
        }
    }
}

/** Lends USB devices of this tablet or phone to the PC, each over a connection of its own. */
object Usb {
    private const val GRANTED = "dev.lanremote.client.USB_GRANTED"
    /** A device that changes its mode is gone for a moment and comes back; an iPhone does this when Windows greets it. */
    private const val RETURNS_MS = 30_000L
    private lateinit var app: Application
    private lateinit var usb: UsbManager
    private val main = Handler(Looper.getMainLooper())
    val items = mutableStateListOf<UsbItem>()
    /** Whether anything can be plugged in at all. */
    var possible by mutableStateOf(false); private set
    private val returning = HashMap<String, Long>()

    fun init(a: Application) {
        app = a
        usb = a.getSystemService(UsbManager::class.java) ?: return
        possible = a.packageManager.hasSystemFeature(PackageManager.FEATURE_USB_HOST)
        if (!possible) return
        val f = IntentFilter(UsbManager.ACTION_USB_DEVICE_ATTACHED).apply { addAction(UsbManager.ACTION_USB_DEVICE_DETACHED) }
        val r = object : BroadcastReceiver() { override fun onReceive(c: Context, i: Intent) = heard(i) }
        if (Build.VERSION.SDK_INT >= 33) {
            a.registerReceiver(r, f, Context.RECEIVER_EXPORTED) // these two come from Android itself, and only from there
            a.registerReceiver(r, IntentFilter(GRANTED), Context.RECEIVER_NOT_EXPORTED)
        } else @Suppress("UnspecifiedRegisterReceiverFlag") a.registerReceiver(r, f.apply { addAction(GRANTED) })
        look()
    }

    /** What is plugged in now. Asking Android costs nothing worth mentioning. */
    fun look() {
        if (!possible) return
        val now = runCatching { usb.deviceList }.getOrDefault(hashMapOf())
        items.filter { it.device.deviceName !in now }.forEach { gone(it) }
        for (d in now.values) if (items.none { it.device.deviceName == d.deviceName }) items += UsbItem(d).also { arrived(it) }
    }
    private fun gone(i: UsbItem) {
        if (i.wanted) returning[i.kin] = SystemClock.elapsedRealtime()
        i.wanted = false
        if (i.handle != 0L) Native.usbStop(i.handle)
        items -= i
        UsbService.update(app)
    }
    private fun arrived(i: UsbItem) {
        val now = SystemClock.elapsedRealtime()
        returning.values.removeAll { now - it > RETURNS_MS }
        // A change of mode may change the product's number, but not the maker's.
        val back = returning.keys.find { it == i.kin } ?: returning.keys.find { it.substringBefore(':') == i.kin.substringBefore(':') }
        if (back != null) returning.remove(back)
        if (back != null || Store.usbAuto && i.kin in Store.usbKnown) share(i)
    }
    @Suppress("DEPRECATION")
    private fun heard(i: Intent) {
        look()
        if (i.action != GRANTED) return
        val d = i.getParcelableExtra<UsbDevice>(UsbManager.EXTRA_DEVICE) ?: return
        val item = items.find { it.device.deviceName == d.deviceName }?.takeIf { it.state == UsbState.Permission } ?: return
        if (usb.hasPermission(item.device)) run(item) else { item.state = UsbState.Idle; item.wanted = false; item.problem = "Android did not get a yes. Nothing was shared." }
    }

    val needsCamera: (UsbItem) -> Boolean = { UsbConstants.USB_CLASS_VIDEO in UsbItem.classes(it.device) && app.checkSelfPermission(android.Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED }

    fun share(i: UsbItem) {
        if (i.state != UsbState.Idle) return
        i.problem = null
        i.wanted = true
        if (usb.hasPermission(i.device)) return run(i)
        i.state = UsbState.Permission
        val p = PendingIntent.getBroadcast(app, i.device.deviceId, Intent(GRANTED).setPackage(app.packageName), PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
        runCatching { usb.requestPermission(i.device, p) }.onFailure { i.state = UsbState.Idle; i.wanted = false; i.problem = "Android does not let apps use this device." }
    }
    fun stop(i: UsbItem) {
        i.wanted = false
        if (i.handle != 0L) Native.usbStop(i.handle)
        if (i.state == UsbState.Permission) i.state = UsbState.Idle
    }
    fun stopAll() = items.forEach { stop(it) }

    private fun run(i: UsbItem) {
        val t = (currentHost() ?: Store.hosts.firstOrNull())?.target()
        if (t == null) { i.state = UsbState.Idle; i.wanted = false; i.problem = "Connect to a PC first."; return }
        i.state = UsbState.Connecting
        i.since = 0
        UsbService.start(app)
        thread(name = "usb") {
            var wait = 1000L
            while (i.wanted) {
                val why = once(i, t) { wait = 1000L }
                // Only a lost network is worth another try, and only while the device is still there.
                if (why != BROKEN || !i.wanted) { main.post { ended(i, why) }; return@thread }
                main.post { if (i.wanted) { i.state = UsbState.Waiting; i.since = 0 } }
                Thread.sleep(wait)
                wait = (wait * 2).coerceAtMost(10_000)
            }
            main.post { ended(i, STOPPED) }
        }
        main.post(object : Runnable { override fun run() {
            if (i.state == UsbState.Idle) return
            if (i.handle != 0L) i.stats = Native.usbStats(i.handle)
            main.postDelayed(this, 1000)
        } })
    }
    /** One connection, from opening the device to its end. */
    private fun once(i: UsbItem, t: Target, worked: () -> Unit): Int {
        val file = runCatching { usb.openDevice(i.device) }.getOrNull() ?: return HELD
        try {
            val c = Native.connect(t.address, t.port, Store.identity, Remote.deviceName, Build.MODEL, t.key, 3, Transfers)
            if (c < 0) return if (c == -1L) BROKEN else if (c == -3L) OLD_PC else REFUSED
            if (!Native.paired(c)) { Native.discard(c); return REFUSED }
            val pc = Native.hostInfo(c).split("|", limit = 5).getOrNull(3)?.toIntOrNull() ?: 0
            if (pc < 2) { Native.discard(c); return if (pc == 0) OLD_PC else NO_DRIVER }
            i.handle = Native.usbNew()
            // Between the button and here somebody may have thought better of it.
            if (!i.wanted) { Native.discard(c); return STOPPED }
            val serial = runCatching { i.device.serialNumber }.getOrNull() ?: ""
            return Native.usbLend(i.handle, c, file.fileDescriptor, i.maker, i.device.productName?.trim() ?: "", serial, object : UsbEvents {
                override fun onUsb(state: Int) { worked(); main.post { if (i.wanted) { i.state = if (state == 1) UsbState.Asking else UsbState.Attached; if (state == 2) { i.since = SystemClock.elapsedRealtime(); Store.usbKnow(i.kin) } } } }
            })
        } finally {
            val h = i.handle
            i.handle = 0
            if (h != 0L) Native.usbFree(h)
            file.close()
        }
    }
    private fun ended(i: UsbItem, why: Int) {
        i.wanted = false
        i.state = UsbState.Idle
        i.stats = null
        i.problem = why(why)
        UsbService.update(app)
    }

    private const val NO_DRIVER = 2; private const val BROKEN = 7; private const val STOPPED = 9; private const val HELD = 10; private const val OLD_PC = 20; private const val REFUSED = 21
    /** The first ten are those of the protocol. */
    private fun why(n: Int): String? = when (n) {
        0 -> "The PC does not allow this device."
        1 -> "Nobody answered on the PC."
        NO_DRIVER -> "The PC needs a free USB driver first. LAN Remote on the PC shows how, under USB."
        3 -> "The USB driver on the PC is too old. LAN Remote on the PC shows where the new one is, under USB."
        4 -> "The USB driver on the PC did not take this device."
        5 -> "The PC has as many of your devices as it can take."
        6 -> "This device describes itself in a way that is not safe to pass on."
        BROKEN -> "The connection was lost."
        HELD -> "Android does not give this device away at the moment. Unplug it and plug it in again."
        OLD_PC -> "LAN Remote on the PC is too old for this, or did not answer. Update it first."
        REFUSED -> "The PC did not let this ${Look.device} in."
        else -> null
    }

    /** With this on, Android offers LAN Remote for what is plugged in and then remembers the answer. */
    fun automatic(on: Boolean) {
        Store.usbAuto(on)
        app.packageManager.setComponentEnabledSetting(ComponentName(app, "dev.lanremote.client.UsbArrival"), if (on) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED, PackageManager.DONT_KILL_APP)
    }
}

/** Keeps lent devices connected while another app is in front or the screen is off. */
class UsbService : Service() {
    private var radio: WifiManager.WifiLock? = null
    private var awake: PowerManager.WakeLock? = null
    override fun onBind(i: Intent?): IBinder? = null
    override fun onStartCommand(i: Intent?, flags: Int, id: Int): Int {
        if (i?.action == STOP) Usb.stopAll()
        running = true
        getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel(CHANNEL, "USB devices", NotificationManager.IMPORTANCE_LOW))
        runCatching { startForeground(2, note(this)) }
        if (radio == null) {
            radio = getSystemService(WifiManager::class.java).createWifiLock(if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY else @Suppress("DEPRECATION") WifiManager.WIFI_MODE_FULL_HIGH_PERF, "lanremote:usb").apply { setReferenceCounted(false); acquire() }
            @android.annotation.SuppressLint("WakelockTimeout") // it lasts as long as the PC uses the device, which the notification shows
            awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "lanremote:usb").apply { setReferenceCounted(false); acquire() }
        }
        update(this)
        return START_NOT_STICKY
    }
    override fun onDestroy() { running = false; radio?.release(); awake?.release() }

    companion object {
        private const val CHANNEL = "usb"
        private const val STOP = "stop"
        private var running = false
        fun start(c: Context) { runCatching { c.startForegroundService(Intent(c, UsbService::class.java)) } }
        private fun note(c: Context): Notification {
            val a = Usb.items.filter { it.wanted }
            val stop = PendingIntent.getService(c, 0, Intent(c, UsbService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE)
            return Notification.Builder(c, CHANNEL).setSmallIcon(R.drawable.ic_usb).setOngoing(true)
                .setContentTitle(if (a.size == 1) "${a[0].name} is shared with the PC" else "${a.size} USB devices are shared with the PC")
                .setContentIntent(PendingIntent.getActivity(c, 0, Intent(c, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
                .addAction(Notification.Action.Builder(null, "Disconnect", stop).build()).build()
        }
        fun update(c: Context) {
            if (!running) return
            if (Usb.items.none { it.wanted }) c.stopService(Intent(c, UsbService::class.java))
            else c.getSystemService(NotificationManager::class.java).notify(2, note(c))
        }
    }
}
