package id.alignment.gray.screens.home

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import id.alignment.gray.screens.work.ChangesScreen
import id.alignment.gray.screens.work.FileScreen
import id.alignment.gray.screens.work.FilesScreen
import id.alignment.gray.screens.work.TerminalScreen
import id.alignment.gray.ui.Field
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Nav
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.text
import id.alignment.gray.wire.textRow
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.add

private const val GREP = $$"""if git -C "$1" rev-parse --show-toplevel >/dev/null 2>&1; then how=--untracked
elif [ "$1" = "$HOME" ] || [ "$1" = / ]; then exit 0
else how="--no-index --exclude-standard"; fi
git -C "$1" grep $how -n -z -I -F --no-color --no-column --no-heading --no-break --no-full-name $3 -e "$2" -- . 2>/dev/null |
tr '\000' '\001' | awk -F'\001' '{ if (++n[$1] > 5) next; print substr($0, 1, 900); if (++all >= 100) exit }'"""

private val hidden = setOf("new", "sessions", "update", "reload", "agentsmd", "help")

@Immutable
private data class Hit(val path: String, val line: Int, val text: String)

class SearchScreen(private val wire: Wire, private val cwd: String?) : Screen() {
    private var text by mutableStateOf("")
    private var hits by mutableStateOf<List<Hit>>(emptyList())
    private var seeking by mutableStateOf(false)

    private suspend fun seek(folder: String, query: String): List<Hit> {
        val small = if (query.any { it.isUpperCase() }) "" else "-i"
        val out = try {
            wire.run(null, "sh", "-c", GREP, "sh", folder, query, small, seconds = 20).out
        } catch (_: Trouble) {
            return emptyList()
        }
        return withContext(Dispatchers.Default) {
            out.lineSequence().mapNotNull { line ->
                val parts = line.split('\u0001', limit = 3)
                if (parts.size < 3) null else Hit(parts[0].removePrefix("./"), parts[1].toIntOrNull() ?: 1, parts[2].trim().take(200))
            }.toList()
        }
    }

    @Composable
    override fun Show() {
        val nav = nav
        val shelf = Shelf.of(wire)
        val tabs = Tabs.of(wire)
        val chat = tabs.current?.screen
        val folder = cwd ?: tabs.current?.folder
        val slashes = slashes(wire)
        val pages = HomeDoors.pages?.invoke(wire).orEmpty()
        val more = HomeDoors.commands?.invoke(chat).orEmpty()
        val focus = remember { FocusRequester() }
        LaunchedEffect(Unit) { if (text.isEmpty()) focus.requestFocus() }
        LaunchedEffect(text, folder, wire.ready) {
            val query = text.trim()
            if (query.length < 2 || folder == null || wire.looking || !wire.ready) {
                hits = emptyList()
                seeking = false
                return@LaunchedEffect
            }
            seeking = true
            delay(120)
            hits = seek(folder, query)
            seeking = false
        }
        val commands = commands(nav, tabs, folder, more, slashes)
        val chats = remember(shelf.chats, text) { match(shelf.chats.orEmpty(), text, { it.title }, { shelf.place(it.cwd).orEmpty() }).take(if (text.isBlank()) 8 else 200) }
        val doors = remember(pages, text) { match(pages, text, { it.name }) }
        val acts = remember(commands, text) { match(commands, text, { it.name }) }
        Column(Modifier.fillMaxSize().background(shade.page).imePadding()) {
            Row(
                Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                    .heightIn(min = 56.dp).padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(Icons.ChevronLeft, "Back") { nav.back() }
                Field(
                    text, { text = it }, "Search", Modifier.weight(1f).focusRequester(focus), back = shade.page,
                    keyboard = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search),
                )
                if (text.isNotEmpty()) IconButton(Icons.Close, "Clear") { text = "" }
            }
            LazyColumn(contentPadding = WindowInsets.navigationBars.asPaddingValues()) {
                if (chats.isNotEmpty()) item("chats") { Heading("Chats") }
                items(chats, { "chat ${it.id}" }) { ChatRow(shelf, it) { tabs.open(nav, it) } }
                if (doors.isNotEmpty()) item("pages") { Heading("Pages") }
                items(doors, { "page ${it.name}" }) { ListRow(it.name, icon = it.icon) { it.open(nav) } }
                if (acts.isNotEmpty()) item("commands") { Heading("Commands") }
                items(acts, { "command ${it.name}" }) { ListRow(it.name, icon = it.icon) { it.open(nav) } }
                if (hits.isNotEmpty()) item("files") { Heading("In files") }
                items(hits, { "hit ${it.path}:${it.line}" }) { hit ->
                    Column(
                        Modifier.fillMaxWidth().clickable { nav.push(FileScreen(wire, folder.orEmpty(), hit.path, hit.line, chat?.draft)) }
                            .heightIn(min = 52.dp).padding(18.dp, 8.dp),
                    ) {
                        Words(hit.text, style = type.code, lines = 1)
                        Words("${shelf.place(folder)}/${hit.path}:${hit.line}", style = type.small, color = shade.mute, lines = 1)
                    }
                }
                if (chats.isEmpty() && doors.isEmpty() && acts.isEmpty() && hits.isEmpty() && !seeking) item("none") {
                    Words("Nothing matches", Modifier.padding(18.dp, 14.dp), color = shade.mute)
                }
            }
        }
    }

    private fun commands(nav: Nav, tabs: Tabs, folder: String?, more: List<Door>, slashes: List<String>) = buildList {
        val draft = tabs.current?.screen?.draft
        add(Door("Activity", Icons.Inbox) { nav.push(ActivityScreen(wire)) })
        if (!wire.looking) {
            add(Door("New session", Icons.Plus) { tabs.fresh(nav) })
            HomeDoors.folders?.let { door -> add(Door("Open folder", Icons.Folder) { nav.push(door(wire)) }) }
            if (folder != null) add(Door("Terminal", Icons.SquareTerminal) { nav.push(TerminalScreen(wire, folder, draft)) })
        }
        if (folder != null && !wire.looking) {
            add(Door("Changes", Icons.Columns) { nav.push(ChangesScreen(wire, folder, { tabs.current?.screen?.chat?.from }, draft)) })
            add(Door("Files", Icons.FolderOpen) { nav.push(FilesScreen(wire, folder, draft)) })
        }
        if (tabs.reopens) add(Door("Reopen closed tab", Icons.Undo) { tabs.reopen(nav) })
        HomeDoors.settings?.let { door -> add(Door("Settings", Icons.Settings) { nav.push(door()) }) }
        addAll(more)
        HomeDoors.plugins?.let { door -> add(Door("Plugins", Icons.Plug) { nav.push(door()) }) }
        if (!wire.looking) slashes.forEach { name ->
            add(Door("/$name", Icons.SquareTerminal) { nav ->
                val now = tabs.current
                if (now == null) tabs.fresh(nav, text = "/$name ") else {
                    tabs.show(nav, now)
                    now.screen?.draft?.add("/$name ")
                }
            })
        }
    }.distinctBy { it.name }

    private companion object {
        val known = mutableStateMapOf<String, List<String>>()

        @Composable
        fun slashes(wire: Wire): List<String> {
            LaunchedEffect(wire, wire.ready) {
                if (!wire.ready || wire.looking || wire.computer.id in known) return@LaunchedEffect
                try {
                    val said = wire.query(wire.home ?: return@LaunchedEffect, true, textRow("list_commands")).firstOrNull()
                    known[wire.computer.id] = said?.objects("commands").orEmpty()
                        .filter { it.text("source") == "plugin" || it.text("surface") == "text" }
                        .mapNotNull { it.text("name") }.filter { it !in hidden }.distinct()
                } catch (_: Trouble) {
                }
            }
            return known[wire.computer.id].orEmpty()
        }
    }
}

fun <T> match(all: List<T>, query: String, title: (T) -> String, more: (T) -> String = { "" }): List<T> {
    val words = query.trim().lowercase().split(' ').filter { it.isNotEmpty() }
    if (words.isEmpty()) return all
    return all.mapNotNull { one ->
        val name = title(one)
        val score = score(name, words) ?: score("$name ${more(one)}", words)?.plus(1_000_000) ?: return@mapNotNull null
        one to score
    }.sortedBy { it.second }.map { it.first }
}

private fun score(text: String, words: List<String>): Int? {
    val low = text.lowercase()
    val last = low.trimEnd('/').lastIndexOf('/') + 1
    var sum = 0
    for (word in words) {
        val at = low.indexOf(word)
        sum += if (at >= 0) {
            val edge = at == 0 || !low[at - 1].isLetterOrDigit()
            minOf(at, 60) + (if (edge) 0 else 80) + if (at >= last) 0 else 20
        } else {
            var from = 0
            for (c in word) {
                from = low.indexOf(c, from) + 1
                if (from == 0) return null
            }
            400
        }
    }
    return sum * 1000 + text.length
}
