package id.alignment.gray.screens.chat.transcript

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import id.alignment.gray.screens.chat.Draft
import id.alignment.gray.screens.home.Flash
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Sheet
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.list
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.row
import id.alignment.gray.wire.text
import id.alignment.gray.wire.textRow
import id.alignment.gray.wire.texts
import id.alignment.gray.wire.unmarked
import id.alignment.gray.wire.yes
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.put

class Touched(val path: String, val edited: Boolean) {
    var picked by mutableStateOf(!edited)
}

class Undoing(private val chat: Chat, private val draft: Draft, private val scope: CoroutineScope) {
    private class Sent(val item: Item.User, val text: String, val skip: Int)

    private var sent: Sent? = null
    var files by mutableStateOf<List<Touched>>(emptyList())
        private set
    var busy by mutableStateOf(false)
        private set

    fun start(item: Item.User) = act {
        if (chat.running) throw Trouble("Stop the current turn first.")
        val mine = chat.items.filterIsInstance<Item.User>()
        val later = mine.drop(mine.indexOfFirst { it.key == item.key } + 1).count { it.text.trim() == item.text.trim() && it.files.size == item.files.size }
        val past = chat.request(textRow("history")).objects("items").filter { it.text("kind") == "user" }
        val same = past.indices.filter { at ->
            val files = past[at].texts("attachments").size
            files == item.files.size && unmarked(past[at].text("text").orEmpty(), files).trim() == item.text.trim()
        }
        val at = same.getOrNull(same.lastIndex - later) ?: throw Trouble("This message is no longer in the chat.")
        val text = past[at].text("text").orEmpty()
        sent = Sent(item, text, past.drop(at + 1).count { it.text("text").orEmpty().trim() == text.trim() })
        rewind(null)
    }

    fun finish(restore: Boolean) = act { rewind(if (restore) files.filter { it.picked }.map { it.path } else emptyList()) }

    fun cancel() {
        files = emptyList()
        sent = null
    }

    private fun act(work: suspend () -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                work()
            } catch (why: Trouble) {
                cancel()
                chat.trouble = why.message
            } finally {
                busy = false
            }
        }
    }

    private suspend fun rewind(paths: List<String>?) {
        val mine = sent ?: return
        val said = chat.request(row {
            put("type", "rewind")
            put("text", mine.text)
            put("skip", mine.skip)
            paths?.let { list -> put("files", JsonArray(list.map(::JsonPrimitive))) }
        })
        if ("rewound" in said && !said.yes("rewound")) {
            files = said.objects("files").map { Touched(it.text("path").orEmpty(), it.yes("edited")) }
            return
        }
        cancel()
        draft.add(mine.item.text)
        draft.files += mine.item.files.filter { it !in draft.files }
        tell(said)
        chat.reread(chat.request(textRow("history")).objects("items"))
        chat.ask()
    }

    private fun tell(said: JsonObject) {
        val count = said.list("restored").size
        val failed = said.text("restore_error").orEmpty()
        if (failed.isNotEmpty()) chat.trouble = "The files were not restored: $failed"
        else Flash.show(if (count > 0) "$count file${if (count == 1) "" else "s"} restored" else "Undone")
    }
}

@Composable
fun RestoreSheet(undo: Undoing) = Sheet(undo::cancel) {
    Words("Restore files too?", Modifier.padding(horizontal = 20.dp), type.title)
    LazyColumn(Modifier.weight(1f, false).padding(vertical = 10.dp)) {
        items(undo.files) { file ->
            Row(
                Modifier.fillMaxWidth().toggleable(file.picked, role = Role.Checkbox) { file.picked = it }.heightIn(min = 48.dp).padding(20.dp, 6.dp),
                Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
            ) {
                Box(Modifier.size(20.dp).border(1.5.dp, if (file.picked) shade.accent else shade.tick, corner), Alignment.Center) {
                    if (file.picked) Glyph(Icons.Check, color = shade.accent, size = 14.dp)
                }
                Column(Modifier.weight(1f)) {
                    Words(file.path, style = type.code, lines = 2)
                    if (file.edited) Words("Also changed elsewhere", style = type.small, color = shade.warn)
                }
            }
        }
    }
    val count = undo.files.count { it.picked }
    FlowRow(Modifier.fillMaxWidth().padding(20.dp, 8.dp, 20.dp, 20.dp), Arrangement.spacedBy(10.dp, Alignment.End), Arrangement.spacedBy(8.dp)) {
        TextButton("Cancel", tone = Tone.Quiet, enabled = !undo.busy, onClick = undo::cancel)
        TextButton("Messages only", enabled = !undo.busy) { undo.finish(false) }
        TextButton("Restore $count file${if (count == 1) "" else "s"}", tone = Tone.Main, enabled = count > 0 && !undo.busy) { undo.finish(true) }
    }
}

@Composable
fun UndoSheet(chat: Chat, onClose: () -> Unit, onPick: (Item.User) -> Unit) = Sheet(onClose) {
    val mine = remember { chat.items.filterIsInstance<Item.User>().filter { !it.waiting }.asReversed() }
    Words("Undo to", Modifier.padding(horizontal = 20.dp), type.title)
    if (mine.isEmpty()) Empty("No messages yet")
    LazyColumn(Modifier.padding(vertical = 10.dp)) {
        items(mine, { it.key }) { item ->
            ListRow(firstLine(item.text).ifEmpty { item.files.joinToString { base(it) } }, icon = Icons.Undo) { onPick(item) }
        }
    }
}

@Composable
fun MessageSheet(chat: Chat, item: Item.User, onClose: () -> Unit, onEdit: () -> Unit, onUndo: () -> Unit) = Sheet(onClose) {
    val copy = copier()
    val slash = item.text.startsWith("/") && item.files.isEmpty()
    var known by remember { mutableStateOf<Boolean?>(if (slash) null else false) }
    LaunchedEffect(item.key) {
        if (known == null) known = try {
            val name = item.text.drop(1).trim().substringBefore(' ').substringBefore('\n')
            chat.wire.query(chat.cwd ?: chat.wire.home ?: "/", true, textRow("list_commands")).firstOrNull()?.objects("commands").orEmpty()
                .any { it.text("name")?.removePrefix("/") == name || name in it.texts("aliases").map { alias -> alias.removePrefix("/") } }
        } catch (_: Trouble) {
            true
        }
    }
    if (item.text.isNotBlank()) SelectionContainer(Modifier.heightIn(max = 260.dp).verticalScroll(rememberScrollState()).padding(20.dp, 4.dp, 20.dp, 14.dp)) {
        Words(item.text.trim())
    }
    if (item.text.isNotBlank()) ListRow("Copy", icon = Icons.Copy) { copy(item.text.trim()); onClose() }
    if (!chat.wire.looking) {
        ListRow("Edit", icon = Icons.Compose, onClick = onEdit)
        if (known == false && !item.waiting && chat.held == null && chat.agent == null) ListRow("Undo to here", icon = Icons.Undo, onClick = onUndo)
    }
}
