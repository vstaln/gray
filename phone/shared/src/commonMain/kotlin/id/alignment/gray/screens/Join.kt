package id.alignment.gray.screens

import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.vector.ImageVector
import id.alignment.gray.App
import id.alignment.gray.screens.chat.Draft
import id.alignment.gray.screens.chat.dock.Doors
import id.alignment.gray.screens.chat.dock.FolderScreen
import id.alignment.gray.screens.chat.dock.More
import id.alignment.gray.screens.chat.dock.Page
import id.alignment.gray.screens.chat.dock.Question
import id.alignment.gray.screens.chat.dock.Seat
import id.alignment.gray.screens.chat.dock.Talk
import id.alignment.gray.screens.chat.dock.Waiting
import id.alignment.gray.screens.chat.transcript.JobsScreen
import id.alignment.gray.screens.chat.transcript.highlight
import id.alignment.gray.screens.home.ComputersScreen
import id.alignment.gray.screens.home.Door
import id.alignment.gray.screens.home.HomeDoors
import id.alignment.gray.screens.home.Tabs
import id.alignment.gray.screens.home.share
import id.alignment.gray.screens.work.ChangesScreen
import id.alignment.gray.screens.work.FilesScreen
import id.alignment.gray.screens.work.TerminalScreen
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Nav
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Panel

private class Line(private val chat: Chat) : Talk {
    override val held get() = chat.held
    override val subagent get() = chat.agent != null
    override val waiting get() = chat.queued.map { Waiting(it.key, it.text, it.files, it.state.orEmpty()) }
    override fun stop() = chat.stop()
    override fun defer(key: String) = chat.defer(key)
    override fun jump(key: String) = chat.jump(key)
    override fun recall(key: String, edit: Boolean) = chat.recall(key, edit)
}

fun join() {
    Doors.talk = { Line(it) }
    Doors.jobs = { JobsScreen(it) }
    Doors.changes = { seat -> ChangesScreen(seat.wire, seat.cwd, { seat.chat?.from }, seat.draft) }
    Doors.files = { FilesScreen(it.wire, it.cwd, it.draft) }
    Doors.terminal = { TerminalScreen(it.wire, it.cwd, it.draft) }
    Doors.typed = { wire, cwd, line -> TerminalScreen(wire, cwd, null, line) }
    Doors.share = ::share
    Doors.page = { name, _ -> if (name in setOf("machines", "machine", "remote")) ComputersScreen() else null }
    Doors.more = ::more
    HomeDoors.folders = { FolderScreen(it) }
    HomeDoors.highlight = { code, language, shade -> highlight(code, language, shade) }
    HomeDoors.question = { chat, ask ->
        val seat = remember(chat) { Tabs.of(chat.wire).all.find { it.screen?.chat === chat }?.screen?.seat ?: Seat(chat.wire, Draft(), chat, chat.cwd) }
        Question(seat, chat, ask)
    }
    HomeDoors.commands = { it?.let(::commands).orEmpty() }
}

private fun rewinds(seat: Seat) = !seat.wire.looking && seat.talk?.held == null && seat.talk?.subagent != true

private fun more(seat: Seat): List<More> {
    val chat = seat.chat?.takeIf { !seat.blank } ?: return emptyList()
    return listOfNotNull(
        More("Find", Icons.Search) { chat.panel = Panel.Find },
        if (rewinds(seat)) More("Undo to", Icons.Undo) { chat.panel = Panel.Undo } else null,
    )
}

private fun commands(screen: ChatScreen): List<Door> {
    val seat = screen.seat
    val chat = seat.chat?.takeIf { !seat.blank }
    fun show(nav: Nav) = Tabs.of(screen.wire).run { all.find { it.screen === screen }?.let { show(nav, it) } }
    return buildList {
        fun sheet(name: String, icon: ImageVector, page: Page) = add(Door(name, icon) { show(it); seat.page = page })
        if (chat != null) {
            add(Door("Find in chat", Icons.Search) { show(it); chat.panel = Panel.Find })
            if (rewinds(seat)) add(Door("Undo to a message", Icons.Undo) { show(it); chat.panel = Panel.Undo })
            add(Door("Background jobs", Icons.Tasks) { show(it); App.nav.push(JobsScreen(chat)) })
        }
        if (seat.meter.known) sheet("Context used", Icons.Chart, Page.Usage)
        if (!screen.wire.looking) {
            sheet("Change model", Icons.Bot, Page.Models)
            sheet("Change effort", Icons.Effort, Page.Effort)
            sheet("Switch account", Icons.Bot, Page.Account)
            sheet("Subscription usage", Icons.Chart, Page.Limits)
            sheet("Earlier messages", Icons.Clock, Page.History)
        }
    }
}
