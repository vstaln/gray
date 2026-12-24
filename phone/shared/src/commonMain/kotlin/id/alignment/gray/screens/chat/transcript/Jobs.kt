package id.alignment.gray.screens.chat.transcript

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import id.alignment.gray.screens.home.title
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Link
import id.alignment.gray.wire.long
import id.alignment.gray.wire.text
import id.alignment.gray.wire.textRow
import id.alignment.gray.wire.yes
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonObject

fun connection(chat: Chat) = when (chat.wire.link) {
    is Link.Ready -> null
    is Link.Refused -> "${title(chat.wire)} no longer accepts this device."
    is Link.Off, is Link.Trying -> if (chat.loaded) "Lost the connection to ${title(chat.wire)}. Reconnecting." else null
}

@Composable
fun LineButton(text: String, icon: ImageVector, onClick: () -> Unit) = Row(
    Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 18.dp),
    Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
) {
    Glyph(icon, color = shade.mute, size = 18.dp)
    Words(text, Modifier.weight(1f), type.small, shade.mute, 1)
}

@Composable
fun JobsLine(chat: Chat) {
    val nav = nav
    val count = chat.jobs.size
    if (count > 0) LineButton("$count background job${if (count == 1) "" else "s"}", Icons.SquareTerminal) { nav.push(JobsScreen(chat)) }
}

class JobsScreen(private val chat: Chat) : Screen() {
    @Composable
    override fun Show() {
        val nav = nav
        Column(Modifier.fillMaxSize().background(shade.page).navigationBarsPadding()) {
            Bar("Background jobs", nav::back, connection(chat))
            val jobs = chat.jobs
            when {
                jobs.isEmpty() -> Box(Modifier.fillMaxSize(), Alignment.Center) {
                    when {
                        chat.jobless -> Empty("This version of Gray cannot list background jobs")
                        chat.counted -> Empty("No background jobs")
                        else -> Empty("Not known yet", "Background jobs appear here once you write in this chat or a turn runs.")
                    }
                }
                jobs.size == 1 -> Job(jobs[0], Modifier.weight(1f).padding(18.dp, 8.dp), Modifier.weight(1f))
                else -> LazyColumn(Modifier.weight(1f)) {
                    items(jobs, { it.text("id").orEmpty() }) { Job(it, Modifier.padding(18.dp, 8.dp), Modifier.heightIn(max = 260.dp)) }
                }
            }
        }
    }

    @Composable
    private fun Job(job: JsonObject, modifier: Modifier, room: Modifier) = Column(modifier, Arrangement.spacedBy(8.dp)) {
        val id = job.text("id").orEmpty()
        var asked by remember(id) { mutableStateOf(false) }
        LaunchedEffect(asked) {
            if (!asked) return@LaunchedEffect
            delay(5000)
            asked = false
        }
        val stopping = asked || job.yes("stopping")
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Words(id, Modifier.weight(1f, false), type.strong, lines = 1)
            Words(took(job.long("elapsed_ms") ?: 0), Modifier.weight(1f), type.small, shade.mute, 1)
            if (!chat.wire.looking) TextButton(if (stopping) "Stopping" else "Stop", enabled = !stopping) {
                asked = true
                chat.send(textRow("stop_job", "job" to id))
            }
        }
        val output = remember(job) { job.text("output").orEmpty().trimEnd().lines().takeLast(200).joinToString("\n") }
        val scroll = rememberScrollState(Int.MAX_VALUE)
        var end by remember { mutableStateOf(true) }
        LaunchedEffect(scroll.value) { if (scroll.isScrollInProgress) end = scroll.value >= scroll.maxValue - 24 }
        LaunchedEffect(output, scroll.maxValue) { if (end) scroll.scrollTo(scroll.maxValue) }
        SelectionContainer(room.fillMaxWidth().clip(corner).background(shade.code)) {
            Words(output.ifEmpty { "No output yet" }, Modifier.verticalScroll(scroll).padding(12.dp), type.code, shade.mute)
        }
    }
}
