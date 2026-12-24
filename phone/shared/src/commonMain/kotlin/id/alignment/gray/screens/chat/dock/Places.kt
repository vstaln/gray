package id.alignment.gray.screens.chat.dock

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import id.alignment.gray.Back
import id.alignment.gray.screens.connection
import id.alignment.gray.screens.home.Tabs
import id.alignment.gray.screens.home.title
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.Gem
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Link
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.here
import id.alignment.gray.wire.nowhere
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.text
import id.alignment.gray.wire.texts
import kotlinx.coroutines.delay
import kotlinx.serialization.json.put

@Composable
fun Welcome(seat: Seat, modifier: Modifier = Modifier) = Column(modifier.fillMaxWidth()) {
    LaunchedEffect(seat.cwd, seat.wire.ready) {
        if (seat.wire.ready && !seat.wire.looking) seat.twig()
    }
    Gem(Modifier.weight(1f).fillMaxWidth())
    (seat.wire.link as? Link.Trying)?.why?.takeIf { seat.wire.here }?.let {
        Words("$it Trying again.", Modifier.padding(18.dp, 6.dp), type.small, shade.warn)
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp)) {
        val cwd = seat.cwd
        val wire = seat.wire
        Spot(if (wire.here) Icons.Phone else Icons.Computer, title(wire), "Where Gray runs, ${title(wire)}", Modifier.weight(1f, false)) { seat.page = Page.Where }
        if (!wire.nowhere && !wire.looking) Spot(Icons.Folder, folderName(cwd, wire.home), "Folder, $cwd", Modifier.weight(1f, false)) { seat.page = Page.Folder }
        if (!wire.looking) seat.branch?.let { Spot(Icons.Branch, it, "Branch, $it", Modifier.weight(1f, false)) { seat.page = Page.Branch } }
    }
}

private fun folderName(path: String, home: String?) = if (path == home || path == "~") "Home" else path.trimEnd('/').substringAfterLast('/').ifEmpty { "/" }

@Composable
private fun Spot(icon: ImageVector, label: String, say: String, modifier: Modifier, onClick: () -> Unit) = Row(
    modifier.heightIn(min = 48.dp).clip(corner).clickable(role = Role.Button, onClick = onClick)
        .semantics { contentDescription = say }.padding(horizontal = 10.dp),
    Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
) {
    Glyph(icon, size = 18.dp)
    Words(label, Modifier.weight(1f, false), lines = 1)
    Glyph(Icons.ChevronDown, size = 14.dp, color = shade.mute)
}

@Composable
fun ColumnScope.FolderSheet(seat: Seat, onClose: () -> Unit) = Folders(seat.wire, seat.cwd) { path ->
    onClose()
    seat.move(path)
}

@Composable
fun ColumnScope.Folders(wire: Wire, cwd: String?, go: (String) -> Unit) {
    var known by remember { mutableStateOf<List<String>?>(null) }
    var wrong by remember { mutableStateOf<String?>(null) }
    var browse by remember { mutableStateOf<String?>(null) }
    var typed by remember { mutableStateOf("") }
    var there by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        try {
            val all = wire.ask("sessions").objects("sessions").mapNotNull { it.text("cwd") }.distinct().take(300)
            known = wire.run(null, "sh", "-c", "for d; do [ -d \"\$d\" ] && printf '%s\\n' \"\$d\"; done; true", "sh", *all.toTypedArray()).out.lines().filter { it.isNotBlank() }
        } catch (why: Trouble) {
            wrong = why.message
            known = emptyList()
        }
    }
    LaunchedEffect(typed) {
        there = null
        val path = typed.trim()
        if (!path.startsWith("/") && !path.startsWith("~")) return@LaunchedEffect
        delay(200)
        there = runCatching { wire.serve("folders") { put("path", path) }.text("path") }.getOrNull()
    }
    browse?.let { return Browse(wire, it, { browse = null }, go) }
    val rows = remember(known, there) {
        known?.let { all ->
            val home = wire.home
            listOfNotNull(there?.let { Pick(folderName(it, home), it, Icons.Folder, key = "typed", find = "$it $typed") { go(it) } }) +
                Pick("Browse", icon = Icons.FolderOpen, key = "browse") { browse = cwd ?: wire.home ?: "~" } +
                all.map { Pick(folderName(it, home), it, Icons.Folder, it == cwd, it, it) { go(it) } }
        }
    }
    wrong?.let { Words(it, Modifier.padding(18.dp, 6.dp), color = shade.del) }
    Picks("Folder", rows, "Loading folders", onSearch = { typed = it })
}

@Composable
private fun ColumnScope.Browse(wire: Wire, from: String, onBack: () -> Unit, go: (String) -> Unit) {
    Back(true, onBack)
    var path by remember { mutableStateOf(from) }
    var folders by remember { mutableStateOf<List<String>?>(null) }
    var wrong by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(path) {
        folders = null
        wrong = null
        try {
            val said = wire.serve("folders") { put("path", path) }
            said.text("path")?.let { path = it }
            folders = said.texts("folders")
        } catch (why: Trouble) {
            wrong = why.message
        }
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(Icons.ChevronLeft, "Back", onClick = onBack)
        Words(path, Modifier.weight(1f), type.small, shade.mute, 2)
    }
    val list = folders
    LazyColumn(Modifier.weight(1f)) {
        if (path != "/") item("up") { ListRow("Parent folder", icon = Icons.ArrowUp) { path = path.trimEnd('/').substringBeforeLast('/').ifEmpty { "/" } } }
        val said = wrong
        when {
            said != null -> item { Words(said, Modifier.padding(18.dp, 12.dp), color = shade.del) }
            list == null -> item { Busy("Loading folders") }
            list.isEmpty() -> item { Words("No folders in here", Modifier.padding(18.dp, 12.dp), color = shade.mute) }
            else -> items(list, { it }) { name ->
                ListRow(name.trimEnd('/').substringAfterLast('/'), icon = Icons.Folder) {
                    path = if (name.startsWith("/")) name else "${path.trimEnd('/')}/$name"
                }
            }
        }
    }
    TextButton("Use this folder", Modifier.fillMaxWidth().padding(18.dp, 10.dp, 18.dp, 24.dp), Tone.Main, wrong == null && list != null) { go(path) }
}

class FolderScreen(private val wire: Wire) : Screen() {
    @Composable
    override fun Show() = Column(Modifier.fillMaxSize().background(shade.page).navigationBarsPadding().imePadding()) {
        val nav = nav
        Bar("Open folder", nav::back, connection(wire))
        Folders(wire, null) { Tabs.of(wire).fresh(nav, it) }
    }
}
