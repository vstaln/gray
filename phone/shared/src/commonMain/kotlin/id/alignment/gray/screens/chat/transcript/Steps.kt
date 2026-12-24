package id.alignment.gray.screens.chat.transcript

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.alignment.gray.screens.ChatScreen
import id.alignment.gray.screens.home.Flash
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.LocalNav
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.long
import id.alignment.gray.wire.clock
import id.alignment.gray.wire.text
import id.alignment.gray.wire.texts
import id.alignment.gray.wire.yes
import kotlinx.coroutines.delay

@Composable
fun Spin(color: Color = shade.mute) = CircularProgressIndicator(Modifier.size(18.dp), color, 1.7.dp)

@Suppress("DEPRECATION")
@Composable
fun copier(): (String) -> Unit {
    val board = LocalClipboardManager.current
    return remember(board) {
        { text ->
            board.setText(AnnotatedString(text))
            Flash.show("Copied")
        }
    }
}

@Composable
private fun Modifier.shimmer(on: Boolean): Modifier {
    if (!on) return this
    val glow by rememberInfiniteTransition().animateFloat(1f, 0.45f, infiniteRepeatable(tween(900, easing = LinearEasing), RepeatMode.Reverse))
    return graphicsLayer { alpha = glow }
}

private fun Modifier.opens(open: Boolean, onClick: () -> Unit) = clip(corner)
    .clickable(onClickLabel = if (open) "Close" else "Open", role = Role.Button, onClick = onClick)
    .semantics { stateDescription = if (open) "Open" else "Closed" }

@Composable
fun HeadLine(row: Row.Head, since: Long, onClick: () -> Unit) {
    val color = when {
        row.asking -> shade.warn
        row.failed -> shade.del
        else -> shade.mute
    }
    Row(
        (if (row.foldable) Modifier.opens(row.open, onClick) else Modifier).fillMaxWidth().heightIn(min = if (row.running) 32.dp else 48.dp),
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        Row((if (row.running) Modifier.weight(1f, false) else Modifier).shimmer(row.running && !row.asking), Arrangement.spacedBy(6.dp)) {
            Words(row.said, style = type.body, color = color, lines = 1)
            if (row.about.isNotEmpty()) Words(row.about, Modifier.weight(1f, false), type.body, shade.mute, 1)
        }
        if (row.running) Clock(since)
        if (row.tally.isNotEmpty()) Words("·  ${row.tally}", Modifier.weight(1f, false), type.small, shade.mute, 1)
        if (row.foldable) Glyph(if (row.open) Icons.ChevronDown else Icons.ChevronRight, color = shade.mute, size = 16.dp)
    }
}

@Composable
private fun Clock(since: Long) {
    var time by remember(since) { mutableLongStateOf(maxOf(0, clock() - since)) }
    LaunchedEffect(since) {
        while (true) {
            delay(1000 - time % 1000)
            time = maxOf(0, clock() - since)
        }
    }
    if (since > 0) Words("·  ${took(time)}", style = type.body, color = shade.mute, lines = 1)
}

@Composable
fun GroupLine(chat: Chat, row: Row.Group, onClick: () -> Unit) = Column {
    Row(Modifier.opens(row.open, onClick).fillMaxWidth().heightIn(min = 48.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Words(row.said, Modifier.weight(1f, false), color = shade.mute, lines = 2)
        if (row.failed > 0) Words("${row.failed} failed", color = shade.del, lines = 1)
        Glyph(if (row.open) Icons.ChevronDown else Icons.ChevronRight, color = shade.mute, size = 16.dp)
    }
    Strip(chat.wire, row.images, false, Modifier.padding(vertical = 6.dp))
}

private class Named(val icon: ImageVector, val title: String, val subject: String, val suffix: String = "", val bad: Boolean = false)

private fun Item.Fold.named(): Named {
    val about = firstLine(row.text("text").orEmpty())
    if (kind == "relay") {
        val name = row.text("title") ?: row.text("from").orEmpty()
        return Named(Icons.Message, if (name.length > 40) "${name.take(40)}…" else name, about)
    }
    val event = row.yes("event")
    val name = row.text("name").orEmpty()
    val time = row.long("elapsed_ms")?.let { ", ${took(it)}" }.orEmpty()
    val bad = row.yes("failed")
    return Named(
        if (event) Icons.SquareTerminal else Icons.Bot, if (event) name else "Subagent $name",
        row.text("summary").orEmpty(), (if (bad) ", failed" else "") + time, bad,
    )
}

@Composable
fun StepLine(row: Row.Step, onClick: () -> Unit) {
    val face = row.face
    val named = when (val item = row.item) {
        is Item.Fold -> item.named()
        is Item.Thinking -> Named(Icons.Effort, if (row.live) "Thinking" else "Thought", "")
        else -> face!!.let { Named(if (it.item.failed) Icons.CircleX else it.icon, it.label.first, it.label.second, it.suffix, it.item.failed) }
    }
    val ink = if (named.bad) shade.del else shade.mute
    val text = buildAnnotatedString {
        withStyle(SpanStyle(if (named.bad) shade.del else shade.text)) { append(named.title) }
        if (named.subject.isNotEmpty()) append(" ${named.subject}")
        if (named.suffix.isNotEmpty()) withStyle(SpanStyle(ink)) { append(named.suffix) }
    }
    Row(
        Modifier.opens(row.open, onClick).fillMaxWidth().heightIn(min = 48.dp).padding(vertical = 6.dp),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        Box(Modifier.size(20.dp), Alignment.Center) {
            if (row.live && row.item is Item.Tool && !row.asking) Spin() else Glyph(named.icon, color = ink, size = 18.dp)
        }
        BasicText(
            text, Modifier.weight(1f).shimmer(row.live && row.item is Item.Thinking), type.body.copy(color = shade.mute),
            maxLines = 2, overflow = TextOverflow.Ellipsis,
        )
    }
}

private class Clipped(val text: String, val lines: Int, val cut: Boolean)

private fun clipped(text: String, rows: Int, last: Boolean): Clipped {
    val lines = text.split('\n')
    val wide = lines.flatMap { if (it.length <= 110) listOf(it) else it.chunked(110) }
    if (wide.size <= rows) return Clipped(text, lines.size, false)
    return Clipped((if (last) wide.takeLast(rows) else wide.take(rows)).joinToString("\n"), lines.size, true)
}

@Composable
private fun Mono(text: String, language: String, lit: Lit?, color: Color = shade.text) =
    BasicText(highlighted(text, language, lit), style = type.code.copy(color = color))

@Composable
fun StepBody(chat: Chat, row: Row.Body, lit: Lit?, onWhole: () -> Unit) {
    val item = row.item
    if (item is Item.Fold) return FoldBody(chat, item, lit)
    val face = row.face ?: return
    val asks = face.asks()
    val input = remember(face, row.whole) { if (row.whole) Clipped(face.input, 0, false) else clipped(face.input, 8, false) }
    val output = remember(face, row.whole) { if (row.whole) Clipped(face.output, 0, false) else clipped(face.output, 16, true) }
    val cut = input.cut && asks || output.cut
    val exit = face.item.exit
    Column(Modifier.padding(start = 30.dp, bottom = 8.dp), Arrangement.spacedBy(8.dp)) {
        if (asks || face.output.isNotEmpty() || exit != null) SelectionContainer {
            Column(Modifier.fillMaxWidth().clip(corner).background(shade.code).padding(12.dp), Arrangement.spacedBy(10.dp)) {
                if (asks) Mono(input.text, if (face.shell) "bash" else "", lit)
                if (face.output.isNotEmpty()) Mono(output.text, face.language, if (asks) lit?.after(input.text) else lit, shade.mute)
                if (exit != null) Words(exit, style = type.code, color = shade.del)
            }
        }
        if (cut || row.whole) {
            val lines = maxOf(input.lines, output.lines)
            TextButton(if (row.whole) "Show less" else if (lines > 2) "Show all $lines lines" else "Show all", tone = Tone.Quiet, onClick = onWhole)
        }
        Strip(chat.wire, face.images, false)
    }
}

@Composable
private fun FoldBody(chat: Chat, item: Item.Fold, lit: Lit?) = Column(Modifier.padding(start = 30.dp, bottom = 8.dp), Arrangement.spacedBy(8.dp)) {
    val nav = LocalNav.current
    if (item.row.yes("event")) SelectionContainer(Modifier.fillMaxWidth().clip(corner).background(shade.code).padding(12.dp)) {
        Mono(item.row.text("text").orEmpty().trim('\n'), "", lit)
    }
    Strip(chat.wire, item.row.texts("attachments"), false)
    val from = item.row.text("from")
    if (item.kind == "relay" && !from.isNullOrEmpty()) TextButton("Open chat") {
        nav.push(ChatScreen(chat.wire, from, null, item.row.text("title") ?: from))
    }
}

@Composable
fun UserLine(chat: Chat, item: Item.User, lit: Lit?, onHold: () -> Unit) {
    val haptic = LocalHapticFeedback.current
    val act by rememberUpdatedState(onHold)
    val hold = {
        haptic.performHapticFeedback(HapticFeedbackType.LongPress)
        act()
    }
    val text = remember(item.text) { item.text.trim() }
    val headline = Reading.headline
    val large = headline && text.length <= 200 && text.count { it == '\n' } < 3
    val shade = shade
    val shown = remember(text, lit, shade) { lit(AnnotatedString(text), lit, shade) }
    Column(
        Modifier.fillMaxWidth().semantics(true) { onLongClick("Message menu") { hold(); true } }.pointerInput(item.key) { detectTapGestures(onLongPress = { hold() }) },
        Arrangement.spacedBy(8.dp), if (headline) Alignment.Start else Alignment.End,
    ) {
        Strip(chat.wire, item.files, !headline)
        val others = item.files.filterNot(::pictured)
        others.forEach { path ->
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Glyph(Icons.File, color = shade.mute, size = 16.dp)
                Words(base(path), Modifier.weight(1f, false), type.small, shade.mute, 1)
            }
        }
        if (text.isEmpty()) return@Column
        if (headline) BasicText(shown, style = (if (large) type.large.copy(fontSize = 22.sp, lineHeight = 30.sp) else type.body).copy(color = shade.text))
        else Box(Modifier.fillMaxWidth(0.75f), Alignment.CenterEnd) {
            BasicText(shown, Modifier.clip(corner).background(shade.frame).padding(14.dp, 10.dp), type.body.copy(color = shade.text))
        }
    }
}

@Composable
fun NoteLine(item: Item.Note, lit: Lit?) {
    val shade = shade
    if (item.level == "divider") return Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Box(Modifier.weight(1f).height(1.dp).background(shade.line))
        Words(item.text, style = type.small, color = shade.mute)
        Box(Modifier.weight(1f).height(1.dp).background(shade.line))
    }
    val color = when (item.level) {
        "error" -> shade.del
        "warn" -> shade.warn
        else -> shade.mute
    }
    val text = remember(item.text, lit, shade) { lit(AnnotatedString(item.text), lit, shade) }
    SelectionContainer { BasicText(text, style = type.body.copy(color = color)) }
}

@Composable
fun FootLine(chat: Chat, row: Row.Foot) {
    val copy = copier()
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        if (row.answer.isNotEmpty()) Box(
            Modifier.size(48.dp).clip(corner).clickable(role = Role.Button, onClickLabel = "Copy") { copy(row.answer) }.semantics { contentDescription = "Copy" },
            Alignment.CenterStart,
        ) { Glyph(Icons.Copy, color = shade.mute, size = 18.dp) }
        if (row.changed > 0) {
            val said = "${row.changed} file${if (row.changed == 1) "" else "s"} changed"
            val open = chat.changes
            if (open == null) Words(said, style = type.small, color = shade.mute, lines = 1)
            else Box(Modifier.heightIn(min = 48.dp).clip(corner).clickable(role = Role.Button, onClick = open), Alignment.CenterStart) {
                Words(said, style = type.small, color = shade.mute, lines = 1)
            }
        }
    }
}
