package id.alignment.gray.screens.work

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import id.alignment.gray.Back
import id.alignment.gray.screens.chat.Draft
import id.alignment.gray.screens.chat.Note
import id.alignment.gray.screens.connection
import id.alignment.gray.screens.home.Flash
import id.alignment.gray.screens.home.HomeDoors
import id.alignment.gray.screens.home.Tab
import id.alignment.gray.screens.home.Tabs
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.Field
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Look
import id.alignment.gray.ui.Nav
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.Sheet
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.here
import id.alignment.gray.wire.whom
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.put

private sealed interface Shown {
    val key: String

    class File(val file: Changed) : Shown { override val key = "f${file.id}" }
    class Gap(val hunk: Hunk) : Shown { override val key = "g${hunk.file.id}.${hunk.number}" }
    class Code(val row: Strip) : Shown { override val key = "r${row.hunk.file.id}.${row.hunk.number}.${row.at}" }
}

private class Picked(val from: Strip, val to: Strip) {
    val file get() = from.hunk.file
    private val at get() = file.rows.indexOf(from)..file.rows.indexOf(to)
    val range = at
    val lines get() = between(from, to)
    val quote get() = file.rows.subList(range.first, range.last + 1).joinToString("\n") { it.text }
}

private class Look(val files: List<Changed>, val top: String?, val text: String)

class ChangesScreen(private val wire: Wire, private val cwd: String, private val from: () -> String?, private val draft: Draft?) : Screen() {
    private var turn by mutableStateOf(false)
    private val looks = mutableStateMapOf<Boolean, Look>()
    private var branch by mutableStateOf<String?>(null)
    private var trouble by mutableStateOf<String?>(null)
    private var loading by mutableStateOf(false)
    private val folded = mutableStateMapOf<String, Boolean>()
    private var picked by mutableStateOf<Picked?>(null)
    private var writing by mutableStateOf(false)
    private var note by mutableStateOf("")
    private val list = LazyListState()

    private suspend fun load() {
        val turn = turn
        val from = if (turn) from() else null
        if (turn && from == null) {
            looks[true] = Look(emptyList(), null, "")
            return
        }
        loading = true
        try {
            val said = wire.serve("diff") { put("cwd", cwd); if (turn) put("from", from) }
            val text = said.text("diff").orEmpty()
            val same = looks[turn]?.text == text
            val made = if (same) null else Look(withContext(Dispatchers.Default) { parse(text) }, said.text("top"), text)
            branch = said.text("branch")
            if (made != null && picked == null) {
                made.files.filter { it.add + it.del > 2000 && it.path !in folded }.forEach { folded[it.path] = true }
                looks[turn] = made
            }
            trouble = null
        } catch (why: Trouble) {
            trouble = why.message
        } finally {
            loading = false
        }
    }

    private fun tap(row: Strip) {
        val now = picked
        val rows = row.hunk.file.rows
        picked = when {
            now == null || now.file !== row.hunk.file -> Picked(row, row)
            now.from === now.to && now.from === row -> null
            now.from !== now.to -> Picked(row, row)
            rows.indexOf(row) < rows.indexOf(now.from) -> Picked(row, now.from)
            else -> Picked(now.from, row)
        }
    }

    private fun keep() {
        val now = picked ?: return
        val text = note.trim()
        if (text.isNotEmpty() && draft != null) {
            draft.notes += Note(near(now.file.path, looks[turn]?.top, cwd), now.lines, now.quote, text)
            Flash.show("Comment added")
        }
        note = ""
        writing = false
        picked = null
    }

    @Composable
    override fun Show() {
        val nav = nav
        val scope = rememberCoroutineScope()
        var branches by remember { mutableStateOf(false) }
        LaunchedEffect(turn, from(), wire.ready, wire.working, picked == null) { if (wire.ready && !wire.looking && !wire.here && picked == null) load() }
        val look = looks[turn]
        val shown by remember(look) {
            derivedStateOf {
                look?.files.orEmpty().flatMap { file ->
                    val head: List<Shown> = listOf(Shown.File(file))
                    if (folded[file.path] == true) head else head + file.hunks.flatMapIndexed { n, hunk ->
                        (if (n > 0) listOf(Shown.Gap(hunk)) else emptyList()) + hunk.rows.map(Shown::Code)
                    }
                }
            }
        }
        Back(picked != null) { picked = null }
        Column(Modifier.fillMaxSize().background(shade.page)) {
            Bar("Changes", nav::back, connection(wire) ?: cwd.trimEnd('/').substringAfterLast('/')) {
                branch?.takeIf { !wire.looking }?.let { name ->
                    Row(
                        Modifier.weight(1f, false).clip(corner).clickable(role = Role.Button) { branches = true }.heightIn(min = 48.dp).padding(horizontal = 8.dp),
                        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
                    ) {
                        Glyph(Icons.Branch, size = 16.dp, color = shade.mute)
                        Words(name, Modifier.weight(1f, false), type.small, lines = 1)
                        Glyph(Icons.ChevronDown, size = 14.dp, color = shade.mute)
                    }
                }
                IconButton(Icons.Refresh, "Refresh", enabled = wire.ready && !wire.looking && !wire.here && !loading && picked == null) { scope.launch { load() } }
            }
            Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                listOf(false to "Uncommitted", true to "This turn").forEach { (which, label) ->
                    Box(
                        Modifier.clip(corner).selectable(turn == which, role = Role.Tab) { if (turn != which) { keep(); turn = which } }
                            .heightIn(min = 48.dp).padding(horizontal = 10.dp),
                        Alignment.Center,
                    ) { Words(label, style = type.strong, color = if (turn == which) shade.text else shade.mute, lines = 1) }
                }
                Spacer(Modifier.weight(1f))
                if (!look?.files.isNullOrEmpty()) Counts(look.files.sumOf { it.add }, look.files.sumOf { it.del }, Modifier.padding(end = 10.dp))
            }
            val why = trouble
            Box(Modifier.weight(1f).fillMaxWidth()) {
                when {
                    wire.looking -> Empty("This phone can only look at chats")
                    wire.here -> Empty("This phone has no git", "Changes and branches need git. Use a computer for them.")
                    look == null && why != null && wire.ready -> Empty("The changes could not be read", why) {
                        TextButton("Try again") { scope.launch { load() } }
                    }
                    look == null && !wire.ready -> Empty("Connecting to ${wire.whom}")
                    look == null -> Empty("Loading changes")
                    turn && from() == null -> Empty("No turn to compare", "This lists what a turn changed when this phone was in the chat as it began.")
                    look.files.isEmpty() -> Empty("No changes")
                    else -> Rows(shown, look, nav)
                }
            }
            picked?.let { now ->
                Row(
                    Modifier.fillMaxWidth().background(shade.frame).navigationBarsPadding().padding(start = 18.dp, end = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
                        Words(now.file.path.substringAfterLast('/') + ", " + now.lines, style = type.small, lines = 1)
                        if (now.from === now.to) Words("Tap another line to take in more", style = type.small, color = shade.mute, lines = 1)
                    }
                    if (draft != null) TextButton("Comment", tone = Tone.Quiet) { writing = true }
                    IconButton(Icons.Close, "Clear the selection") { picked = null }
                }
            }
        }
        if (writing) picked?.let { now ->
            Sheet({ if (note.isBlank()) picked = null; writing = false }, true) {
                val focus = remember { FocusRequester() }
                LaunchedEffect(Unit) { focus.requestFocus() }
                Column(Modifier.padding(18.dp, 0.dp, 18.dp, 14.dp).navigationBarsPadding().imePadding(), Arrangement.spacedBy(12.dp)) {
                    Words(now.file.path.substringAfterLast('/') + ", " + now.lines, style = type.small, color = shade.mute, lines = 1)
                    Field(note, { note = it }, "Comment", Modifier.fillMaxWidth().heightIn(max = 220.dp).focusRequester(focus), false, back = shade.page)
                    TextButton("Keep", Modifier.fillMaxWidth(), Tone.Main, note.isNotBlank(), ::keep)
                }
            }
        }
        if (branches) BranchSheet(wire, cwd, branch, { path -> Tabs.of(wire).fresh(nav, path) }, { scope.launch { load() } }) { branches = false }
    }

    @Composable
    private fun Rows(shown: List<Shown>, look: Look, nav: Nav) {
        val digits = remember(look) { look.files.maxOf { f -> f.rows.maxOfOrNull { maxOf(it.old, it.new) } ?: 0 }.toString().length }
        val shade = shade
        LazyColumn(Modifier.fillMaxSize(), list, if (picked == null) WindowInsets.navigationBars.asPaddingValues() else PaddingValues()) {
            items(shown, { it.key }, { it::class }) { one ->
                when (one) {
                    is Shown.File -> Head(one.file, folded[one.file.path] == true, { folded[one.file.path] = folded[one.file.path] != true }) {
                        if (one.file.state != "Deleted") nav.push(FileScreen(wire, cwd, near(one.file.path, look.top, cwd), null, draft))
                    }
                    is Shown.Gap -> Box(Modifier.fillMaxWidth().height(9.dp).padding(vertical = 4.dp).background(shade.line))
                    is Shown.Code -> {
                        val row = one.row
                        LaunchedEffect(row.hunk, shade, HomeDoors.highlight) { row.hunk.color(shade) }
                        val on = picked?.takeIf { it.file === row.hunk.file }?.let { row.hunk.file.rows.indexOf(row) in it.range } == true
                        StripRow(row, digits, on, draft != null) { tap(row) }
                    }
                }
            }
        }
    }
}

@Composable
fun Counts(add: Int, del: Int, modifier: Modifier = Modifier) = Row(
    modifier.clearAndSetSemantics { contentDescription = "$add added, $del removed" }, Arrangement.spacedBy(8.dp),
) {
    Words("+$add", style = type.small, color = shade.add, lines = 1)
    Words("−$del", style = type.small, color = shade.del, lines = 1)
}

@Composable
private fun Head(file: Changed, folded: Boolean, onFold: () -> Unit, onOpen: () -> Unit) = Row(
    Modifier.fillMaxWidth().padding(top = 8.dp).background(shade.frame)
        .combinedClickable(onClickLabel = if (folded) "Open" else "Fold", onLongClickLabel = "Show the file", onLongClick = onOpen, onClick = onFold)
        .heightIn(min = 48.dp).padding(start = 14.dp, end = 4.dp),
    Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
) {
    Glyph(if (folded) Icons.ChevronRight else Icons.ChevronDown, color = shade.mute, size = 16.dp)
    Column(Modifier.weight(1f).padding(vertical = 6.dp)) {
        PathWords(file.path, type.strong)
        file.state?.let { Words(it, style = type.small, color = shade.mute, lines = 1) }
    }
    Counts(file.add, file.del)
    IconButton(Icons.FileText, "Show the file", color = shade.mute, enabled = file.state != "Deleted", onClick = onOpen)
}

@Composable
private fun StripRow(row: Strip, digits: Int, on: Boolean, picks: Boolean, onTap: () -> Unit) {
    val back = when {
        on -> shade.pick
        row.side == Side.Add -> shade.addTint
        row.side == Side.Del -> shade.delTint
        else -> Color.Transparent
    }
    val said = when (row.side) { Side.Add -> "Added"; Side.Del -> "Removed"; Side.Same -> "Line" }
    Row(
        Modifier.fillMaxWidth().background(back).then(if (picks) Modifier.clickable(onClickLabel = "Select", onClick = onTap) else Modifier)
            .heightIn(min = 26.dp).semantics(true) { stateDescription = "$said ${row.number}"; selected = on },
    ) {
        Box(Modifier.width(3.dp).heightIn(min = 26.dp).background(when (row.side) { Side.Add -> shade.add; Side.Del -> shade.del; else -> Color.Transparent }))
        Words(
            "${row.number}".padStart(digits), Modifier.padding(start = 6.dp, end = 10.dp, top = 3.dp).clearAndSetSemantics {},
            type.code, if (on) shade.text else shade.mute, 1,
        )
        val ink = row.hunk.ink?.getOrNull(row.at)
        BasicText(ink ?: AnnotatedString(row.text), Modifier.weight(1f).padding(top = 3.dp, end = 10.dp, bottom = 3.dp), type.code.copy(color = shade.text))
    }
}

@Composable
fun PathWords(path: String, style: TextStyle, modifier: Modifier = Modifier, color: Color = shade.text) =
    BasicText(path, modifier, style.copy(color = color), overflow = TextOverflow.StartEllipsis, maxLines = 1, softWrap = false)
