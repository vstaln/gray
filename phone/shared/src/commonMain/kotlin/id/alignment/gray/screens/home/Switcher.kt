package id.alignment.gray.screens.home

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import id.alignment.gray.App
import id.alignment.gray.screens.ChatsScreen
import id.alignment.gray.screens.PairScreen
import id.alignment.gray.screens.connection
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.Sheet
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Local
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.here
import id.alignment.gray.wire.text

@Composable
fun TabsButton(wire: Wire) {
    val tabs = Tabs.of(wire)
    var open by remember { mutableStateOf(false) }
    val count = tabs.all.size
    Box(
        Modifier.size(48.dp).clip(corner).clickable(role = Role.Button) { open = true }
            .clearAndSetSemantics { contentDescription = "Open chats, $count" },
        Alignment.Center,
    ) {
        Box(Modifier.defaultMinSize(20.dp, 20.dp).border(1.7.dp, shade.text, RoundedCornerShape(2.dp)).padding(horizontal = 3.dp), Alignment.Center) {
            Words("$count", style = type.small.copy(fontSize = 11.sp, lineHeight = 14.sp, fontWeight = FontWeight.Medium), lines = 1)
        }
    }
    if (open) TabsSheet(wire) { open = false }
}

@Composable
fun TabsSheet(wire: Wire, onClose: () -> Unit) = Sheet(onClose, true) {
    val tabs = Tabs.of(wire)
    val shelf = Shelf.of(wire)
    val nav = nav
    var menu by remember { mutableStateOf<Tab?>(null) }
    var moved by remember { mutableStateOf<Tab?>(null) }
    var shift by remember { mutableFloatStateOf(0f) }
    fun go(act: () -> Unit) {
        onClose()
        act()
    }
    Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Words("Open chats", Modifier.weight(1f), type.title)
        IconButton(Icons.ChevronLeft, "Back", enabled = tabs.earlier) { go { tabs.walk(nav, -1) } }
        IconButton(Icons.ChevronRight, "Forward", enabled = tabs.later) { go { tabs.walk(nav, 1) } }
        if (!wire.looking) IconButton(Icons.Plus, "New chat") { go { tabs.fresh(nav) } }
    }
    LazyColumn(Modifier.navigationBarsPadding()) {
        if (tabs.all.isEmpty()) item { Words("No chats are open", Modifier.padding(18.dp, 14.dp), color = shade.mute) }
        items(tabs.all, { it.key }) { tab ->
            val at = tabs.all.indexOf(tab)
            val swipe = rememberSwipeToDismissBoxState()
            LaunchedEffect(swipe.currentValue) { if (swipe.currentValue != SwipeToDismissBoxValue.Settled) tabs.close(nav, tab) }
            SwipeToDismissBox(
                swipe, {}, Modifier.animateItem().zIndex(if (moved === tab) 1f else 0f)
                    .graphicsLayer { translationY = if (moved === tab) shift else 0f },
            ) {
                Row(
                    Modifier.fillMaxWidth().background(if (tab === tabs.current) shade.pick else shade.frame)
                        .clickable { go { tabs.show(nav, tab) } }
                        .pointerInput(tab) {
                            detectDragGesturesAfterLongPress(
                                onDragStart = { moved = tab; shift = 0f },
                                onDragEnd = { if (shift == 0f && !tab.blank) menu = tab; moved = null },
                                onDragCancel = { moved = null },
                            ) { change, by ->
                                change.consume()
                                shift += by.y
                                val row = size.height
                                val now = tabs.all.indexOf(tab)
                                if (shift > row / 2 && now < tabs.all.lastIndex) { tabs.move(now, now + 1); shift -= row }
                                if (shift < -row / 2 && now > 0) { tabs.move(now, now - 1); shift += row }
                            }
                        }
                        .semantics {
                            customActions = listOfNotNull(
                                CustomAccessibilityAction("Move up") { tabs.move(at, at - 1); true }.takeIf { at > 0 },
                                CustomAccessibilityAction("Move down") { tabs.move(at, at + 1); true }.takeIf { at < tabs.all.lastIndex },
                                CustomAccessibilityAction("Options") { menu = tab; true }.takeIf { !tab.blank },
                            )
                        }
                        .heightIn(min = 58.dp).padding(start = 18.dp),
                    Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
                ) {
                    val mark = tab.session?.let(shelf::mark)
                    Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
                        Words(tab.title(shelf), Modifier.shimmer(mark == Mark.Works), lines = 1)
                        shelf.place(tab.folder)?.let { Words(it, style = type.small, color = shade.mute, lines = 1) }
                    }
                    MarkIcon(mark)
                    IconButton(Icons.Close, "Close tab", color = shade.mute) { tabs.close(nav, tab) }
                }
            }
        }
        if (tabs.reopens) item { ListRow("Reopen closed tab", icon = Icons.Undo) { go { tabs.reopen(nav) } } }
    }
    menu?.let { tab ->
        Sheet({ menu = null }, true) {
            Column(Modifier.navigationBarsPadding()) {
                Words(tab.title(shelf), Modifier.padding(18.dp, 4.dp, 18.dp, 10.dp), type.strong)
                if (!wire.looking) ErrandRows(wire, tab.session.orEmpty(), tab.folder, tab.title(shelf)) { menu = null; onClose() }
                ListRow("Close tab", icon = Icons.Close) { menu = null; tabs.close(nav, tab) }
            }
        }
    }
}

@Composable
fun ComputerSheet(onClose: () -> Unit, onChoose: (Wire) -> Unit) = Sheet(onClose, true) {
    Words("Where Gray runs", Modifier.padding(18.dp, 0.dp, 18.dp, 8.dp), type.title)
    Computers(onClose, onChoose)
}

class ComputersScreen : Screen() {
    @Composable
    override fun Show() = Column(Modifier.fillMaxSize().background(shade.page)) {
        val nav = nav
        Bar("Computers", nav::back)
        Computers({}) {
            App.computers.choose(it)
            nav.reset(ChatsScreen())
        }
    }
}

@Composable
fun Computers(onClose: () -> Unit, onChoose: (Wire) -> Unit) {
    val nav = nav
    var gone by remember { mutableStateOf<Wire?>(null) }
    Column(Modifier.verticalScroll(rememberScrollState()).navigationBarsPadding()) {
        App.computers.all.forEach { wire ->
            val now = wire === App.computers.current
            ListRow(
                title(wire), picked = now,
                under = if (wire.here) listOfNotNull(connection(wire).takeIf { now }, Local.lacks).joinToString(". ")
                else connection(wire) ?: if (wire.looking) "Connected, view only" else "Connected",
                end = { if (!wire.here) IconButton(Icons.Close, "Remove ${title(wire)}", color = shade.mute) { gone = wire } },
            ) { onChoose(wire) }
        }
        Local.why?.let { Words(it, Modifier.padding(18.dp, 10.dp), color = shade.mute) }
        ListRow("Add a computer", icon = Icons.Plus) { onClose(); nav.push(PairScreen()) }
    }
    gone?.let { wire ->
        Sheet({ gone = null }, true) {
            Column(Modifier.padding(18.dp, 0.dp, 18.dp, 14.dp).navigationBarsPadding(), Arrangement.spacedBy(12.dp)) {
                Words("Remove ${title(wire)}?", style = type.title)
                Words("This phone forgets the computer. To use it again you pair once more.", color = shade.mute)
                TextButton("Remove", Modifier.fillMaxWidth(), Tone.Danger) {
                    gone = null
                    onClose()
                    App.computers.remove(wire)
                }
            }
        }
    }
}

fun title(wire: Wire) = if (wire.here) wire.computer.name else wire.welcome?.text("computer") ?: wire.computer.name
