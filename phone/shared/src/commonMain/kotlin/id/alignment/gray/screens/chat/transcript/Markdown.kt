package id.alignment.gray.screens.chat.transcript

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Shade
import id.alignment.gray.ui.Type
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
fun Markdown(text: String, modifier: Modifier = Modifier) = Marked(text, modifier)

@Composable
fun Marked(text: String, modifier: Modifier = Modifier, live: Boolean = false, color: Color = shade.text, lit: Lit? = null) {
    val known = remember(text) { Parsed.known(text) }
    var made by remember { mutableStateOf(known) }
    LaunchedEffect(text) {
        made = known ?: withContext(Dispatchers.Default) { if (live) blocks(text) else Parsed.of(text) }
    }
    val shown = known ?: made
    if (shown == null) return Words(text, modifier, color = color)
    var left = lit
    Column(modifier) {
        shown.forEachIndexed { n, block ->
            val before = shown.getOrNull(n - 1)
            val gap = when {
                before == null -> 0
                block is Block.Para && block.level > 0 -> 20
                block is Block.Para && block.marker != null && before.indent > 0 -> 5
                before is Block.Para && before.level > 0 -> 8
                else -> 12
            }
            val mine = left
            block.texts().forEach { left = left?.after(it) }
            Shown(block, Modifier.padding(top = gap.dp), color, mine)
        }
    }
}

@Composable
private fun Shown(block: Block, modifier: Modifier, color: Color, lit: Lit?) {
    val tick = shade.tick
    val marker = (block as? Block.Para)?.marker
    Row(
        modifier.fillMaxWidth().drawBehind {
            repeat(block.quote) { drawRect(tick, Offset(it * 14.dp.toPx(), 0f), Size(2.dp.toPx(), size.height)) }
        }.padding(start = (block.quote * 14 + (block.indent - if (marker != null) 1 else 0) * 22).dp),
    ) {
        if (marker != null) Words(marker, Modifier.widthIn(min = 22.dp).padding(end = 6.dp), color = shade.mute, lines = 1)
        val tone = if (block.quote > 0) shade.mute else color
        when (block) {
            is Block.Para -> Prose(block, tone, lit, Modifier.weight(1f))
            is Block.Code -> Code(block.text, block.language, Modifier.weight(1f), lit)
            is Block.Table -> Table(block, tone, lit, Modifier.weight(1f))
            is Block.Rule -> Box(Modifier.weight(1f).height(1.dp).background(shade.line))
        }
    }
}

@Composable
private fun Prose(block: Block.Para, color: Color, lit: Lit?, modifier: Modifier) {
    val (shade, type) = shade to type
    val style = when (block.level) {
        0 -> type.body
        1 -> type.strong.copy(fontSize = 21.sp, lineHeight = 29.sp, fontWeight = FontWeight.SemiBold)
        2 -> type.strong.copy(fontSize = 19.sp, lineHeight = 27.sp, fontWeight = FontWeight.SemiBold)
        3 -> type.strong.copy(fontSize = 17.sp, lineHeight = 25.sp, fontWeight = FontWeight.SemiBold)
        else -> type.strong.copy(fontWeight = FontWeight.SemiBold)
    }
    val text = remember(block.words, shade, type, lit) { lit(block.words.styled(shade, type), lit, shade) }
    BasicText(text, if (block.level > 0) modifier.semantics { heading() } else modifier, style.copy(color = color))
}

private fun Inline.styled(shade: Shade, type: Type) = buildAnnotatedString {
    append(text)
    for (span in spans) when (span.mark) {
        Mark.Bold -> addStyle(SpanStyle(fontWeight = FontWeight.SemiBold), span.from, span.to)
        Mark.Italic -> addStyle(SpanStyle(fontStyle = FontStyle.Italic), span.from, span.to)
        Mark.Strike -> addStyle(SpanStyle(textDecoration = TextDecoration.LineThrough), span.from, span.to)
        Mark.Code -> addStyle(SpanStyle(fontFamily = type.code.fontFamily, fontSize = 14.sp, background = shade.frame), span.from, span.to)
        Mark.Link -> {
            val style = SpanStyle(color = shade.accentText)
            if (web(span.url.orEmpty())) {
                val seen = TextLinkStyles(style, pressedStyle = style.copy(textDecoration = TextDecoration.Underline))
                addLink(LinkAnnotation.Url(span.url.orEmpty(), seen), span.from, span.to)
            } else addStyle(style, span.from, span.to)
        }
    }
}

@Composable
fun highlighted(code: String, language: String, lit: Lit? = null): AnnotatedString {
    val shade = shade
    val small = code.length < 4000
    val now = remember(code, language, shade) { if (small) highlight(code, language, shade) else AnnotatedString(code) }
    val done by produceState(now, code, language, shade) {
        value = if (small) now else withContext(Dispatchers.Default) { highlight(code, language, shade) }
    }
    val text = if (small || done.text != code) now else done
    return remember(text, lit, shade) { lit(text, lit, shade) }
}

@Composable
private fun Code(text: String, language: String, modifier: Modifier, lit: Lit?) {
    val copy = copier()
    Column(modifier.clip(corner).background(shade.code)) {
        DisableSelection {
            Row(Modifier.fillMaxWidth().padding(start = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                Words(language, Modifier.weight(1f), type.small, shade.mute, 1)
                IconButton(Icons.Copy, "Copy", color = shade.mute) { copy(text) }
            }
        }
        BasicText(
            highlighted(text, language, lit), Modifier.horizontalScroll(rememberScrollState()).padding(start = 14.dp, end = 14.dp, bottom = 14.dp),
            type.code.copy(color = shade.text), softWrap = false,
        )
    }
}

@Composable
private fun Table(table: Block.Table, color: Color, lit: Lit?, modifier: Modifier) {
    val (shade, type) = shade to type
    val columns = table.ends.size
    var left = lit
    Box(modifier.horizontalScroll(rememberScrollState())) {
        Layout({
            table.rows.forEachIndexed { y, row ->
                row.forEachIndexed { x, cell ->
                    val mine = left
                    left = left?.after(cell.text)
                    val text = remember(cell, shade, type, mine) { lit(cell.styled(shade, type), mine, shade) }
                    val style = TextStyle(
                        color = color, textAlign = when (table.ends[x]) { 1 -> TextAlign.Center; 2 -> TextAlign.End; else -> TextAlign.Start },
                        fontWeight = if (y == 0) FontWeight.SemiBold else null,
                    )
                    Box(
                        Modifier.drawBehind {
                            drawRect(if (y == 0) shade.tick else shade.line, Offset(0f, size.height - 1.dp.toPx()), Size(size.width, 1.dp.toPx()))
                        }.padding(end = 18.dp, top = 8.dp, bottom = 8.dp),
                    ) { BasicText(text, Modifier.fillMaxWidth(), type.body.merge(style)) }
                }
            }
        }) { cells, _ ->
            val widest = 280.dp.roundToPx()
            val wide = IntArray(columns) { x -> table.rows.indices.maxOf { y -> cells[y * columns + x].maxIntrinsicWidth(Constraints.Infinity) }.coerceAtMost(widest) }
            val high = table.rows.indices.map { y -> (0 until columns).maxOf { x -> cells[y * columns + x].maxIntrinsicHeight(wide[x]) } }
            val placed = cells.mapIndexed { n, cell -> cell.measure(Constraints.fixed(wide[n % columns], high[n / columns])) }
            layout(wide.sum(), high.sum()) {
                var top = 0
                high.forEachIndexed { y, tall ->
                    var start = 0
                    repeat(columns) { x ->
                        placed[y * columns + x].place(start, top)
                        start += wide[x]
                    }
                    top += tall
                }
            }
        }
    }
}
