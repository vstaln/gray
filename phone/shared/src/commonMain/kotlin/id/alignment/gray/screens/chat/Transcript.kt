package id.alignment.gray.screens.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import id.alignment.gray.screens.chat.transcript.AgentSheet
import id.alignment.gray.screens.chat.transcript.Find
import id.alignment.gray.screens.chat.transcript.FindBar
import id.alignment.gray.screens.chat.transcript.Folds
import id.alignment.gray.screens.chat.transcript.FootLine
import id.alignment.gray.screens.chat.transcript.GroupLine
import id.alignment.gray.screens.chat.transcript.HeadLine
import id.alignment.gray.screens.chat.transcript.Hit
import id.alignment.gray.screens.chat.transcript.JobsLine
import id.alignment.gray.screens.chat.transcript.JobsScreen
import id.alignment.gray.screens.chat.transcript.Marked
import id.alignment.gray.screens.chat.transcript.MessageSheet
import id.alignment.gray.screens.chat.transcript.NoteLine
import id.alignment.gray.screens.chat.transcript.Reading
import id.alignment.gray.screens.chat.transcript.RestoreSheet
import id.alignment.gray.screens.chat.transcript.Row as Line
import id.alignment.gray.screens.chat.transcript.Spin
import id.alignment.gray.screens.chat.transcript.StepBody
import id.alignment.gray.screens.chat.transcript.StepLine
import id.alignment.gray.screens.chat.transcript.Steps
import id.alignment.gray.screens.chat.transcript.SubagentLine
import id.alignment.gray.screens.chat.transcript.Telling
import id.alignment.gray.screens.chat.transcript.Turn
import id.alignment.gray.screens.chat.transcript.UndoSheet
import id.alignment.gray.screens.chat.transcript.Undoing
import id.alignment.gray.screens.chat.transcript.UserLine
import id.alignment.gray.screens.chat.transcript.View
import id.alignment.gray.screens.chat.transcript.connection
import id.alignment.gray.screens.chat.transcript.turns
import id.alignment.gray.screens.home.title
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.Panel
import id.alignment.gray.wire.Trouble
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Stable
private class Page(val chat: Chat) {
    val scroll = LazyListState()
    var folds by mutableStateOf(Folds())
    var turns by mutableStateOf<List<Turn>>(emptyList())
        private set
    var rows by mutableStateOf<List<Line>?>(null)
        private set
    private var hold: Pair<String, Int>? = null
    private var sent: String? = null
    val end by derivedStateOf { scroll.firstVisibleItemIndex == 0 && scroll.firstVisibleItemScrollOffset < 12 }

    suspend fun follow() = snapshotFlow { View(chat.items.toList(), chat.running, folds, Steps(Reading.thinking, Reading.tools)) }.conflate().collect { view ->
        val old = turns
        val (made, all) = withContext(Dispatchers.Default) {
            val made = turns(view, old)
            made to made.flatMap { it.rows }.distinctBy { it.key }.asReversed()
        }
        val was = rows?.firstOrNull()
        val moved = was?.key != all.firstOrNull()?.key
        val mine = (view.items.lastOrNull() as? Item.User)?.takeIf { it.waiting }?.key
        val asked = mine != null && mine != sent
        val stay = end
        val next = scroll.layoutInfo.visibleItemsInfo.takeIf { !stay && moved && was is Line.Head && it.firstOrNull()?.key == was.key }?.getOrNull(1)
        val held = if (view.folds === folds) hold.also { hold = null } else null
        val kept = held ?: next?.let { it.key as String to it.offset }
        sent = mine ?: sent
        turns = made
        rows = all
        val at = kept?.let { (key) -> all.indexOfFirst { it.key == key } } ?: -1
        if (asked || held == null && stay && moved) scroll.requestScrollToItem(0)
        else if (kept != null && at >= 0) scroll.requestScrollToItem(at, -kept.second)
    }

    private fun keep(key: String) {
        hold = scroll.layoutInfo.visibleItemsInfo.find { it.key == key }?.let { key to it.offset }
    }

    fun turn(row: Line.Head) {
        keep(row.key)
        folds = folds.copy(turns = folds.turns + (row.key to !row.open))
    }

    fun group(row: Line.Group) {
        keep(row.key)
        folds = folds.copy(groups = folds.groups + (row.key.drop(1) to !row.open))
    }

    fun step(row: Line.Step) {
        keep(row.key)
        folds = folds.copy(items = folds.items + (row.key to !row.open))
    }

    fun whole(row: Line.Body) {
        val key = row.item.key
        folds = folds.copy(whole = if (row.whole) folds.whole - key else folds.whole + key)
    }

    suspend fun show(hit: Hit) {
        folds = folds.copy(
            folds.turns + (hit.turn to true), hit.group?.let { folds.groups + (it.drop(1) to true) } ?: folds.groups,
            if (hit.row == hit.item) folds.items else folds.items + (hit.item to true), folds.whole + hit.item,
        )
        val at = snapshotFlow { rows.orEmpty().indexOfFirst { it.key == hit.row } }.first { it >= 0 }
        delay(50)
        scroll.scrollToItem(at, -(scroll.layoutInfo.viewportSize.height * 0.4f).roundToInt())
    }

    suspend fun older() = snapshotFlow {
        val last = scroll.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0
        Pair(chat.live && chat.earlier > 0 && rows != null && last >= rows.orEmpty().size - 6, chat.earlier)
    }.collect { (near) ->
        while (near && chat.live && chat.earlier > 0) {
            try {
                chat.older()
                break
            } catch (_: Trouble) {
                delay(3000)
            }
        }
    }
}

@Composable
fun Transcript(chat: Chat, draft: Draft, modifier: Modifier = Modifier) {
    val page = remember(chat) { Page(chat) }
    val scope = rememberCoroutineScope()
    val undo = remember(chat, draft) { Undoing(chat, draft, scope) }
    val find = remember(chat) { Find() }
    var picked by remember(chat) { mutableStateOf<Item.User?>(null) }
    val nav = nav
    LaunchedEffect(page) { page.follow() }
    LaunchedEffect(page) { page.older() }
    LaunchedEffect(chat, chat.live) {
        while (chat.live) {
            try {
                if (chat.wire.visible) chat.look()
            } catch (_: Trouble) {
            }
            delay(1500)
        }
    }
    LaunchedEffect(chat.panel) {
        if (chat.panel == Panel.Jobs) {
            chat.panel = null
            nav.push(JobsScreen(chat))
        }
    }
    val board = LocalClipboard.current
    CompositionLocalProvider(LocalClipboard provides remember(board) { Telling(board) }) {
        Column(modifier.fillMaxWidth()) {
            val finding = chat.panel == Panel.Find
            if (finding) {
                FindBar(find, { page.turns }) {
                    chat.panel = null
                    find.query = ""
                    find.hits = emptyList()
                }
                val here = find.here
                LaunchedEffect(here?.first?.row, here?.second) { here?.first?.let { page.show(it) } }
            }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                Rows(page, if (finding) find else null) { picked = it }
                if (!page.end) Latest(Modifier.align(Alignment.BottomCenter)) { scope.launch { page.scroll.scrollToItem(0) } }
            }
            connection(chat)?.let { Words(it, Modifier.padding(18.dp, 8.dp), type.small, shade.warn) }
            SubagentLine(chat)
            JobsLine(chat)
        }
    }
    when (chat.panel) {
        Panel.Agents -> AgentSheet(chat) { chat.panel = null }
        Panel.Undo -> UndoSheet(chat, { chat.panel = null }) {
            chat.panel = null
            undo.start(it)
        }
        else -> {}
    }
    if (undo.files.isNotEmpty()) RestoreSheet(undo)
    picked?.let { item ->
        MessageSheet(chat, item, { picked = null }, {
            picked = null
            if (item.text.isNotBlank()) draft.add(item.text)
            draft.files += item.files.filter { it !in draft.files }
        }) {
            picked = null
            undo.start(item)
        }
    }
}

@Composable
private fun Latest(modifier: Modifier, onClick: () -> Unit) = Row(
    modifier.padding(bottom = 10.dp).clip(corner).background(shade.frame).border(1.dp, shade.line, corner)
        .clickable(role = Role.Button, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 16.dp),
    Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
) {
    Glyph(Icons.ArrowDown, size = 16.dp)
    Words("Latest", style = type.small)
}

@Composable
private fun Rows(page: Page, find: Find?, onHold: (Item.User) -> Unit) {
    val chat = page.chat
    val rows = page.rows
    if (rows.isNullOrEmpty()) {
        Box(Modifier.fillMaxSize(), Alignment.Center) {
            when {
                chat.loaded -> {}
                chat.trouble != null -> Empty("This chat could not be opened") { TextButton("Try again") { chat.retry() } }
                !chat.wire.ready -> Empty("Not connected to ${title(chat.wire)}") { TextButton("Try again") { chat.retry() } }
                else -> Spin()
            }
        }
        return
    }
    LazyColumn(
        Modifier.fillMaxSize(), page.scroll, PaddingValues(18.dp, 14.dp), reverseLayout = true, verticalArrangement = Arrangement.Top,
    ) {
        items(rows, { it.key }, { it::class }) { row -> Shown(page, row, find, onHold) }
        if (chat.earlier > 0) item("earlier") { Box(Modifier.fillMaxWidth().padding(16.dp), Alignment.Center) { Spin() } }
    }
}

@Composable
private fun Shown(page: Page, row: Line, find: Find?, onHold: (Item.User) -> Unit) = Box(Modifier.fillMaxWidth().padding(top = row.gap.dp)) {
    val chat = page.chat
    val lit = remember(find, row.key) { derivedStateOf { find?.lit(row.key) } }.value
    when (row) {
        is Line.Head -> HeadLine(row, chat.since) { page.turn(row) }
        is Line.Group -> GroupLine(chat, row) { page.group(row) }
        is Line.Step -> Box(Modifier.padding(start = if (row.inset) 24.dp else 0.dp)) { StepLine(row) { page.step(row) } }
        is Line.Body -> Box(Modifier.padding(start = if (row.inset) 24.dp else 0.dp)) { StepBody(chat, row, lit) { page.whole(row) } }
        is Line.Said -> UserLine(chat, row.item, lit) { onHold(row.item) }
        is Line.Piece -> SelectionContainer(Modifier.padding(start = if (row.inset) 24.dp else 0.dp)) {
            Marked(row.text, Modifier.fillMaxWidth(), row.live, if (row.mute) shade.mute else shade.text, lit)
        }
        is Line.Note -> NoteLine(row.item, lit)
        is Line.Foot -> FootLine(chat, row)
    }
}
