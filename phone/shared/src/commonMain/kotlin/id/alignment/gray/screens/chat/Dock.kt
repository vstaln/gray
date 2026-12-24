package id.alignment.gray.screens.chat

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import id.alignment.gray.screens.chat.dock.Busy
import id.alignment.gray.screens.chat.dock.Composer
import id.alignment.gray.screens.chat.dock.Flash
import id.alignment.gray.screens.chat.dock.Pages
import id.alignment.gray.screens.chat.dock.Question
import id.alignment.gray.screens.chat.dock.Seat
import id.alignment.gray.screens.chat.dock.Standing
import id.alignment.gray.screens.chat.dock.Tray
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.shade
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.text
import kotlinx.coroutines.delay

@Composable
fun Dock(chat: Chat, draft: Draft, modifier: Modifier = Modifier) {
    val seat = remember(chat, draft) { Seat(chat.wire, draft, chat, chat.cwd) }
    DisposableEffect(seat) { onDispose { seat.keep() } }
    Dock(seat, modifier)
}

@Composable
fun Dock(seat: Seat, modifier: Modifier = Modifier) = Column(modifier) {
    val chat = seat.chat
    DisposableEffect(seat) { onDispose { seat.stirred = false } }
    if (chat != null) {
        LaunchedEffect(chat, chat.returned) {
            chat.returned?.let(seat.draft::add)
            chat.returned = null
        }
        LaunchedEffect(chat, chat.returnedFiles) {
            seat.draft.files += chat.returnedFiles.filter { it !in seat.draft.files }
            chat.returnedFiles = emptyList()
        }
        LaunchedEffect(chat, chat.live, chat.looked, chat.held, seat.stirred) {
            if (!chat.live) seat.stirred = false
            else if (seat.stirred && !chat.running && (seat.fresh || chat.looked)) chat.ask()
        }
        LaunchedEffect(chat, chat.hello) { chat.hello?.let { seat.meter = seat.meter.read(it) } }
        LaunchedEffect(chat, chat.usage) { chat.usage?.let { seat.meter = seat.meter.step(it) } }
        chat.trouble?.let { Words(it, Modifier.padding(18.dp, 6.dp).semantics { liveRegion = LiveRegionMode.Polite }, color = shade.del) }
    }
    if (seat.starting) Busy("Starting Gray on this phone")
    seat.flash?.let { Said(seat, it) }
    Standing(seat)
    val ask = chat?.items?.let { items -> remember(items) { derivedStateOf { items.lastOrNull { it is Item.Ask } as? Item.Ask } } }?.value
    when {
        chat != null && ask != null -> Question(seat, chat, ask)
        !seat.wire.looking -> {
            Tray(seat)
            Composer(seat)
        }
    }
    Pages(seat)
}

@Composable
private fun Said(seat: Seat, flash: Flash) {
    LaunchedEffect(flash) {
        delay(if (flash.act != null) 12_000 else 6_000)
        if (seat.flash === flash) seat.flash = null
    }
    Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Words(flash.text, Modifier.weight(1f).padding(vertical = 6.dp).semantics { liveRegion = LiveRegionMode.Polite }, color = if (flash.bad) shade.del else shade.text)
        val act = flash.act
        if (flash.more != null && act != null) TextButton(flash.more, tone = Tone.Quiet) {
            seat.flash = null
            act()
        }
        IconButton(Icons.Close, "Dismiss", color = shade.mute) { seat.flash = null }
    }
}
