package id.alignment.gray

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import id.alignment.gray.screens.ChatsScreen
import id.alignment.gray.screens.PairScreen
import id.alignment.gray.screens.join
import id.alignment.gray.ui.LocalNav
import id.alignment.gray.ui.Look
import id.alignment.gray.ui.Nav
import id.alignment.gray.ui.Stage
import id.alignment.gray.ui.shade
import id.alignment.gray.wire.Computers
import id.alignment.gray.wire.Ticket
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

object App {
    init {
        join()
    }

    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val computers by lazy { Computers(scope) }
    val nav by lazy { Nav(if (computers.current == null) PairScreen() else ChatsScreen()) }

    fun open(link: String) {
        val ticket = Ticket.read(link) ?: return
        if (nav.deep || computers.current != null) nav.push(PairScreen(ticket)) else nav.reset(PairScreen(ticket))
    }

    fun seen(on: Boolean) = computers.wires.forEach {
        it.visible = on
        if (on) it.hurry()
    }
}

@Composable
fun Gray() = Look {
    CompositionLocalProvider(LocalNav provides App.nav) {
        Box(Modifier.fillMaxSize().background(shade.page)) { Stage(App.nav) }
        val none = App.computers.wires.isEmpty()
        LaunchedEffect(none) { if (none && App.nav.top !is PairScreen) App.nav.reset(PairScreen()) }
    }
}
