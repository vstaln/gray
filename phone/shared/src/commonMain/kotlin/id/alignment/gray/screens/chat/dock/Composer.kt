package id.alignment.gray.screens.chat.dock

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import coil3.compose.AsyncImage
import id.alignment.gray.Back
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.texts
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.put

@Composable
fun Composer(seat: Seat, modifier: Modifier = Modifier) {
    val nav = nav
    val draft = seat.draft
    val focus = remember { FocusRequester() }
    val typing by remember(seat) { derivedStateOf { draft.text.isNotEmpty() } }
    val full by remember(seat) {
        derivedStateOf { draft.text.isNotBlank() || draft.files.isNotEmpty() || draft.notes.isNotEmpty() || seat.sending.isNotEmpty() }
    }
    val hints = remember(seat) { Hints(seat) }
    LaunchedEffect(hints) { hints.follow() }
    Back(hints.open) { hints.close() }
    LaunchedEffect(seat, typing) { if (typing) seat.start() }
    LaunchedEffect(seat) {
        snapshotFlow { draft.text }.collectLatest {
            delay(300)
            seat.keep()
        }
    }
    val send = {
        val pick = hints.exact()
        if (pick != null) hints.take(pick) else seat.submit(nav::push, nav::back)
    }
    Column(modifier) {
        Suggestions(hints)
        Column(Modifier.padding(10.dp, 6.dp, 10.dp, 8.dp).clip(corner).background(shade.frame)) {
            Attached(seat)
            BasicTextField(
                draft.input,
                Modifier.fillMaxWidth().focusRequester(focus).pasted(seat::attach)
                    .semantics { contentDescription = "Message" }
                    .onPreviewKeyEvent { key ->
                        when {
                            key.type != KeyEventType.KeyDown || !key.hard -> false
                            key.key == Key.Enter && !key.isShiftPressed -> {
                                send()
                                true
                            }
                            else -> hints.press(key.key)
                        }
                    },
                inputTransformation = { if (!seat.stirred && toString() != originalText.toString()) seat.stirred = true },
                textStyle = type.body.copy(color = shade.text),
                cursorBrush = SolidColor(shade.accent),
                keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
                lineLimits = TextFieldLineLimits.MultiLine(1, 8),
                decorator = { inner ->
                    Box(Modifier.padding(14.dp, 12.dp, 14.dp, 6.dp)) {
                        if (!typing) Words(if (seat.blank) "Ask Gray" else "Message", color = shade.mute, lines = 1)
                        inner()
                    }
                },
            )
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                if (seat.talk?.subagent != true) {
                    IconButton(Icons.Plus, "Attach", color = shade.mute) { seat.page = Page.Attach }
                    Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                        ModelChip(seat, Modifier.weight(1f, false))
                        EffortChip(seat)
                        LimitsChip(seat)
                    }
                } else Spacer(Modifier.weight(1f))
                if (seat.running && !full) IconButton(Icons.Square, "Stop") { seat.talk?.stop() }
                else IconButton(Icons.ArrowUp, "Send", enabled = full && !seat.busy, onClick = send)
            }
        }
    }
}

class Hint(val name: String, val about: String, val put: String)

@Stable
class Hints(private val seat: Seat) {
    var rows by mutableStateOf<List<Hint>>(emptyList())
        private set
    var said by mutableStateOf<String?>(null)
        private set
    var at by mutableIntStateOf(0)
        private set
    private var names: List<String>? = null
    private var folder: String? = null
    private val field get() = seat.draft.input
    val open get() = rows.isNotEmpty()

    private fun word(): String? {
        val text = field.text
        val end = field.selection.max
        if (!field.selection.collapsed) return null
        if (text.startsWith("/") && text.none { it.isWhitespace() }) return text.toString()
        return seat.draft.token()?.let { text.substring(it, end) }
    }

    suspend fun follow() = snapshotFlow { word() to seat.stock.commands }.collectLatest { (word, commands) ->
        at = 0
        when {
            word == null -> {
                rows = emptyList()
                said = null
                names = null
            }
            word.startsWith("/") -> {
                val slashed = word.drop(1)
                if ('/' in slashed) {
                    rows = emptyList()
                    said = null
                    return@collectLatest
                }
                show(commands.isEmpty(), withContext(Dispatchers.Default) {
                    ranked(commands, slashed, 30) { it.first }.map { Hint("/${it.first}", it.second, "/${it.first} ") }
                })
                if (commands.isEmpty()) seat.stock.learn(seat.cwd)
            }
            else -> {
                if (folder != seat.cwd) names = null
                val all = names ?: try {
                    seat.wire.serve("names") { put("cwd", seat.cwd) }.texts("names")
                } catch (why: Trouble) {
                    rows = emptyList()
                    said = why.message
                    return@collectLatest
                }
                names = all
                folder = seat.cwd
                show(false, withContext(Dispatchers.Default) {
                    ranked(all, word.drop(1), 30) { it }.map { Hint(it.trimEnd('/').substringAfterLast('/'), it, it) }
                })
            }
        }
    }

    private fun show(waiting: Boolean, found: List<Hint>) {
        rows = found
        said = when {
            waiting -> "Slash commands appear here once a session has started."
            found.isEmpty() -> "Nothing matches"
            else -> null
        }
    }

    fun take(hint: Hint) {
        if (hint.put.startsWith("/") && hint.name.startsWith("/")) seat.draft.text = hint.put else seat.mention(hint.put)
        rows = emptyList()
    }

    fun close() {
        rows = emptyList()
    }

    fun exact(): Hint? {
        val text = seat.draft.text
        if (!open || !text.startsWith("/") || rows.any { it.name == text.trim() }) return null
        return rows.getOrNull(at)
    }

    fun press(key: Key): Boolean {
        if (!open) return false
        when (key) {
            Key.DirectionDown -> at = (at + 1) % rows.size
            Key.DirectionUp -> at = (at + rows.size - 1) % rows.size
            Key.Tab -> rows.getOrNull(at)?.let(::take)
            Key.Escape -> close()
            else -> return false
        }
        return true
    }
}

@Composable
private fun Suggestions(hints: Hints) {
    val rows = hints.rows
    if (rows.isEmpty()) {
        hints.said?.let { Words(it, Modifier.fillMaxWidth().padding(18.dp, 10.dp), type.small, shade.mute) }
        return
    }
    val list = rememberLazyListState()
    LaunchedEffect(rows, hints.at) { list.scrollToItem(hints.at) }
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 240.dp), list) {
        itemsIndexed(rows) { at, row -> ListRow(row.name, under = row.about.takeIf { it != row.name }, picked = at == hints.at) { hints.take(row) } }
    }
}

@Composable
private fun Attached(seat: Seat) {
    val draft = seat.draft
    if (draft.files.isEmpty() && draft.notes.isEmpty() && seat.sending.isEmpty()) return
    var shown by remember { mutableStateOf<String?>(null) }
    FlowRow(Modifier.fillMaxWidth().padding(12.dp, 12.dp, 12.dp, 0.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
        draft.notes.toList().forEach { note -> Tag(note.label, onDrop = { draft.notes -= note }) }
        draft.files.toList().forEach { path ->
            val name = path.substringAfterLast('/')
            if (picture(path)) Thumb(seat, path, name, { shown = path }) { draft.files -= path }
            else Tag(name, onDrop = { draft.files -= path })
        }
        seat.sending.toList().forEach { item ->
            val wrong = item.wrong
            Tag(
                item.file.name,
                if (wrong != null) "$wrong Tap to try again." else "Sending ${(item.share * 100).toInt()}%",
                wrong != null, if (wrong != null) ({ seat.again(item) }) else null,
            ) { seat.drop(item) }
        }
    }
    shown?.let { path -> Lens(path.substringAfterLast('/'), rememberBytes(seat, path)) { shown = null } }
}

@Composable
private fun Tag(title: String, under: String? = null, bad: Boolean = false, onClick: (() -> Unit)? = null, onDrop: () -> Unit) = Row(
    Modifier.clip(corner).background(shade.pick).clickable(onClick != null) { onClick?.invoke() }.padding(start = 12.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Column(Modifier.widthIn(max = 220.dp)) {
        Words(title, style = type.small, lines = 1)
        under?.let { Words(it, style = type.small, color = if (bad) shade.del else shade.mute, lines = 2) }
    }
    IconButton(Icons.Close, "Remove $title", color = shade.mute, onClick = onDrop)
}

@Composable
private fun rememberBytes(seat: Seat, path: String): ByteArray? {
    LaunchedEffect(path) {
        if (path !in seat.seen) runCatching { seat.wire.load(path) }.getOrNull()?.let { seat.seen[path] = it }
    }
    return seat.seen[path]
}

@Composable
private fun Thumb(seat: Seat, path: String, name: String, onOpen: () -> Unit, onDrop: () -> Unit) = Row {
    val bytes = rememberBytes(seat, path)
    Box(
        Modifier.size(56.dp).clip(corner).background(shade.pick).clickable(onClickLabel = "Open", onClick = onOpen).semantics { contentDescription = name },
        Alignment.Center,
    ) {
        if (bytes == null) Glyph(Icons.Image, color = shade.mute)
        else AsyncImage(bytes, null, Modifier.size(56.dp), contentScale = ContentScale.Crop)
    }
    IconButton(Icons.Close, "Remove", color = shade.mute, onClick = onDrop)
}

@Composable
private fun Lens(name: String, bytes: ByteArray?, onClose: () -> Unit) = Dialog(onClose, DialogProperties(usePlatformDefaultWidth = false)) {
    var zoom by remember { mutableFloatStateOf(1f) }
    var slide by remember { mutableStateOf(Offset.Zero) }
    Box(Modifier.fillMaxSize().background(shade.page), Alignment.Center) {
        if (bytes == null) Busy("Loading picture")
        else AsyncImage(
            bytes, name,
            Modifier.fillMaxSize().pointerInput(Unit) {
                detectTransformGestures { _, pan, by, _ ->
                    zoom = (zoom * by).coerceIn(1f, 8f)
                    slide = if (zoom == 1f) Offset.Zero else slide + pan
                }
            }.graphicsLayer {
                scaleX = zoom
                scaleY = zoom
                translationX = slide.x
                translationY = slide.y
            },
            contentScale = ContentScale.Fit,
        )
        IconButton(Icons.Close, "Close", Modifier.align(Alignment.TopEnd).safeDrawingPadding(), onClick = onClose)
    }
}

@Composable
fun Tray(seat: Seat) {
    val talk = seat.talk ?: return
    val waiting = talk.waiting
    if (waiting.isEmpty()) return
    Column(Modifier.fillMaxWidth().padding(horizontal = 10.dp).heightIn(max = 290.dp).verticalScroll(rememberScrollState())) {
        waiting.forEach { item -> key(item.key) { Queued(seat, talk, item) } }
    }
}

@Composable
private fun Queued(seat: Seat, talk: Talk, item: Waiting) = Column(Modifier.fillMaxWidth().padding(8.dp, 4.dp)) {
    val count = when (val n = item.files.size) {
        0 -> null
        1 -> "1 file"
        else -> "$n files"
    }
    val held = talk.held != null || talk.subagent
    Words(listOfNotNull(item.text.trim().lineSequence().first().ifEmpty { null }, count).joinToString(" · "), lines = 1)
    Row(verticalAlignment = Alignment.CenterVertically) {
        val able = item.plain && !item.gone && seat.running && !held
        val next = item.state == "Next step"
        val hint = if (next) "Hold until this turn is done" else "Send with the next step"
        Box(
            Modifier.weight(1f).heightIn(min = 48.dp).clip(corner).clickable(able, hint, Role.Button) { talk.defer(item.key) },
            Alignment.CenterStart,
        ) { Words(item.state, style = type.small, color = if (able) shade.text else shade.mute) }
        if (!item.gone && !seat.wire.looking) {
            if (seat.running && !held) IconButton(Icons.ArrowUp, "Interrupt and send now", color = shade.mute) { talk.jump(item.key) }
            IconButton(Icons.Compose, "Edit", color = shade.mute) { talk.recall(item.key, true) }
            IconButton(Icons.Close, "Remove", color = shade.mute) { talk.recall(item.key, false) }
        }
    }
}
