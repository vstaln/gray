package id.alignment.gray

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import id.alignment.gray.screens.ChatScreen
import id.alignment.gray.screens.ChatsScreen
import id.alignment.gray.screens.PairScreen
import id.alignment.gray.screens.home.Shelf
import id.alignment.gray.screens.home.Tabs
import id.alignment.gray.screens.join
import id.alignment.gray.ui.LocalNav
import id.alignment.gray.ui.Look
import id.alignment.gray.ui.Nav
import id.alignment.gray.ui.Stage
import id.alignment.gray.ui.shade
import id.alignment.gray.wire.Computers
import id.alignment.gray.wire.Link
import id.alignment.gray.wire.Local
import id.alignment.gray.wire.Ticket
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.nowhere
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

object App {
    init {
        join()
    }

    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val computers by lazy { Computers(scope) }
    private val alerts by lazy { Alerts(computers, scope) }
    val nav by lazy { Nav(ChatsScreen()) }

    fun open(link: String) {
        val ticket = Ticket.read(link) ?: return
        begin
        nav.push(PairScreen(ticket))
    }

    fun show(computer: String, chat: String?) {
        val wire = computers.all.find { it.computer.id == computer } ?: return
        begin
        if (computers.current !== wire) computers.choose(wire)
        nav.reset(ChatsScreen())
        if (chat == null) return
        val known = Shelf.of(wire).chats?.find { it.id == chat }
        Tabs.of(wire).open(nav, chat, known?.cwd, known?.title ?: "Untitled")
    }

    val begin by lazy { Tabs.of(computers.current).fresh(nav) }

    fun go(wire: Wire) {
        val old = computers.current
        if (old === wire && nav.top is ChatScreen) return wire.hurry()
        val draft = Tabs.of(old).current?.takeIf { it.blank && old !== wire }?.screen?.draft
        val text = draft?.text?.takeIf { it.isNotBlank() }
        draft?.text = ""
        computers.choose(wire)
        nav.reset(ChatsScreen())
        Tabs.of(wire).fresh(nav, text = text)
    }

    fun remove(wire: Wire) {
        scope.launch {
            Push.leave(wire)
            computers.remove(wire)
        }
    }

    fun halt() {
        val here = computers.here ?: return
        here.stop()
        Local.stop()
        if (here.visible) here.hurry()
    }

    fun seen(on: Boolean) {
        computers.all.forEach {
            it.visible = on
            if (on && (it.link != Link.Off || it === computers.current)) it.hurry()
        }
        alerts.seen(on)
        if (on) Push.wake()
    }
}

@Composable
fun Gray() = Look {
    remember { App.begin }
    CompositionLocalProvider(LocalNav provides App.nav) {
        Box(Modifier.fillMaxSize().background(shade.page)) { Stage(App.nav) }
        val current = App.computers.current
        LaunchedEffect(current) {
            if (App.nav.any { it is ChatScreen && it.wire !in App.computers.all && !it.wire.nowhere }) App.nav.reset(ChatsScreen())
        }
    }
}
