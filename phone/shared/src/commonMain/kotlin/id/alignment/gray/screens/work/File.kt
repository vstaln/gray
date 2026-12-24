package id.alignment.gray.screens.work

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import id.alignment.gray.App
import id.alignment.gray.Back
import id.alignment.gray.screens.chat.Draft
import id.alignment.gray.screens.chat.fence
import id.alignment.gray.screens.home.Flash
import id.alignment.gray.screens.home.HomeDoors
import id.alignment.gray.screens.home.fetch
import id.alignment.gray.screens.home.openIn
import id.alignment.gray.screens.home.trying
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.Shade
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.whom
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.text
import kotlin.io.encoding.Base64
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.yield
import kotlinx.serialization.json.add
import kotlinx.serialization.json.put

@Immutable
private class Part(val line: Int, val text: AnnotatedString, val first: Boolean)

private const val LONG = 2000

private fun parts(lines: List<AnnotatedString>, from: Int): List<Part> = lines.flatMapIndexed { n, text ->
    if (text.length <= LONG) listOf(Part(from + n, text, true))
    else (0 until text.length step LONG).map { Part(from + n, text.subSequence(it, minOf(it + LONG, text.length)), it == 0) }
}

class FileScreen(private val wire: Wire, cwd: String, asked: String, private val line: Int?, private val draft: Draft?) : Screen() {
    private val path = if (asked.startsWith("~/")) wire.home.orEmpty() + asked.drop(1) else asked
    private val inside = !path.startsWith('/') || path.startsWith("${cwd.trimEnd('/')}/")
    private val full = if (path.startsWith('/')) path else "${cwd.trimEnd('/')}/$path"
    private val shown = if (inside) path.removePrefix("${cwd.trimEnd('/')}/") else path
    private val folder = if (inside && !shown.startsWith("../")) cwd else full.substringBeforeLast('/').ifEmpty { "/" }
    private val near = if (inside && !shown.startsWith("../")) shown else full.substringAfterLast('/')

    private var text by mutableStateOf<String?>(null)
    private var rows by mutableStateOf<List<Part>?>(null)
    private var picture by mutableStateOf<ByteArray?>(null)
    private var nothing by mutableStateOf<String?>(null)
    private var picked by mutableStateOf(line?.let { it..it })
    private var painted: Shade? = null
    private val list = LazyListState()
    private var placed = false

    private suspend fun load() {
        if (wire.looking) {
            nothing = "This phone can only look at chats"
            return
        }
        try {
            val said = wire.serve("read") { put("cwd", folder); put("path", near) }
            val raw = said.text("text")
            picture = said.text("picture")?.let { withContext(Dispatchers.Default) { Base64.Mime.decode(it) } }
            nothing = said.text("nothing") ?: "This file is empty".takeIf { raw?.isEmpty() == true }
            if (raw != null && raw != text) {
                rows = withContext(Dispatchers.Default) { parts(raw.removeSuffix("\n").split('\n').map { AnnotatedString(it.removeSuffix("\r")) }, 1) }
                text = raw
                painted = null
            }
            place()
        } catch (why: Trouble) {
            if (rows == null && picture == null) nothing = why.message
        }
    }

    private suspend fun place() {
        val now = rows ?: return
        if (placed || line == null) return
        placed = true
        list.scrollToItem(maxOf(0, now.indexOfFirst { it.line >= maxOf(1, line - 6) }))
    }

    private suspend fun paint(shade: Shade) {
        val raw = text ?: return
        val paint = HomeDoors.highlight ?: return
        if (painted == shade) return
        val language = language(near)
        val made = withContext(Dispatchers.Default) {
            val out = ArrayList<Part>()
            val clean = raw.removeSuffix("\n").replace("\r\n", "\n")
            var from = 0
            var at = 1
            while (from <= clean.length) {
                var to = minOf(from + 100_000, clean.length)
                if (to < clean.length) to = clean.indexOf('\n', to).let { if (it < 0) clean.length else it }
                val lines = lined(paint(clean.substring(from, to), language, shade))
                out += parts(lines, at)
                at += lines.size
                from = to + 1
                yield()
            }
            out
        }
        if (raw == text) {
            rows = made
            painted = shade
        }
    }

    private fun tap(line: Int) {
        val now = picked
        picked = when {
            now == null || now.first != now.last -> line..line
            now.first == line -> null
            else -> minOf(now.first, line)..maxOf(now.first, line)
        }
    }

    private fun quote(range: IntRange) = rows.orEmpty().filter { it.line in range }.groupBy { it.line }.values
        .joinToString("\n") { parts -> parts.joinToString("") { it.text.text } }

    @Composable
    override fun Show() {
        val nav = nav
        val shade = shade
        val clip = LocalClipboardManager.current
        LaunchedEffect(wire.ready) { if (wire.ready) load() }
        LaunchedEffect(text, shade, HomeDoors.highlight) { paint(shade) }
        Back(picked != null && line == null) { picked = null }
        Column(Modifier.fillMaxSize().background(shade.page)) {
            Row(
                Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                    .heightIn(min = 56.dp).padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(Icons.ChevronLeft, "Back") { nav.back() }
                PathWords(shown, type.strong, Modifier.weight(1f).semantics { heading() })
                if (draft != null) IconButton(Icons.Message, "Add to message") {
                    draft.add(shown)
                    Flash.show("Added to your message")
                }
                if (!wire.looking) IconButton(Icons.ExternalLink, "Open in its app", enabled = wire.ready) {
                    App.scope.launch { trying { openIn(shown.substringAfterLast('/'), fetch(wire, full)) } }
                }
            }
            val now = rows
            val drawn = picture
            Box(Modifier.weight(1f).fillMaxWidth()) {
                when {
                    drawn != null -> Picture(drawn, shown.substringAfterLast('/'))
                    nothing != null -> Empty(nothing.orEmpty())
                    now == null -> Empty(if (wire.ready) "Loading the file" else "Connecting to ${wire.whom}")
                    else -> Code(now)
                }
            }
            picked?.takeIf { now != null && drawn == null }?.let { range ->
                val label = if (range.first == range.last) "line ${range.first}" else "lines ${range.first}-${range.last}"
                Row(
                    Modifier.fillMaxWidth().background(shade.frame).navigationBarsPadding().padding(start = 18.dp, end = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Words(label.replaceFirstChar { it.uppercase() }, Modifier.weight(1f), type.small, lines = 1)
                    IconButton(Icons.Copy, "Copy") {
                        clip.setText(AnnotatedString(quote(range)))
                        Flash.show("Copied")
                    }
                    if (draft != null) TextButton("Add to message", tone = Tone.Quiet) {
                        val quote = quote(range)
                        val fence = fence(quote)
                        draft.add("$shown, $label:\n$fence\n$quote\n$fence")
                        picked = null
                        Flash.show("Added to your message")
                    }
                    IconButton(Icons.Close, "Clear the selection") { picked = null }
                }
            }
        }
    }

    @Composable
    private fun Code(rows: List<Part>) {
        val digits = rows.last().line.toString().length
        val style = type.code.copy(color = shade.text)
        SelectionContainer {
            LazyColumn(Modifier.fillMaxSize(), list, if (picked == null) WindowInsets.navigationBars.asPaddingValues() else PaddingValues()) {
                items(rows.size) { n ->
                    val part = rows[n]
                    val on = picked?.contains(part.line) == true
                    Row(
                        Modifier.fillMaxWidth().background(if (on) shade.pick else Color.Transparent).lightTap(part.line) { tap(part.line) }
                            .semantics(true) { selected = on; onClick("Select line ${part.line}") { tap(part.line); true } },
                    ) {
                        DisableSelection {
                            Words(
                                (if (part.first) "${part.line}" else "").padStart(digits), Modifier.padding(start = 10.dp, end = 12.dp, top = 2.dp).clearAndSetSemantics {},
                                type.code, if (on) shade.text else shade.mute, 1,
                            )
                        }
                        BasicText(part.text, Modifier.weight(1f).padding(end = 12.dp, top = 2.dp, bottom = 2.dp), style)
                    }
                }
            }
        }
    }
}

private fun Modifier.lightTap(key: Any, act: () -> Unit) = pointerInput(key) {
    awaitEachGesture {
        val down = awaitFirstDown(false)
        val up = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
            while (true) {
                val change = awaitPointerEvent(PointerEventPass.Final).changes.firstOrNull { it.id == down.id } ?: return@withTimeoutOrNull null
                if (change.changedToUpIgnoreConsumed()) return@withTimeoutOrNull change
                if ((change.position - down.position).getDistance() > viewConfiguration.touchSlop) return@withTimeoutOrNull null
            }
            null
        }
        if (up != null) act()
    }
}

@Composable
private fun Picture(bytes: ByteArray, name: String) {
    var broken by remember(bytes) { mutableStateOf(false) }
    var scale by remember { mutableFloatStateOf(1f) }
    var shift by remember { mutableStateOf(Offset.Zero) }
    if (broken) return Empty("This picture cannot be shown")
    val moves = rememberTransformableState { zoom, pan, _ ->
        scale = (scale * zoom).coerceIn(1f, 8f)
        shift = if (scale == 1f) Offset.Zero else shift + pan * scale
    }
    AsyncImage(
        bytes, name, Modifier.fillMaxSize().padding(14.dp).clipToBounds().transformable(moves, { scale > 1f }).graphicsLayer {
            scaleX = scale
            scaleY = scale
            translationX = shift.x
            translationY = shift.y
        },
        onError = { broken = true }, contentScale = ContentScale.Fit,
    )
}
