package id.alignment.gray.screens.home

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import id.alignment.gray.App
import id.alignment.gray.screens.connection
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.json
import id.alignment.gray.wire.obj
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.jsonObject

private const val LAST = $$"""cd "${GRAY_HOME:-$HOME/.gray}/sessions" || exit 0
for id in "$@"; do printf '%s\t' "$id"; tail -c 262144 "$id.jsonl" 2>/dev/null | grep -a '"role":"assistant"' | grep -a '"type":"text"' | tail -n 1 | head -c 200000; echo; done"""

class ActivityScreen(private val wire: Wire) : Screen() {
    private val answers = mutableStateMapOf<String, String>()
    private val peeks = mutableStateMapOf<String, Chat>()

    private fun chat(id: String) = Tabs.of(wire).all.find { it.session == id }?.screen?.chat ?: peeks[id]

    override fun gone() {
        peeks.values.forEach { it.leave() }
        peeks.clear()
    }

    private fun peek(ids: List<String>, shelf: Shelf) {
        (peeks.keys - ids.toSet()).forEach { peeks.remove(it)?.leave() }
        ids.filter { chat(it) == null }.take(maxOf(0, 3 - peeks.size)).forEach { id ->
            peeks[id] = Chat(wire, App.scope, id, shelf.chats?.find { it.id == id }?.cwd)
        }
    }

    private suspend fun recall(ids: List<String>) {
        val want = ids.filter { it !in answers && chat(it) == null }
        if (want.isEmpty() || wire.looking || !wire.ready) return
        val out = try {
            wire.run(null, "sh", "-c", LAST, "sh", *want.toTypedArray(), seconds = 20).out
        } catch (_: Trouble) {
            return
        }
        answers += withContext(Dispatchers.Default) {
            out.lineSequence().mapNotNull { line ->
                val row = runCatching { json.parseToJsonElement(line.substringAfter('\t')).jsonObject }.getOrNull()
                val said = row?.obj("message")?.objects("content")?.lastOrNull { it.text("type") == "text" }?.text("text")
                said?.let { line.substringBefore('\t') to it }
            }.toMap()
        }
    }

    @Composable
    override fun Show() {
        val shelf = Shelf.of(wire)
        val tabs = Tabs.of(wire)
        val nav = nav
        val asking = wire.asking.sorted()
        val finished = shelf.unread.filter { id -> id !in wire.asking && id !in wire.working && shelf.chats?.any { it.id == id } == true }.asReversed()
        val working = (wire.working - wire.asking).sorted()
        LaunchedEffect(asking, working, wire.ready) { peek(asking + working, shelf) }
        LaunchedEffect(finished, wire.ready) { recall(finished.take(30)) }
        fun open(id: String) {
            val chat = shelf.chats?.find { it.id == id }
            peeks.remove(id)?.leave()
            tabs.open(nav, id, chat?.cwd, chat?.title ?: "Untitled")
        }
        Column(Modifier.fillMaxSize().background(shade.page)) {
            Bar("Activity", nav::back, connection(wire.link))
            LazyColumn(contentPadding = WindowInsets.navigationBars.asPaddingValues()) {
                if (asking.isNotEmpty()) item("w") { Heading("Waiting for you", color = shade.warn) }
                items(asking, { "a$it" }) { id ->
                    val chat = chat(id)
                    val ask = chat?.items?.lastOrNull { it is Item.Ask } as? Item.Ask
                    Entry(shelf, id, { open(id) }) {
                        val draw = HomeDoors.question
                        when {
                            ask == null -> Unit
                            draw != null && !wire.looking -> draw(chat, ask)
                            else -> ask.row.objects("questions").forEach { q -> q.text("question")?.let { Words(it) } }
                        }
                    }
                }
                if (finished.isNotEmpty()) item("f") { Heading("Finished") }
                items(finished, { "f$it" }) { id ->
                    val said = chat(id)?.items?.lastOrNull { it is Item.Text }?.let { (it as Item.Text).text } ?: answers[id]
                    Entry(shelf, id, { open(id) }) {
                        said?.trim()?.substringBefore("\n\n")?.trim()?.ifEmpty { null }?.let { Words(plain(it), lines = 8) }
                    }
                }
                if (working.isNotEmpty()) item("d") { Heading("Working") }
                items(working, { "d$it" }) { id ->
                    val step = chat(id)?.items?.lastOrNull { it is Item.Tool || it is Item.Text && it.text.isNotBlank() }
                    Entry(shelf, id, { open(id) }) {
                        val doing = when (step) {
                            is Item.Tool -> doing(step)
                            is Item.Text -> plain(step.text.trim().lineSequence().first())
                            else -> null
                        }
                        doing?.let { Words(it, Modifier.shimmer(true), color = shade.mute, lines = 1) }
                    }
                }
                if (asking.isEmpty() && finished.isEmpty() && working.isEmpty()) item {
                    Empty("Nothing is waiting", "Chats that need you or have finished appear here.") {
                        if (!wire.looking) TextButton("New chat", tone = Tone.Main) { tabs.fresh(nav) }
                    }
                }
            }
        }
    }
}

private fun plain(text: String) = text.replace(Regex("\\[([^]]+)]\\([^)]*\\)"), "$1").replace(Regex("(\\*\\*|`)"), "")
    .replace(Regex("(?m)^#+ "), "")

private fun doing(tool: Item.Tool): String {
    val args = tool.args
    val about = listOf("description", "activity", "path", "file_path", "command", "query", "url").firstNotNullOfOrNull { args?.text(it) }
    return listOfNotNull(tool.name, about?.lineSequence()?.firstOrNull()).joinToString(" ")
}

@Composable
private fun Entry(shelf: Shelf, id: String, onOpen: () -> Unit, body: @Composable ColumnScope.() -> Unit) {
    val chat = shelf.chats?.find { it.id == id }
    Column(Modifier.fillMaxWidth().clickable(onClick = onOpen).padding(18.dp, 11.dp), Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Words(chat?.title ?: "Untitled", style = type.strong, lines = 1)
                Words(listOfNotNull(shelf.place(chat?.cwd), chat?.at?.let(::clock)).joinToString(", "), style = type.small, color = shade.mute, lines = 1)
            }
            Glyph(Icons.ChevronRight, color = shade.mute, size = 18.dp)
        }
        body()
    }
}
