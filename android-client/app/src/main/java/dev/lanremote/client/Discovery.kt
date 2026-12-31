// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetSocketAddress
import java.net.Socket
import kotlin.concurrent.thread

data class Found(val id: String, val name: String, val address: String, val port: Int, val busy: Boolean, val seen: Long)

/** What Android tells about the current Wi-Fi connection. */
data class Wifi(val subnet: String, val wifi: Boolean, val mhz: Int, val rssi: Int, val mbps: Int, val standard: String) {
    val band get() = when { !wifi -> "Wired"; mhz >= 5925 -> "6 GHz"; mhz >= 4900 -> "5 GHz"; mhz > 0 -> "2.4 GHz"; else -> "Wi-Fi" }
    val channel get() = when { mhz == 2484 -> 14; mhz in 2412..2472 -> (mhz - 2407) / 5; mhz in 5150..5895 -> (mhz - 5000) / 5; mhz >= 5955 -> (mhz - 5950) / 5; else -> 0 }
}

/** Round trip to a PC that is not connected, from opening its port. */
data class Probe(val median: Float, val min: Float, val jitter: Float)

object Discovery {
    const val PORT = 52712
    private const val BEACON = 52714
    private const val TYPE = "_lanremote._tcp"
    private val main = Handler(Looper.getMainLooper())

    val found = mutableStateMapOf<String, Found>()
    var wifi by mutableStateOf<Wifi?>(null)
        private set
    /** Replies received since the search was started. */
    var replies by mutableStateOf(0)
        private set
    var since by mutableStateOf(0L)
        private set
    var running by mutableStateOf(false)
        private set
    /** Called when a network appears, so that a lost session can return at once. */
    var onNetwork: () -> Unit = {}

    private var socket: DatagramSocket? = null
    private var nsd: NsdManager? = null
    private var listener: NsdManager.DiscoveryListener? = null
    private var lock: WifiManager.MulticastLock? = null

    @Suppress("DEPRECATION")
    fun init(c: Context) {
        nsd = c.getSystemService(NsdManager::class.java)
        // Some Wi-Fi chips drop broadcasts without this.
        lock = c.applicationContext.getSystemService(WifiManager::class.java).createMulticastLock("lanremote").apply { setReferenceCounted(false) }
        val cm = c.getSystemService(ConnectivityManager::class.java)
        cm.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            var link: LinkProperties? = null
            var caps: NetworkCapabilities? = null
            override fun onAvailable(network: Network) { main.post { onNetwork() } }
            override fun onLost(network: Network) { link = null; caps = null; main.post { wifi = null; found.clear() } }
            override fun onLinkPropertiesChanged(network: Network, l: LinkProperties) { link = l; update() }
            override fun onCapabilitiesChanged(network: Network, n: NetworkCapabilities) { caps = n; update() }
            fun update() {
                val a = link?.linkAddresses?.firstOrNull { it.address is Inet4Address } ?: return
                val bits = a.address.address.fold(0) { s, b -> (s shl 8) or (b.toInt() and 255) } and (if (a.prefixLength == 0) 0 else -1 shl (32 - a.prefixLength))
                val net = listOf(24, 16, 8, 0).joinToString(".") { "${bits ushr it and 255}" } + "/${a.prefixLength}"
                // Before Android 12 only the Wi-Fi service knows.
                val w = if (Build.VERSION.SDK_INT >= 31) caps?.transportInfo as? WifiInfo else if (caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true) c.applicationContext.getSystemService(WifiManager::class.java).connectionInfo else null
                val n = Wifi(net, w != null, w?.frequency ?: 0, w?.rssi ?: 0, w?.linkSpeed ?: 0, when (if (Build.VERSION.SDK_INT >= 30) w?.wifiStandard else 0) { 4 -> "Wi-Fi 4"; 5 -> "Wi-Fi 5"; 6 -> "Wi-Fi 6"; 8 -> "Wi-Fi 7"; else -> "—" })
                main.post { wifi = n }
            }
        })
    }

    fun start() {
        if (running) return
        running = true
        restart()
        lock?.acquire()
        thread(name = "beacon", isDaemon = true) { listen() }
        val l = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(t: String) {}
            override fun onDiscoveryStopped(t: String) {}
            override fun onStartDiscoveryFailed(t: String, e: Int) {}
            override fun onStopDiscoveryFailed(t: String, e: Int) {}
            override fun onServiceLost(s: NsdServiceInfo) {}
            override fun onServiceFound(s: NsdServiceInfo) = resolve(s)
        }
        listener = l
        runCatching { nsd?.discoverServices(TYPE, NsdManager.PROTOCOL_DNS_SD, l) }
        main.post(expire)
    }
    fun stop() {
        if (!running) return
        running = false
        socket?.close()
        lock?.release()
        listener?.let { runCatching { nsd?.stopServiceDiscovery(it) } }
        listener = null
        main.removeCallbacks(expire)
    }
    fun restart() {
        found.clear()
        replies = 0
        since = SystemClock.elapsedRealtime()
    }

    private val expire = object : Runnable {
        override fun run() {
            val now = SystemClock.elapsedRealtime()
            found.values.filter { now - it.seen > 12_000 }.forEach { found.remove(it.id) }
            main.postDelayed(this, 2000)
        }
    }

    private fun listen() {
        while (running) {
            try {
                DatagramSocket(null).use { s ->
                    s.reuseAddress = true
                    s.bind(InetSocketAddress(BEACON))
                    socket = s
                    val p = DatagramPacket(ByteArray(512), 512)
                    while (running) {
                        p.length = 512
                        s.receive(p)
                        val t = Native.beacon(p.data, p.length)?.split("|", limit = 4) ?: continue
                        add(Found(t[0], t[3], p.address.hostAddress ?: continue, t[1].toInt(), t[2] == "1", SystemClock.elapsedRealtime()))
                    }
                }
            } catch (_: Exception) {
                if (running) Thread.sleep(1000)
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun resolve(s: NsdServiceInfo) {
        nsd?.resolveService(s, object : NsdManager.ResolveListener {
            override fun onResolveFailed(s: NsdServiceInfo, e: Int) {}
            override fun onServiceResolved(s: NsdServiceInfo) {
                val id = s.attributes["id"]?.decodeToString() ?: return
                val a = (if (Build.VERSION.SDK_INT >= 34) s.hostAddresses else listOfNotNull(s.host)).firstOrNull { it is Inet4Address }?.hostAddress ?: return
                add(Found(id, s.serviceName, a, s.port, found[id]?.busy ?: false, SystemClock.elapsedRealtime()))
            }
        })
    }

    private fun add(f: Found) = main.post {
        replies++
        found[f.id] = f
        // A PC that got a new address from the router stays the same PC.
        Store.hosts.find { it.id == f.id && (it.address != f.address || it.port != f.port || it.name != f.name) }
            ?.let { Store.remember(it.copy(address = f.address, port = f.port, name = f.name)) }
    }

    /** Blocking. Null when nothing answers. */
    fun probe(address: String, port: Int): Probe? {
        val t = List(5) {
            val s = Socket()
            val began = System.nanoTime()
            try {
                s.tcpNoDelay = true
                s.connect(InetSocketAddress(address, port), 1200)
                (System.nanoTime() - began) / 1e6f
            } catch (_: Exception) {
                return null
            } finally {
                s.close()
            }
        }
        return Probe(t.sorted()[2], t.min(), t.zipWithNext { a, b -> kotlin.math.abs(a - b) }.average().toFloat())
    }
}
