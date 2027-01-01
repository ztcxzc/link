// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only AND ISC AND MIT

package dev.lanremote.client

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** What the window has room for. Sizes from spec-android.md when [wide], from spec-setup-and-phone.md otherwise. */
object Look {
    /** Two columns side by side, as on a tablet. */
    var wide by mutableStateOf(true); private set
    /** Higher than wide; matters only without the room for two columns. */
    var upright by mutableStateOf(false); private set
    /** What people call the thing in their hands. */
    var device by mutableStateOf("tablet"); private set
    val margin get() = if (wide) 48.dp else 20.dp
    fun update(c: android.content.res.Configuration) {
        wide = c.screenWidthDp >= 840 && c.screenHeightDp >= 480
        upright = c.screenHeightDp > c.screenWidthDp
        device = if (c.smallestScreenWidthDp >= 600) "tablet" else "phone"
    }
}

/** Colours, type and parts from documentation/design/spec-android.md. */
object C {
    val bg = Color(0xFF0E0F11); val raised = Color(0xFF1A1C20); val high = Color(0xFF24272C); val pressed = Color(0xFF32363D)
    val text = Color(0xFFF4F5F6); val muted = Color(0xFFA3A8B0); val disabled = Color(0xFF6A7079)
    val accent = Color(0xFF5EB1FF); val onAccent = Color(0xFF0E0F11)
    val ok = Color(0xFF5BD08B); val bad = Color(0xFFFF6B61)
    val veil = Color(0xB3000000)
}

@OptIn(ExperimentalTextApi::class)
private fun face(w: FontWeight) = Font(R.font.schibsted_grotesk, w, variationSettings = FontVariation.Settings(FontVariation.weight(w.weight)))
private val grotesk = FontFamily(face(FontWeight.Normal), face(FontWeight.Medium), face(FontWeight.SemiBold))
private fun style(size: Int, line: Int, w: FontWeight, spacing: Float = 0f) = TextStyle(
    fontFamily = grotesk, fontSize = size.sp, lineHeight = line.sp, fontWeight = w, letterSpacing = spacing.sp, color = C.text,
    platformStyle = PlatformTextStyle(includeFontPadding = false),
)
object T {
    private val low = style(20, 26, FontWeight.SemiBold, -.2f)
    private val word = style(16, 24, FontWeight.Medium)
    private val wide = listOf(style(40, 48, FontWeight.SemiBold, -.5f), style(32, 40, FontWeight.SemiBold, -.25f), style(22, 28, FontWeight.SemiBold, -.2f), style(17, 26, FontWeight.Normal), style(17, 24, FontWeight.Medium), style(17, 22, FontWeight.SemiBold))
    private val phone = listOf(style(28, 34, FontWeight.SemiBold, -.3f), low, low, style(16, 24, FontWeight.Normal), word, word)
    private val now get() = if (Look.wide) wide else phone
    val title get() = now[0]
    val fact get() = now[1]
    val panel get() = now[2]
    val body get() = now[3]
    val nav get() = now[4]
    val button get() = now[5]
    val small = style(14, 20, FontWeight.Medium)
    val tab = style(13, 18, FontWeight.Medium)
}
val round = RoundedCornerShape(12.dp)
val panel = RoundedCornerShape(16.dp)
val slide = CubicBezierEasing(0.2f, 0f, 0f, 1f)

@Composable
fun Txt(text: String, style: TextStyle = T.body, color: Color = C.text, modifier: Modifier = Modifier, lines: Int = Int.MAX_VALUE, align: TextAlign = TextAlign.Start) =
    BasicText(text, modifier, style.copy(color = color, textAlign = align), overflow = TextOverflow.Ellipsis, maxLines = lines)

// ---------------------------------------------------------------- icons, 24 x 24, and drawings, 96 x 96

private fun icon(vararg paths: String, box: Float = 24f) = ImageVector.Builder(defaultWidth = box.dp, defaultHeight = box.dp, viewportWidth = box, viewportHeight = box).apply {
    paths.forEach { addPath(addPathNodes(it), stroke = SolidColor(Color.White), strokeLineWidth = 1.75f, strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round) }
}.build()

/** Outlines from Lucide (ISC), some of them from Feather (MIT, Cole Bemis); see THIRD-PARTY.md. */
object Icons {
    val touch = icon("M18 11V6a2 2 0 0 0-2-2 2 2 0 0 0-2 2", "M14 10V4a2 2 0 0 0-2-2 2 2 0 0 0-2 2v2", "M10 10.5V6a2 2 0 0 0-2-2 2 2 0 0 0-2 2v8", "M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15")
    val keyboard = icon("M4 6h16a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z", "M6 10h.01M10 10h.01M14 10h.01M18 10h.01M8 14h8")
    val keyboardDown = icon("M4 4h16a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z", "M6 8h.01M10 8h.01M14 8h.01M18 8h.01M8 12h8M9 19l3 3 3-3")
    val zoom = icon("M11 4a7 7 0 1 0 0 14a7 7 0 1 0 0-14z", "M21 21l-4.35-4.35M11 8v6M8 11h6")
    val quality = icon("M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6")
    val clipboard = icon("M9 2h6a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z", "M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2")
    val folder = icon("M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2z")
    val more = icon("M12 11a1 1 0 1 0 0 2a1 1 0 1 0 0-2z", "M19 11a1 1 0 1 0 0 2a1 1 0 1 0 0-2z", "M5 11a1 1 0 1 0 0 2a1 1 0 1 0 0-2z")
    val leave = icon("M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4", "M16 17l5-5-5-5", "M21 12H9")
    val screen = icon("M4 4h16a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z", "M8 21h8M12 17v4")
    val wifi = icon("M5 12.55a11 11 0 0 1 14 0", "M1.5 9a16 16 0 0 1 21 0", "M8.5 16.1a6 6 0 0 1 7 0", "M12 20h.01")
    val usb = icon("M8 3h8v6H8z", "M6 9h12v5a6 6 0 0 1-12 0z", "M12 20v2M11 6h.01M13 6h.01")
    val next = icon("M9 6l6 6-6 6")
    val lock = icon("M5 11h14a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-6a2 2 0 0 1 2-2z", "M7 11V7a5 5 0 0 1 10 0v4")
    val trackpad = icon("M4 4h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z", "M2 15h20M12 15v5")
    val rotate = icon("M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8", "M21 3v5h-5")
    val numbers = icon("M3 3v18h18", "M19 9l-5 5-4-4-3 3")
    val settings = icon(
        "M12 9a3 3 0 1 0 0 6a3 3 0 1 0 0-6z",
        "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z",
    )
    val file = icon("M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7z", "M14 2v4a2 2 0 0 0 2 2h4")
    val text = icon("M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7z", "M14 2v4a2 2 0 0 0 2 2h4", "M10 9H8M16 13H8M16 17H8")
    val image = icon("M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z", "M9 7a2 2 0 1 0 0 4a2 2 0 1 0 0-4z", "M21 15l-3.09-3.09a2 2 0 0 0-2.82 0L6 21")
    val film = icon("M5 5h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z", "M10 9l5 3-5 3z")
    val send = icon("M22 2l-7 20-4-9-9-4z", "M22 2L11 13")
    val pause = icon("M7 4h2a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z", "M15 4h2a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1h-2a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z")
    val play = icon("M7 4l12 8-12 8z")
    val close = icon("M18 6L6 18M6 6l12 12")
    val check = icon("M20 6L9 17l-5-5")
    val back = icon("M19 12H5", "M12 19l-7-7 7-7")
    val up = icon("M12 19V5M5 12l7-7 7 7")
    val down = icon("M12 5v14M19 12l-7 7-7-7")
    val right = icon("M5 12h14M12 5l7 7-7 7")
    val erase = icon("M21 4H8l-7 8 7 8h13a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2z", "M18 9l-6 6M12 9l6 6")

    private const val SCREEN = "M18 18h60a6 6 0 0 1 6 6v36a6 6 0 0 1-6 6H18a6 6 0 0 1-6-6V24a6 6 0 0 1 6-6z"
    val monitor = icon(SCREEN, "M36 78h24M48 66v12", box = 96f)
    val asleep = icon(SCREEN, "M36 78h24M48 66v12", "M52.5 34.5a8.5 8.5 0 1 0 9 11.5 7 7 0 0 1-9-11.5z", box = 96f)
    val unplugged = icon(SCREEN, "M36 78h24M48 66v12", "M36 42h6M42 38v8a4 4 0 0 1-4 4h-2M54 38v8a4 4 0 0 0 4 4h2M54 42h6M46 34l4-4M46 50l4 4", box = 96f)
}

@Composable
fun Icon(i: ImageVector, size: Dp = 24.dp, color: Color = C.text, modifier: Modifier = Modifier) {
    val p = rememberVectorPainter(i)
    Box(modifier.size(size).drawBehind { with(p) { draw(this@drawBehind.size, colorFilter = ColorFilter.tint(color)) } })
}

// ---------------------------------------------------------------- parts

@Composable
fun Modifier.press(role: Role = Role.Button, enabled: Boolean = true, onClick: () -> Unit): Modifier =
    clickable(remember { MutableInteractionSource() }, null, enabled, role = role, onClick = onClick)

enum class Kind { Primary, Plain, Quiet, Bad }

@Composable
fun Btn(text: String, kind: Kind = Kind.Plain, modifier: Modifier = Modifier, enabled: Boolean = true, height: Dp = if (Look.wide) 56.dp else 52.dp, onClick: () -> Unit) {
    val touch = remember { MutableInteractionSource() }
    val down by touch.collectIsPressedAsState()
    val fill by animateColorAsState(
        when {
            kind == Kind.Quiet -> if (down) C.raised else Color.Transparent
            !enabled -> C.raised
            kind == Kind.Primary -> if (down) C.accent.copy(alpha = .8f) else C.accent
            else -> if (down) C.pressed else C.high
        }, tween(120), label = "",
    )
    val ink = when { !enabled -> C.disabled; kind == Kind.Primary -> C.onAccent; kind == Kind.Quiet -> C.muted; kind == Kind.Bad -> C.bad; else -> C.text }
    Box(modifier.heightIn(min = height).clip(round).background(fill).clickable(touch, null, enabled, role = Role.Button, onClick = onClick).padding(horizontal = 24.dp), Alignment.Center) {
        Txt(text, if (kind == Kind.Quiet && !Look.wide) T.small else T.button, ink, lines = 1)
    }
}

@Composable
fun RoundBtn(i: ImageVector, label: String, modifier: Modifier = Modifier, fill: Color = C.high, ink: Color = C.text, size: Dp = 56.dp, enabled: Boolean = true, onClick: () -> Unit) {
    val touch = remember { MutableInteractionSource() }
    val down by touch.collectIsPressedAsState()
    val now by animateColorAsState(if (!down) fill else if (fill == C.high) C.pressed else fill.copy(alpha = .8f), tween(120), label = "")
    Box(modifier.size(size).clip(CircleShape).background(now).clickable(touch, null, enabled, role = Role.Button, onClick = onClick).semantics { contentDescription = label }, Alignment.Center) { Icon(i, color = if (enabled) ink else C.disabled) }
}

/** A short row of choices. [off] marks those that cannot be used at the moment. */
@Composable
fun <A> Choice(options: List<A>, selected: A?, label: (A) -> String, modifier: Modifier = Modifier, fill: Color = C.raised, off: (A) -> Boolean = { false }, onSelect: (A) -> Unit) {
    Row(modifier.height(if (Look.wide) 56.dp else 48.dp).clip(round).background(fill).padding(4.dp), Arrangement.spacedBy(if (Look.wide) 0.dp else 4.dp)) {
        options.forEach { o ->
            val on = o == selected
            val part by animateColorAsState(if (on) C.pressed else fill, tween(120), label = "")
            Box(Modifier.weight(1f).fillMaxHeight().clip(RoundedCornerShape(if (Look.wide) 9.dp else 8.dp)).background(part).press(Role.RadioButton, !off(o)) { onSelect(o) }.padding(horizontal = 4.dp), Alignment.Center) {
                Txt(label(o), T.small, when { off(o) -> C.disabled; on -> C.text; else -> C.muted }, lines = 1)
            }
        }
    }
}

/** Part of a row; the row is what reacts to touch. */
@Composable
fun Switch(on: Boolean, enabled: Boolean = true) {
    val fill by animateColorAsState(if (on && enabled) C.accent else C.high, tween(120), label = "")
    val knob = if (Look.wide) 24.dp else 20.dp
    val at by animateDpAsState(if (on) knob + 4.dp else 4.dp, tween(120), label = "")
    Box(Modifier.size(knob * 2 + 8.dp, knob + 8.dp).clip(CircleShape).background(fill), Alignment.CenterStart) {
        Box(Modifier.offset(x = at).size(knob).clip(CircleShape).background(if (on && enabled) C.onAccent else if (enabled) C.muted else C.disabled))
    }
}

/** One of a few large choices in a menu. */
@Composable
fun Pick(name: String, text: String, on: Boolean, onClick: () -> Unit) {
    val fill by animateColorAsState(if (on) C.high else C.bg, tween(120), label = "")
    Row(Modifier.fillMaxWidth().clip(round).background(fill).press(Role.RadioButton, onClick = onClick).padding(16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) { Txt(name); Txt(text, T.small, C.muted) }
        if (on) Icon(Icons.check, color = C.accent)
    }
}

/** A small coloured dot with a few words. */
@Composable
fun Dot(color: Color, text: String, modifier: Modifier = Modifier) = Row(modifier, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
    Box(Modifier.size(10.dp).clip(CircleShape).background(color))
    Txt(text, T.small, C.muted, lines = 1)
}

/** Name on the left, value on the right. */
@Composable
fun Fact(name: String, value: String, color: Color = C.text) = Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).padding(vertical = 8.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
    Txt(name, T.body, C.muted)
    Spacer(Modifier.width(24.dp))
    Txt(value, T.nav, color, Modifier.weight(1f), 3, TextAlign.End)
}

/** A calm line over a wide area. x runs from 0 to 1; values above [top] stay at the upper edge. */
@Composable
fun Curve(points: List<Pair<Float, Float>>, top: Float, topLabel: String, bottomLabel: String, modifier: Modifier, step: Boolean = false) = Row(modifier, Arrangement.spacedBy(16.dp)) {
    Column(Modifier.fillMaxHeight().widthIn(min = 48.dp), Arrangement.SpaceBetween) { Txt(topLabel, T.small, C.muted, lines = 1); Txt(bottomLabel, T.small, C.muted, lines = 1) }
    Box(Modifier.weight(1f).fillMaxHeight().drawBehind {
        val edge = 10.dp.toPx()
        fun at(p: Pair<Float, Float>) = Offset(p.first * size.width, size.height - edge - (p.second / top).coerceIn(0f, 1f) * (size.height - 2 * edge))
        val path = Path()
        points.forEachIndexed { i, p ->
            val o = at(p)
            if (i == 0) path.moveTo(o.x, o.y) else { if (step) path.lineTo(o.x, at(points[i - 1]).y); path.lineTo(o.x, o.y) }
        }
        drawPath(path, C.accent, style = Stroke(3.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
    })
}

// ---------------------------------------------------------------- formats

fun ms(v: Float) = if (v < 10) "%.1f ms".format(v) else "%.0f ms".format(v)
fun percent(v: Float) = when { v <= 0f -> "0 %"; v < 0.1f -> "< 0.1 %"; v < 10 -> "%.1f %%".format(v); else -> "%.0f %%".format(v) }
fun mbps(v: Float) = if (v < 10) "%.1f Mbps".format(v) else "%.0f Mbps".format(v)
fun bytes(n: Long): String = when {
    n >= 1_000_000_000 -> "%.1f GB".format(n / 1e9)
    n >= 10_000_000 -> "%.0f MB".format(n / 1e6)
    n >= 1_000_000 -> "%.1f MB".format(n / 1e6)
    n >= 1_000 -> "%.0f KB".format(n / 1e3)
    else -> "$n bytes"
}
/** A length of time in words. */
fun length(s: Long): String = when {
    s < 1 -> "a moment"
    s < 60 -> if (s == 1L) "1 second" else "$s seconds"
    s < 3600 -> (s / 60).let { if (it == 1L) "1 minute" else "$it minutes" }
    else -> "${s / 3600} h ${s / 60 % 60} min"
}
private fun date(t: Long, p: String) = java.text.SimpleDateFormat(p, java.util.Locale.US).format(java.util.Date(t))
fun hour(t: Long): String = date(t, "HH:mm")
fun day(t: Long): String {
    val zone = java.time.ZoneId.systemDefault()
    val d = java.time.temporal.ChronoUnit.DAYS.between(java.time.Instant.ofEpochMilli(t).atZone(zone).toLocalDate(), java.time.LocalDate.now(zone))
    return when (d) { 0L -> "Today"; 1L -> "Yesterday"; else -> date(t, "d MMM") }
}
