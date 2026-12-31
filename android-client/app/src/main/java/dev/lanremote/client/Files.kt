// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.io.File

/** The PC that pages without a session work with. */
fun currentHost(): SavedHost? {
    val t = Remote.target
    return Store.hosts.find { h -> t?.key?.contentEquals(h.keyBytes) == true } ?: Store.recent.find { Discovery.found.containsKey(it.id) } ?: Store.recent.firstOrNull()
}
fun SavedHost.target() = Discovery.found[id].let { Target(name, it?.address ?: address, it?.port ?: port, keyBytes) }

private fun picture(f: File) = if (f.isDirectory) Icons.folder else when (f.extension.lowercase()) {
    "jpg", "jpeg", "png", "gif", "webp", "heic", "bmp", "svg", "icc" -> Icons.image
    "mp4", "mkv", "mov", "avi", "webm", "m4v" -> Icons.film
    "pdf", "txt", "md", "doc", "docx", "odt", "rtf", "xls", "xlsx", "csv", "ppt", "pptx" -> Icons.text
    else -> Icons.file
}

@Composable
fun Files(activity: MainActivity) {
    val host = currentHost()
    var dir by remember { mutableStateOf(Transfers.folder) }
    fun allowed() = if (Build.VERSION.SDK_INT >= 30) Environment.isExternalStorageManager() else activity.checkSelfPermission(android.Manifest.permission.WRITE_EXTERNAL_STORAGE) == android.content.pm.PackageManager.PERMISSION_GRANTED
    var all by remember { mutableStateOf(allowed()) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { all = it }
    // A phone shows one of the two lists at a time.
    var moving by remember { mutableStateOf(Transfers.list.any { !it.over }) }
    var list by remember { mutableStateOf<List<File>?>(null) }
    LaunchedEffect(dir, Transfers.arrivals, all) {
        while (true) {
            all = allowed()
            list = withContext(Dispatchers.IO) { dir.listFiles()?.filter { !it.isHidden }?.sortedWith(compareBy({ !it.isDirectory }, { it.name.lowercase() })) ?: emptyList() }
            delay(3000)
        }
    }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { u -> if (u.isNotEmpty() && host != null) { activity.askForNotifications(); Transfers.send(u, host.target()); moving = true } }
    val root = Environment.getExternalStorageDirectory()

    Column(Modifier.fillMaxSize().padding(horizontal = Look.margin).padding(bottom = if (Look.wide) 32.dp else 12.dp)) {
        if (Look.wide || Look.upright) Txt("Files", T.title, modifier = Modifier.padding(top = if (Look.wide) 8.dp else 16.dp, bottom = 24.dp))
        if (!Look.wide) Choice(listOf(false, true), moving, { if (it) "Sent and received" else "On this ${Look.device}" }, Modifier.fillMaxWidth().padding(bottom = 0.dp)) { moving = it }
        if (!Look.wide) Spacer(Modifier.height(12.dp))
        Row(Modifier.weight(1f), Arrangement.spacedBy(24.dp)) {
            if (Look.wide || !moving) Column(Modifier.weight(1f).fillMaxHeight().clip(panel).background(C.raised).padding(start = if (Look.wide) 32.dp else 16.dp, end = if (Look.wide) 24.dp else 12.dp, top = if (Look.wide) 16.dp else 8.dp)) {
                Row(Modifier.fillMaxWidth().height(56.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                    if (dir != root) RoundBtn(Icons.up, "Folder above", size = 48.dp) { dir = dir.parentFile ?: root }
                    Txt(if (dir == root) "On this ${Look.device}" else dir.name, T.panel, modifier = Modifier.weight(1f), lines = 1)
                    Btn("Choose files", enabled = host != null, height = 48.dp) { Remote.excursion = true; pick.launch(arrayOf("*/*")) }
                }
                val files = list
                if (files != null && files.isEmpty()) Empty(Modifier.weight(1f), "Nothing here yet", "Files from your PC land here. Choose files sends anything from this ${Look.device}.")
                else LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(vertical = 8.dp)) {
                    items(files ?: emptyList(), key = { it.path }) { f ->
                        Row(Modifier.fillMaxWidth().height(72.dp).then(if (f.isDirectory) Modifier.press { dir = f } else Modifier), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                            Icon(picture(f), color = C.muted)
                            Column(Modifier.weight(1f)) {
                                Txt(f.name, lines = 1)
                                Txt(if (f.isDirectory) "Folder" else bytes(f.length()), T.small, C.muted)
                            }
                            RoundBtn(Icons.send, "Send ${f.name}", enabled = host != null) { activity.askForNotifications(); Transfers.send(f, host!!.target()); moving = true }
                        }
                    }
                }
                if (!all) Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                    Txt("Only received files are shown.", T.small, C.muted)
                    Btn("Show everything", Kind.Quiet, height = 48.dp) {
                        Remote.excursion = true
                        if (Build.VERSION.SDK_INT >= 30) runCatching { activity.startActivity(Intent(android.provider.Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:${activity.packageName}"))) }
                        else ask.launch(android.Manifest.permission.WRITE_EXTERNAL_STORAGE)
                    }
                }
            }
            if (Look.wide || moving) Column(Modifier.weight(1f).fillMaxHeight().clip(panel).background(C.raised).padding(start = if (Look.wide) 32.dp else 16.dp, end = if (Look.wide) 24.dp else 12.dp, top = if (Look.wide) 16.dp else 8.dp)) {
                val q = Transfers.list
                Row(Modifier.fillMaxWidth().height(56.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                    Txt("Sending and received", T.panel, lines = 1)
                    if (q.any { it.over }) Btn("Clear", Kind.Quiet, height = 48.dp) { Transfers.clear() }
                }
                if (q.isEmpty()) Empty(Modifier.weight(1f), "No transfers yet", if (host == null) "Pair a PC first, then send files to it." else "What you send lands on your PC in ${host.folder.split("\\").takeLast(2).joinToString(", ").ifEmpty { "the downloads" }}.")
                else {
                    val at = rememberLazyListState()
                    // A new transfer goes on top; the list would otherwise keep showing what it showed before.
                    LaunchedEffect(q.maxOf { it.id }, q.size) { at.scrollToItem(0) }
                    LazyColumn(Modifier.weight(1f), at, contentPadding = PaddingValues(vertical = 8.dp)) { items(q.sortedBy { it.over }, key = { "${it.outgoing}${it.id}" }) { Moving(it) } }
                }
            }
        }
    }
}

@Composable
private fun Moving(t: Transfer) = Row(Modifier.fillMaxWidth().heightIn(min = 72.dp).padding(vertical = 12.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
    Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
        Txt(t.name, lines = 1)
        if (!t.over) Box(Modifier.fillMaxWidth().height(6.dp).clip(CircleShape).background(C.pressed)) {
            Box(Modifier.fillMaxWidth(if (t.size > 0) (t.done.toFloat() / t.size).coerceIn(0f, 1f) else 0f).fillMaxHeight().clip(CircleShape).background(if (t.state == Transfers.PAUSED) C.muted else C.accent))
        }
        when (t.state) {
            Transfers.VERIFIED -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) { Icon(Icons.check, 20.dp, C.ok); Txt(if (t.outgoing) "Arrived safely" else "Received safely", T.small, C.ok) }
            Transfers.FAILED -> Txt(t.problem.ifEmpty { "Did not arrive" }, T.small, C.bad, lines = 2)
            Transfers.CANCELLED -> Txt("Cancelled", T.small, C.muted)
            else -> Txt(progress(t), T.small, C.muted, lines = 1)
        }
    }
    if (!t.over) {
        if (t.state == Transfers.PAUSED) RoundBtn(Icons.play, "Continue") { Transfers.resume(t.id) } else RoundBtn(Icons.pause, "Pause") { Transfers.pause(t.id) }
        RoundBtn(Icons.close, "Cancel") { Transfers.cancel(t.id) }
    }
}
private fun progress(t: Transfer): String {
    val of = "${bytes(t.done).let { d -> if (d.substringAfter(' ') == bytes(t.size).substringAfter(' ')) d.substringBefore(' ') else d }} of ${bytes(t.size)}"
    return when (t.state) {
        Transfers.PAUSED -> "$of, paused"
        Transfers.CHECKING -> "Checking that every byte is right"
        Transfers.ACTIVE -> if (t.speed > 0) "$of, ${length((t.size - t.done) / t.speed)} left" else of
        else -> if (Transfers.connected) "Waiting its turn" else "Waiting for your PC"
    }
}

@Composable
private fun Empty(modifier: Modifier, title: String, text: String) = Column(modifier.fillMaxWidth().padding(24.dp), Arrangement.spacedBy(4.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
    Txt(title, T.nav, align = TextAlign.Center); Txt(text, T.body, C.muted, Modifier.widthIn(max = 360.dp), align = TextAlign.Center)
}
