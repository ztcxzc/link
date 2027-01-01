// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

/** Everything about USB devices that the PC may use. Separate from the picture: it works without a session, too. */
@Composable
fun UsbPage() {
    LaunchedEffect(Unit) { Usb.look() }
    var open by remember { mutableStateOf<String?>(null) }
    val one = Usb.items.find { it.device.deviceName == open }
    if (one != null) return UsbDetails(one) { open = null }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Look.margin), horizontalAlignment = Alignment.CenterHorizontally) {
        Column(Modifier.widthIn(max = 880.dp).padding(vertical = if (Look.wide) 40.dp else 16.dp), Arrangement.spacedBy(16.dp)) {
            Txt("USB devices", T.title)
            Txt("What is plugged into this ${Look.device} can work on your PC as if it were plugged in there. While the PC has a device, this ${Look.device} cannot use it.", color = C.muted)
            Spacer(Modifier.height(8.dp))
            if (Usb.items.isEmpty()) Column(Modifier.fillMaxWidth().clip(panel).background(C.raised).padding(32.dp), Arrangement.spacedBy(8.dp)) {
                Txt("Nothing is plugged in", T.panel)
                Txt("Connect a flash drive, a phone or another device with a USB cable or adapter. It appears here by itself.", color = C.muted)
            }
            Usb.items.forEach { Card(it) { open = it.device.deviceName } }
            Spacer(Modifier.height(8.dp))
            Row(Modifier.fillMaxWidth().heightIn(min = 80.dp).press(Role.Switch) { Usb.automatic(!Store.usbAuto) }.padding(vertical = 8.dp), Arrangement.spacedBy(32.dp), Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Txt("Connect known devices by themselves")
                    Txt("Android then asks once for each device whether LAN Remote may open it. Tick \"Always\" there and it will not ask again.", T.small, C.muted)
                }
                Switch(Store.usbAuto)
            }
        }
    }
}

@Composable
private fun shareButton(i: UsbItem): () -> Unit {
    // Android gives cameras only to apps that may use the camera.
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { if (it) Usb.share(i) else i.problem = "Android passes on a camera only if LAN Remote may use the camera." }
    return { if (Usb.needsCamera(i)) { Remote.excursion = true; camera.launch(android.Manifest.permission.CAMERA) } else Usb.share(i) }
}

@Composable
private fun Card(i: UsbItem, onOpen: () -> Unit) = Column(Modifier.fillMaxWidth().clip(panel).background(C.raised).press(onClick = onOpen).padding(24.dp), Arrangement.spacedBy(16.dp)) {
    val share = shareButton(i)
    @Composable fun words() = Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Txt(i.title, T.panel, lines = 2)
        Txt(i.category, T.small, C.muted)
        Dot(when (i.state) { UsbState.Attached -> C.ok; UsbState.Idle -> C.disabled; else -> C.accent }, i.state.text)
    }
    @Composable fun button(m: Modifier) = if (i.state == UsbState.Idle) Btn("Use on the PC", Kind.Primary, m, onClick = share) else Btn(if (i.state == UsbState.Attached) "Disconnect" else "Cancel", Kind.Plain, m) { Usb.stop(i) }
    if (Look.wide) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(24.dp), Alignment.CenterVertically) { Box(Modifier.weight(1f)) { words() }; button(Modifier) }
    else { words(); button(Modifier.fillMaxWidth()) }
    i.problem?.let { Txt(it, T.small, C.bad) }
}

@Composable
private fun UsbDetails(i: UsbItem, onBack: () -> Unit) {
    BackHandler(onBack = onBack)
    val share = shareButton(i)
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Look.margin), horizontalAlignment = Alignment.CenterHorizontally) {
        Column(Modifier.widthIn(max = 880.dp).padding(vertical = if (Look.wide) 32.dp else 8.dp)) {
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) { RoundBtn(Icons.back, "Back", onClick = onBack); Txt(i.title, T.title, lines = 2) }
            Spacer(Modifier.height(24.dp))
            Fact("State", i.state.text, if (i.state == UsbState.Attached) C.ok else C.text)
            i.problem?.let { Fact("Last time", it, C.bad) }
            Fact("Kind", i.category)
            Fact("Maker", i.maker.ifEmpty { "Not named" })
            Fact("Vendor and product", i.numbers)
            Fact("Version of the device", i.device.version)
            i.stats?.takeIf { i.state == UsbState.Attached }?.let { s ->
                Spacer(Modifier.height(24.dp)); Txt("Activity", T.panel)
                Fact("In use for", duration((SystemClock.elapsedRealtime() - i.since) / 1000))
                Fact("To the device", size(s[4])); Fact("From the device", size(s[5]))
                Fact("Requests", "${s[0]}, ${s[3]} open"); Fact("Refused or failed", "${s[1]}"); Fact("Cancelled by the PC", "${s[2]}")
                if (s[6] > 0) Fact("The device answers in", if (s[6] < 1000) "${s[6]} µs" else "%.1f ms".format(s[6] / 1000f))
            }
            Spacer(Modifier.height(24.dp)); Txt("Parts", T.panel)
            parts(i.device).forEach { (a, b) -> Fact(a, b) }
            Spacer(Modifier.height(24.dp))
            if (i.state == UsbState.Idle) Btn("Use on the PC", Kind.Primary, Modifier.fillMaxWidth(), onClick = share) else Btn("Disconnect", Kind.Bad, Modifier.fillMaxWidth()) { Usb.stop(i) }
        }
    }
}
private fun duration(s: Long) = if (s < 60) "$s s" else if (s < 3600) "${s / 60} min" else "${s / 3600} h ${s / 60 % 60} min"
private fun size(n: Long) = when { n < 1000 -> "$n bytes"; n < 1_000_000 -> "%.1f kB".format(n / 1e3); n < 1_000_000_000 -> "%.1f MB".format(n / 1e6); else -> "%.2f GB".format(n / 1e9) }
private fun parts(d: UsbDevice) = (0 until d.interfaceCount).map { d.getInterface(it) }.map { i ->
    val kinds = (0 until i.endpointCount).map { i.getEndpoint(it) }.map { e ->
        "%02X ".format(e.address) + when (e.type) { UsbConstants.USB_ENDPOINT_XFER_BULK -> "bulk"; UsbConstants.USB_ENDPOINT_XFER_INT -> "interrupt"; UsbConstants.USB_ENDPOINT_XFER_ISOC -> "isochronous"; else -> "control" }
    }
    val name = when (i.interfaceClass) { 1 -> "Audio"; 2 -> "Communication"; 3 -> "Input"; 6 -> "Still image"; 7 -> "Printer"; 8 -> "Storage"; 10 -> "Data"; 11 -> "Smart card"; 14 -> "Video"; 0xe0 -> "Wireless"; 0xff -> "Maker's own"; else -> "Class ${i.interfaceClass}" }
    "${i.id}${if (i.alternateSetting > 0) ", setting ${i.alternateSetting}" else ""}: $name" to kinds.joinToString(", ").ifEmpty { "No endpoints" }
}
