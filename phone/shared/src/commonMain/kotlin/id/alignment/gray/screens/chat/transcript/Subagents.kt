package id.alignment.gray.screens.chat.transcript

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import id.alignment.gray.screens.ChatScreen
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Nav
import id.alignment.gray.ui.Sheet
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Panel
import id.alignment.gray.wire.text
import id.alignment.gray.wire.yes
import kotlinx.serialization.json.JsonObject

private fun state(status: String) = when (status) {
    "running" -> "Working"
    "completed" -> "Finished"
    "failed" -> "Failed"
    "stopped" -> "Stopped"
    "stopping" -> "Stopping"
    "stalled" -> "Stalled"
    "timeout" -> "Timed out"
    "lost" -> "Lost"
    "waiting", "queued" -> "Waiting"
    else -> status
}

private fun detail(sub: JsonObject) = listOf(
    state(sub.text("status").orEmpty()), sub.text("stats").orEmpty().substringBefore(" · "),
    sub.text(if (sub.yes("running")) "activity" else "error").orEmpty().lineSequence().first(),
).filter { it.isNotEmpty() }.joinToString(" · ")

private fun open(chat: Chat, sub: JsonObject, nav: Nav) {
    val session = sub.text("session").orEmpty()
    val name = sub.text("name").orEmpty()
    if (session.isEmpty()) chat.trouble = "$name has not started yet."
    else nav.push(ChatScreen(chat.wire, session, chat.cwd, name).also { it.chat?.agent = sub })
}

@Composable
fun SubagentLine(chat: Chat) {
    val nav = nav
    val here = chat.agent
    if (here != null) {
        if (!here.yes("running")) Words(detail(here), Modifier.padding(18.dp, 8.dp), type.small, shade.mute, 2)
        return
    }
    val mine = chat.agents.mine
    val busy = mine.count { it.yes("running") }
    if (mine.isEmpty()) return
    val count = if (busy > 0) busy else mine.size
    LineButton("$count subagent${if (count == 1) "" else "s"}${if (busy > 0) " working" else ""}", Icons.Subagents) {
        mine.singleOrNull()?.let { open(chat, it, nav) } ?: run { chat.panel = Panel.Agents }
    }
}

@Composable
fun AgentSheet(chat: Chat, onClose: () -> Unit) = Sheet(onClose) {
    val nav = nav
    val mine = chat.agents.mine
    Words("Subagent", Modifier.padding(horizontal = 20.dp), type.title)
    if (mine.isEmpty()) Empty("This chat has no subagents.")
    LazyColumn(Modifier.padding(vertical = 10.dp)) {
        items(mine, { it.text("target").orEmpty() }) { sub ->
            val icon = if (sub.text("status") == "completed") Icons.Check else if (sub.yes("running")) Icons.Working else Icons.Close
            ListRow(sub.text("name").orEmpty(), under = detail(sub), icon = icon) {
                onClose()
                open(chat, sub, nav)
            }
        }
    }
}
