// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.client

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class License(val name: String, val license: String, val by: String, val source: String, val text: String) {
    companion object {
        /** Reads assets/licenses.txt, which tools/third-party.py writes; it also explains the form. */
        fun all(context: Context): List<License> {
            val parts = context.assets.open("licenses.txt").bufferedReader().use { it.readText() }.split("=".repeat(100)).drop(1)
            return parts.chunked(2).filter { it.size == 2 }.map { (head, text) ->
                val l = head.trim().lines()
                License(l[0], l[1].removePrefix("License: "), l[2].removePrefix("By: "), l[3].removePrefix("Source: "), text.trim('\r', '\n'))
            }
        }
    }
}

/** Joins the lines of a paragraph that was broken for a fixed width, so that it fits any screen. No word changes. */
private val broken = Regex("(?<=[^\n]{50})[ \t]*\r?\n[ \t]*+(?!Copyright|[-*(•]|\\d+\\.|http)")
private fun flowing(text: String) = text.replace(broken, " ")

/** This app's license, and the work of others in it with theirs. */
@Composable
fun Licenses(back: () -> Unit) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val all by produceState(emptyList<License>()) { value = withContext(Dispatchers.IO) { License.all(context) } }
    var open by remember { mutableStateOf<License?>(null) }
    val place = rememberLazyListState()
    val leave = { if (open != null) open = null else back() }
    BackHandler(onBack = leave)
    val title = open?.name ?: "Open source licenses"
    Column(Modifier.fillMaxSize().padding(horizontal = Look.margin)) {
        if (Look.wide) Row(Modifier.padding(top = 8.dp, bottom = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) { RoundBtn(Icons.back, "Back", onClick = leave); Txt(title, T.title, modifier = Modifier.weight(1f), lines = 1) }
        else Row(Modifier.padding(bottom = 16.dp), verticalAlignment = Alignment.Bottom) { Arrow(leave); Box(Modifier.height(48.dp).offset(x = (-4).dp), Alignment.CenterStart) { Txt(title, T.title, lines = 1) } }
        val end = PaddingValues(bottom = Look.margin)
        val l = open
        if (l == null) LazyColumn(Modifier.fillMaxSize(), place, end) {
            item { Txt("LAN Remote is free software: you may use, change and pass it on under the GNU General Public License, version 3. It contains the work of others, each under its own license. Tap one to read it.", T.body, C.muted, Modifier.widthIn(max = 840.dp).padding(bottom = 16.dp)) }
            items(all) { e ->
                Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).press { open = e }.padding(vertical = 8.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) { Txt(e.name); Txt(e.license, T.small, C.muted) }
                    Icon(Icons.next, color = C.muted)
                }
            }
        } else {
            // Long texts are drawn in pieces, only as far as they can be seen.
            val pieces = remember(l) { l.text.split(Regex("\r?\n[ \t]*\r?\n")).map(::flowing) }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = end) {
                item { Column(Modifier.padding(bottom = 16.dp)) { Fact("License", l.license); Fact("By", l.by); Fact("Source", l.source) } }
                items(pieces) { Txt(it, T.small, modifier = Modifier.widthIn(max = 840.dp).padding(bottom = 12.dp)) }
            }
        }
    }
}
