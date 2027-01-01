package id.alignment.gray.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import id.alignment.gray.App
import id.alignment.gray.screens.chat.Dock
import id.alignment.gray.screens.chat.Draft
import id.alignment.gray.screens.chat.Transcript
import id.alignment.gray.screens.chat.dock.Gauge
import id.alignment.gray.screens.chat.dock.Page
import id.alignment.gray.screens.chat.dock.Seat
import id.alignment.gray.screens.chat.dock.Welcome
import id.alignment.gray.screens.home.Shelf
import id.alignment.gray.screens.home.Tabs
import id.alignment.gray.screens.home.TabsButton
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Wire

class ChatScreen(val wire: Wire, session: String?, cwd: String?, private val title: String) : Screen() {
    val draft = Draft()
    val seat = Seat(wire, draft, session?.let { Chat(wire, App.scope, it, cwd) }, cwd)
    val chat get() = seat.chat

    init {
        seat.mind()
    }

    override fun gone() = seat.leave()

    @Composable
    override fun Show() {
        val nav = nav
        val chat = seat.chat
        Column(Modifier.fillMaxSize().background(shade.page).navigationBarsPadding().imePadding()) {
            val tab = Tabs.of(wire).all.find { it.screen === this@ChatScreen }
            Bar(tab?.title(Shelf.of(wire)) ?: title, nav::back, connection(wire) ?: seat.cwd.substringAfterLast('/')) {
                Gauge(seat)
                TabsButton(wire)
                IconButton(Icons.More, "Chat options") { seat.page = Page.More }
            }
            if (chat == null || seat.blank) Welcome(seat, Modifier.weight(1f)) else Transcript(chat, draft, Modifier.weight(1f))
            Dock(seat)
        }
    }
}
