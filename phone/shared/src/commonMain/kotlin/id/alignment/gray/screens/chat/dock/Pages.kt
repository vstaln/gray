package id.alignment.gray.screens.chat.dock

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import id.alignment.gray.screens.chat.Note
import id.alignment.gray.App
import id.alignment.gray.screens.home.Computers
import id.alignment.gray.screens.home.Tabs
import id.alignment.gray.screens.work.BranchSheet
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Sheet
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.obj
import id.alignment.gray.wire.text
import id.alignment.gray.wire.textRow
import kotlin.time.Clock

@Composable
fun Pages(seat: Seat) {
    val page = seat.page
    val pick = picker({ seat.tell(it, true) }, seat::attach)
    if (page == null) return
    if (page == Page.Branch) return BranchSheet(seat.wire, seat.cwd, seat.branch, seat::move, { seat.act { seat.twig() } }) { seat.page = null }
    val close = { if (seat.page == page) seat.page = null }
    val full = page in setOf(Page.Models, Page.Join, Page.Folder, Page.History, Page.Account)
    Sheet({ close() }, full) {
        Column(Modifier.imePadding()) {
            when (page) {
                Page.Attach -> AttachSheet(seat, pick)
                Page.History -> HistorySheet(seat)
                Page.Models -> ModelSheet(seat) { close() }
                Page.Effort -> EffortSheet(seat)
                Page.Account -> AccountSheet(seat) { close() }
                Page.Limits -> LimitsSheet(seat) { close() }
                Page.Usage -> UsageSheet(seat)
                Page.Where -> {
                    Heading("Where Gray runs")
                    Computers(close) {
                        close()
                        App.go(it)
                    }
                }
                Page.Join -> JoinSheet(seat) { close() }
                Page.Folder -> FolderSheet(seat) { close() }
                Page.Branch -> {}
                Page.More -> MoreSheet(seat) { close() }
            }
        }
    }
}

@Composable
private fun AttachSheet(seat: Seat, pick: (Source) -> Unit) = Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
    fun from(source: Source) {
        seat.page = null
        pick(source)
    }
    ListRow("Photos", icon = Icons.Image) { from(Source.Photos) }
    ListRow("Camera", icon = Icons.Eye) { from(Source.Camera) }
    ListRow("Files", icon = Icons.File) { from(Source.Files) }
    if (remember { copied() }) ListRow("Paste picture", icon = Icons.Copy) {
        seat.page = null
        seat.attach(paste())
    }
    ListRow("Earlier messages", icon = Icons.Clock) { seat.page = Page.History }
}

@Composable
private fun ColumnScope.HistorySheet(seat: Seat) {
    var past by remember { mutableStateOf<List<Sent>?>(null) }
    var wrong by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        try {
            past = Past.list(seat.wire)
        } catch (why: Trouble) {
            wrong = why.message
        }
    }
    wrong?.let { return Words(it, Modifier.padding(18.dp, 12.dp, 18.dp, 24.dp), color = shade.del) }
    val rows = remember(past) {
        past?.mapIndexed { at, sent ->
            val count = when (val n = sent.files.size) {
                0 -> null
                1 -> "1 file"
                else -> "$n files"
            }
            Pick(sent.text.trim().replace('\n', ' ').take(200).ifEmpty { count.orEmpty() }, count, key = "$at", find = sent.text) {
                seat.page = null
                seat.draft.text = sent.text
                seat.draft.files.clear()
                seat.draft.files += sent.files
            }
        }
    }
    Picks("Earlier messages", rows, "Loading messages", "No messages yet")
}

@Composable
private fun MoreSheet(seat: Seat, onClose: () -> Unit) = Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
    val nav = nav
    val clip = LocalClipboardManager.current
    val chat = seat.chat
    @Composable
    fun row(label: String, icon: ImageVector, act: () -> Unit) = ListRow(label, icon = icon) {
        onClose()
        act()
    }
    Doors.more?.invoke(seat)?.forEach { row(it.label, it.icon, it.act) }
    if (chat != null && !seat.blank) Doors.jobs?.let { row("Background jobs", Icons.Tasks) { nav.push(it(chat)) } }
    if (!seat.wire.looking) {
        Doors.changes?.let { row("Changes", Icons.Columns) { nav.push(it(seat)) } }
        Doors.files?.let { row("Files", Icons.FolderOpen) { nav.push(it(seat)) } }
        Doors.terminal?.let { row("Terminal", Icons.SquareTerminal) { nav.push(it(seat)) } }
    }
    if (seat.meter.known) row("Usage", Icons.Chart) { seat.page = Page.Usage }
    if (!seat.wire.looking) {
        row("Earlier messages", Icons.Clock) { seat.page = Page.History }
        row("Switch account", Icons.Bot) { seat.page = Page.Account }
        if (chat?.session != null && !seat.blank) {
            row("Copy chat", Icons.Copy) {
                seat.errand {
                    val text = seat.copy(it)
                    if (text.length > 300_000) throw Trouble("This chat is too long to copy. Export it instead.")
                    clip.setText(AnnotatedString(text))
                    seat.tell("Copied")
                }
            }
            row("Export", Icons.FileText) { seat.errand { seat.export(it) } }
            row("Fork", Icons.Branch) { seat.errand { Tabs.of(seat.wire).open(nav, seat.fork(it), seat.cwd, "Fork", true) } }
        }
    }
}

private const val FAILED = "Gray could not do this"

private fun Seat.errand(work: suspend (Chat) -> Unit) {
    val chat = chat ?: return
    if (chat.running) return tell("Wait until this chat has finished.", true)
    if (!chat.live) return tell("This chat could not be opened", true)
    act {
        look()
        if (refused("Do this")) return@act
        if (!wire.run(null, "test", "-d", cwd).ok) throw Trouble("The folder of this chat is gone.")
        work(chat)
    }
}

private suspend fun Seat.command(chat: Chat, line: String): List<String> {
    val before = chat.items.mapTo(HashSet()) { it.key }
    chat.request(textRow("command", "line" to line))
    val said = chat.items.filterIsInstance<Item.Note>().filter { it.key !in before }
    chat.items.removeAll(said)
    return said.map { it.text }
}

private suspend fun Seat.copy(chat: Chat): String {
    val home = wire.home ?: throw Trouble(FAILED)
    val file = "$home/.gray/gui/copy-${chat.session}.md"
    wire.run(null, "mkdir", "-p", "$home/.gray/gui")
    val said = command(chat, "/export $file")
    return try {
        wire.load(file).decodeToString()
    } catch (_: Trouble) {
        throw Trouble(said.firstOrNull { it.isNotBlank() } ?: FAILED)
    } finally {
        wire.run(null, "rm", "-f", file)
    }
}

private suspend fun Seat.export(chat: Chat) {
    val said = command(chat, "/export md")
    val path = said.firstOrNull { it.startsWith("exported ") && " to " in it }?.substringAfter(" to ")?.trim()
        ?: throw Trouble(said.firstOrNull { it.isNotBlank() } ?: FAILED)
    val share = Doors.share
    flash = Flash("Exported to $path", false, "Share".takeIf { share != null }) {
        act {
            val full = if (path.startsWith("/") || path.startsWith("~")) path else "$cwd/$path"
            share?.invoke(path.substringAfterLast('/'), wire.load(full))
        }
    }
}

private suspend fun Seat.fork(chat: Chat): String {
    val old = chat.session ?: throw Trouble(FAILED)
    val said = command(chat, "/fork")
    val status = chat.request(textRow("status"))
    val new = status.text("session_id") ?: status.obj("status")?.text("session_id")
    if (new == null || new == old) throw Trouble(said.firstOrNull { it.isNotBlank() } ?: FAILED)
    chat.request(textRow("resume", "session" to old))
    tell("Forked")
    return new
}
