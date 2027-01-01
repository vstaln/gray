package id.alignment.gray.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.alignment.gray.App
import id.alignment.gray.Scanner
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.Field
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Ticket
import id.alignment.gray.wire.Trouble

class PairScreen(private val ticket: Ticket? = null) : Screen() {
    @Composable
    override fun Show() {
        val computers = App.computers
        val nav = nav
        var offered by remember { mutableStateOf(ticket) }
        var using by remember { mutableStateOf<Ticket?>(null) }
        var code by remember { mutableStateOf<String?>(null) }
        var trouble by remember { mutableStateOf<String?>(null) }
        var scanning by remember { mutableStateOf(false) }
        var link by remember { mutableStateOf("") }
        var pasting by remember { mutableStateOf(false) }

        fun read(text: String) {
            val found = Ticket.read(text)
            if (found == null) trouble = "That is not a Gray pairing code." else {
                trouble = null
                scanning = false
                using = found
            }
        }

        LaunchedEffect(using) {
            val now = using ?: return@LaunchedEffect
            trouble = null
            try {
                val wire = computers.pair(now) { code = it }
                computers.lost = null
                App.go(wire)
            } catch (why: Trouble) {
                trouble = why.message
                code = null
                using = null
            }
        }

        val shown = code
        Column(Modifier.fillMaxSize().background(shade.page)) {
            Bar("Add a computer", nav::back)
            Column(
                Modifier.widthIn(max = 480.dp).fillMaxWidth().weight(1f).align(Alignment.CenterHorizontally).navigationBarsPadding().imePadding()
                    .verticalScroll(rememberScrollState()).padding(18.dp, 10.dp, 18.dp, 24.dp),
                Arrangement.spacedBy(16.dp),
            ) {
                val offer = offered
                if (offer != null) {
                    Words("Connect to ${offer.url.substringAfter("://")}?", style = type.large)
                    Words(
                        "A link opened Gray to pair with this address. What you write in its chats goes there. " +
                            "Connect only if you have just asked that computer to pair.", color = shade.mute,
                    )
                    TextButton("Connect", Modifier.fillMaxWidth(), Tone.Main) {
                        offered = null
                        using = offer
                    }
                    TextButton("Cancel", Modifier.fillMaxWidth(), onClick = nav::back)
                } else if (using != null) {
                    Words(if (shown == null) "Connecting" else "Check the number", style = type.large)
                    if (shown == null) Words("Reaching your computer.", color = shade.mute) else {
                        Words("Your computer should show the same one. If it does, type y there.", color = shade.mute)
                        Words(shown, style = type.large.copy(fontSize = 44.sp, lineHeight = 56.sp, fontFeatureSettings = "tnum"))
                    }
                    TextButton("Cancel", Modifier.fillMaxWidth()) {
                        using = null
                        code = null
                    }
                } else {
                    computers.lost?.let { Words("This phone was disconnected from $it.", color = shade.del) }
                    Words("Run this on the computer, then scan the code it shows.", color = shade.mute)
                    Box(Modifier.fillMaxWidth().clip(corner).background(shade.frame).padding(16.dp, 14.dp)) {
                        Words("gray remote pair", style = type.code.copy(fontSize = 15.sp))
                    }
                    if (scanning) Scanner(Modifier.fillMaxWidth().aspectRatio(1f).clip(corner), denied = {
                        scanning = false
                        trouble = "Gray needs the camera to scan the code. You can paste the link instead."
                    }, ::read)
                    trouble?.let { Words(it, color = shade.del) }
                    if (pasting) {
                        Field(link, { link = it }, "Paste the link", Modifier.fillMaxWidth())
                        TextButton("Connect", Modifier.fillMaxWidth(), Tone.Main, link.isNotBlank()) { read(link) }
                    } else TextButton(if (scanning) "Stop scanning" else "Scan the code", Modifier.fillMaxWidth(), if (scanning) Tone.Plain else Tone.Main) {
                        trouble = null
                        scanning = !scanning
                    }
                    TextButton(if (pasting) "Scan the code instead" else "Paste a link instead", Modifier.fillMaxWidth(), Tone.Quiet) {
                        trouble = null
                        scanning = false
                        pasting = !pasting
                    }
                }
            }
        }
    }
}
