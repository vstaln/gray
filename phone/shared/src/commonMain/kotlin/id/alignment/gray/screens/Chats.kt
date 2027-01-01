package id.alignment.gray.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import id.alignment.gray.App
import id.alignment.gray.screens.home.ActivityScreen
import id.alignment.gray.screens.home.ChatMenu
import id.alignment.gray.screens.home.ChatRow
import id.alignment.gray.screens.home.ComputerSheet
import id.alignment.gray.screens.home.Door
import id.alignment.gray.screens.home.Heading
import id.alignment.gray.screens.home.HomeDoors
import id.alignment.gray.screens.home.Listed
import id.alignment.gray.screens.home.RenameSheet
import id.alignment.gray.screens.home.RoutinesScreen
import id.alignment.gray.screens.home.SearchScreen
import id.alignment.gray.screens.home.Shelf
import id.alignment.gray.screens.home.Tabs
import id.alignment.gray.screens.home.TabsButton
import id.alignment.gray.screens.home.title
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Nav
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.Sheet
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Link
import id.alignment.gray.wire.Local
import id.alignment.gray.wire.here
import id.alignment.gray.wire.nowhere
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.text
import kotlin.time.Clock
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.put

class ChatsScreen : Screen() {
    private val list = LazyListState()

    @Composable
    override fun Show() {
        val wire = App.computers.current
        val shelf = Shelf.of(wire)
        LaunchedEffect(wire, wire.ready) {
            if (wire.ready) shelf.load()
            while (wire.ready) {
                if (wire.visible) shelf.scan()
                delay(5000)
            }
        }
        LaunchedEffect(wire) {
            while (true) {
                delay(60_000)
                if (wire.visible && wire.ready) shelf.load()
            }
        }
        Column(Modifier.fillMaxSize().background(shade.page)) {
            Head(wire, shelf)
            App.computers.lost?.let { lost ->
                Row(Modifier.fillMaxWidth().padding(start = 18.dp), verticalAlignment = Alignment.CenterVertically) {
                    Words("$lost no longer accepts this phone. Pair it again to use it.", Modifier.weight(1f), type.small, shade.del)
                    IconButton(Icons.Close, "Dismiss", color = shade.mute) { App.computers.lost = null }
                }
            }
            key(wire) { Chats(wire, shelf) }
        }
    }

    @Composable
    private fun Head(wire: Wire, shelf: Shelf) {
        val nav = nav
        var computers by remember { mutableStateOf(false) }
        Row(
            Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                .heightIn(min = 56.dp).padding(end = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                Modifier.weight(1f).clip(corner).clickable(onClickLabel = "Switch computer", role = Role.Button) { computers = true }
                    .heightIn(min = 52.dp).padding(18.dp, 4.dp, 6.dp, 4.dp),
                Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f, false)) {
                    Words(title(wire), style = type.title, lines = 1)
                    (connection(wire) ?: "View only".takeIf { wire.looking })?.let { Words(it, style = type.small, color = shade.mute, lines = 1) }
                }
                Glyph(Icons.ChevronDown, color = shade.mute, size = 16.dp)
            }
            val news = wire.asking.size + shelf.unread.size
            Box {
                IconButton(Icons.Inbox, if (news > 0) "Activity, $news new" else "Activity") { nav.push(ActivityScreen(wire)) }
                if (news > 0) Box(Modifier.align(Alignment.TopEnd).padding(top = 10.dp, end = 10.dp).size(8.dp).background(if (wire.asking.isEmpty()) shade.add else shade.warn, CircleShape))
            }
            TabsButton(wire)
            HomeDoors.settings?.let { door -> IconButton(Icons.Settings, "Settings") { nav.push(door()) } }
        }
        if (computers) ComputerSheet({ computers = false }) {
            computers = false
            App.computers.choose(it)
        }
    }

    @OptIn(ExperimentalMaterial3Api::class)
    @Composable
    private fun Chats(wire: Wire, shelf: Shelf) {
        val nav = nav
        val tabs = Tabs.of(wire)
        val scope = rememberCoroutineScope()
        val groups by remember(shelf) { derivedStateOf { shelf.groups() } }
        val doors = doors(wire, tabs, nav)
        var pulled by remember { mutableStateOf(false) }
        var menu by remember { mutableStateOf<Listed?>(null) }
        var rename by remember { mutableStateOf<Listed?>(null) }
        var options by remember { mutableStateOf(false) }
        PullToRefreshBox(pulled, {
            pulled = true
            scope.launch {
                shelf.load().join()
                shelf.scan()
                pulled = false
            }
        }) {
            LazyColumn(Modifier.fillMaxSize(), list, WindowInsets.navigationBars.asPaddingValues()) {
                items(doors, { "door ${it.name}" }) { door ->
                    ListRow(door.name, icon = door.icon, tint = shade.text, end = {
                        door.badge?.takeIf { it > 0 }?.let { Words("$it", style = type.small, color = shade.mute) }
                    }) { door.open(nav) }
                }
                item("head") {
                    Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 4.dp, top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Words(if (shelf.archived) "Archived" else "Chats", Modifier.weight(1f).semantics { heading() }, type.title)
                        IconButton(Icons.More, "List options") { options = true }
                    }
                }
                when {
                    wire.nowhere -> item("nowhere") {
                        Empty("No chats yet", Local.why) { TextButton("Add a computer") { nav.push(PairScreen()) } }
                    }
                    shelf.chats == null && shelf.trouble != null -> item("trouble") {
                        Empty("The chats could not be loaded", shelf.trouble) { TextButton("Try again") { shelf.load() } }
                    }
                    shelf.chats == null && wire.ready -> item("loading") { Empty("Loading chats") }
                    shelf.chats == null -> item("offline") {
                        Empty(if (wire.here) "Starting Gray on this phone" else "Connecting to ${title(wire)}", (wire.link as? Link.Trying)?.why) { TextButton("Try again") { wire.hurry() } }
                    }
                    groups.isEmpty() -> item("empty") { Empty(if (shelf.archived) "No archived chats" else "No chats yet") }
                }
                groups.forEach { (label, chats) ->
                    item("label $label") { Heading(label, Modifier.animateItem()) }
                    items(chats, { it.id }) { chat ->
                        ChatRow(shelf, chat, Modifier.animateItem(), chat.id == tabs.current?.session, { menu = chat }) { tabs.open(nav, chat) }
                    }
                }
            }
        }
        menu?.let { chat -> ChatMenu(wire, chat, { rename = chat }) { menu = null } }
        rename?.let { chat -> RenameSheet(wire, chat) { rename = null } }
        if (options) OptionsSheet(shelf) { options = false }
    }

    @Composable
    private fun doors(wire: Wire, tabs: Tabs, nav: Nav): List<Door> {
        if (wire.nowhere) return listOf(Door("New", Icons.Plus) { tabs.fresh(nav) })
        val pages = HomeDoors.pages?.invoke(wire).orEmpty()
        val made = buildMap {
            if (!wire.looking) put("new", Door("New", Icons.Plus) { tabs.fresh(nav) })
            put("search", Door("Search", Icons.Search) { nav.push(SearchScreen(wire, null)) })
            put("inbox", Door("Activity", Icons.Inbox) { nav.push(ActivityScreen(wire)) })
            if (!wire.looking) put("routines", Door("Routines", Icons.Clock) { nav.push(RoutinesScreen(wire)) })
            HomeDoors.folders?.takeIf { !wire.looking }?.let { put("projects", Door("Projects", Icons.Folder) { nav.push(it(wire)) }) }
            HomeDoors.plugins?.let { put("plugins", Door("Plugins", Icons.Plug) { nav.push(it()) }) }
        }
        val order = Shelf.of(wire).items
        if (order.isEmpty()) return listOfNotNull(made["new"], made["search"], made["routines"]) + pages
        val own = order.mapNotNull { id ->
            made[id] ?: id.takeIf { it.startsWith('/') && !wire.looking }?.let { Door(it, Icons.SquareTerminal) { tabs.fresh(nav, text = "$id ") } }
        }
        return own + listOfNotNull(made["search"], made["routines"]).filter { it !in own } + pages
    }
}

@Composable
private fun OptionsSheet(shelf: Shelf, onClose: () -> Unit) = Sheet(onClose, true) {
    Column(Modifier.navigationBarsPadding()) {
        listOf("date" to "By date", "project" to "By folder", "none" to "One list").forEach { (id, label) ->
            val on = shelf.group == id
            ListRow(label, Modifier.semantics { selected = on }, end = { if (on) Glyph(Icons.Check) }) { shelf.group(id); onClose() }
        }
        Box(Modifier.fillMaxWidth().padding(18.dp, 4.dp).height(1.dp).background(shade.line))
        ListRow("Show archived", Modifier.semantics { selected = shelf.archived }, end = { if (shelf.archived) Glyph(Icons.Check) }) {
            shelf.archived = !shelf.archived
            onClose()
        }
    }
}

fun name(chat: JsonObject) = listOf("title", "first_user_text", "last_user_text").firstNotNullOfOrNull { key ->
    chat.text(key)?.lineSequence()?.map { it.trim() }?.firstOrNull { it.isNotEmpty() }
} ?: "Untitled"

fun connection(wire: Wire) = when (wire.link) {
    is Link.Ready -> null
    is Link.Refused -> "Disconnected"
    is Link.Off -> if (wire.nowhere) "No computer yet" else if (wire.here) "Not running" else "Connecting"
    is Link.Trying -> if (!wire.here) "Connecting" else if ((wire.link as Link.Trying).why == null) "Starting" else "Not running yet"
}

fun ago(at: Long?): String? {
    if (at == null || at <= 0) return null
    val minutes = (Clock.System.now().toEpochMilliseconds() - at) / 60_000
    return when {
        minutes < 1 -> "now"
        minutes < 60 -> "${minutes}m"
        minutes < 1440 -> "${minutes / 60}h"
        minutes < 43_200 -> "${minutes / 1440}d"
        else -> "${minutes / 43_200}mo"
    }
}
