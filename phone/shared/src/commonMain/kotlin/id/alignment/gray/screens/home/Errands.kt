package id.alignment.gray.screens.home

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import id.alignment.gray.App
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Sheet
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.long
import id.alignment.gray.wire.obj
import id.alignment.gray.wire.text
import id.alignment.gray.wire.textRow
import id.alignment.gray.wire.with
import id.alignment.gray.wire.yes
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

private const val FAILED = "Gray could not do this"

object Errands {
    suspend fun copy(wire: Wire, id: String, cwd: String?): String {
        val folder = "${wire.home ?: throw Trouble(FAILED)}/.gray/gui"
        val path = "$folder/copy-$id.md"
        wire.run(null, "mkdir", "-p", folder)
        val said = aside(wire, id, cwd, line("/export $path"))
        try {
            return fetch(wire, path).decodeToString()
        } catch (_: Trouble) {
            throw Trouble(said.first.firstOrNull { it.isNotBlank() } ?: FAILED)
        } finally {
            wire.tell("run") { putJsonArray("argv") { add("rm"); add("-f"); add(path) }; put("seconds", 10) }
        }
    }

    suspend fun export(wire: Wire, id: String, cwd: String?): String {
        val said = aside(wire, id, cwd, line("/export md")).first
        return said.firstOrNull { it.startsWith("exported ") && " to " in it }?.substringAfter(" to ")?.trim()
            ?: throw Trouble(said.firstOrNull { it.isNotBlank() } ?: FAILED)
    }

    suspend fun fork(wire: Wire, id: String, cwd: String?): String {
        val (said, answers) = aside(wire, id, cwd, line("/fork"), textRow("status"), textRow("resume", "session" to id))
        return answers.firstOrNull { it.obj("status") != null }?.text("session_id")?.takeIf { it != id }
            ?: throw Trouble(said.firstOrNull { it.isNotBlank() } ?: FAILED)
    }

    private fun line(text: String) = textRow("command", "line" to text)

    private suspend fun aside(wire: Wire, id: String, cwd: String?, vararg rows: JsonObject): Pair<List<String>, List<JsonObject>> {
        if (id in wire.working) throw Trouble("Wait until this chat has finished.")
        if (cwd != null && !wire.run(null, "test", "-d", cwd).ok) throw Trouble("The folder of this chat is gone.")
        val sub = wire.next()
        val done = CompletableDeferred<Unit>()
        val said = ArrayList<String>()
        val answers = ArrayList<JsonObject>()
        var open = false
        fun fail(why: String?) = done.completeExceptionally(Trouble(why?.ifBlank { null } ?: "This chat could not be opened"))
        wire.listen(sub) { heard ->
            val body = heard.obj("said")
            val row = body?.obj("row")
            when {
                heard.yes("closed") -> fail(null)
                body?.text("type") == "attached" -> {
                    open = true
                    rows.forEachIndexed { n, row ->
                        val k = n + 1L
                        wire.tell("send") { put("sub", sub); put("k", k); put("row", row.with("id" to JsonPrimitive(k))) }
                    }
                }
                body?.text("error") != null -> fail(body.text("error"))
                row == null || !open -> Unit
                row.text("type") == "stopped" -> fail(row.text("text"))
                row.text("type") == "say" -> row.text("text")?.let { said += it }
                row.text("type") == "result" && row.long("req") != null -> {
                    if (!row.yes("ok")) fail(row.text("error"))
                    answers += row
                    if (answers.size == rows.size) done.complete(Unit)
                }
            }
        }
        val unwatch = wire.watch { on -> if (!on) fail("The connection dropped.") }
        try {
            wire.ask("open") {
                put("sub", sub)
                put("client", "aside-$sub")
                put("session", id)
                cwd?.let { put("cwd", it) }
            }
            withTimeoutOrNull(90_000) { done.await() } ?: throw Trouble("Gray took too long to answer.")
        } finally {
            unwatch()
            wire.unlisten(sub)
            wire.tell("close") { put("sub", sub) }
        }
        return said to answers
    }
}

fun fileName(title: String) = title.replace(Regex("[^\\p{L}\\p{N} ._-]"), "").trim().take(60).ifEmpty { "chat" }

@Composable
fun ColumnScope.ErrandRows(wire: Wire, id: String, cwd: String?, title: String, onClose: () -> Unit) {
    val nav = nav
    val clip = LocalClipboardManager.current
    fun go(act: suspend () -> Unit) {
        onClose()
        App.scope.launch { trying(act) }
    }
    ListRow("Copy chat", icon = Icons.Copy) {
        go {
            val text = Errands.copy(wire, id, cwd)
            if (text.length > 200_000) share("${fileName(title)}.md", text.encodeToByteArray()) else {
                clip.setText(AnnotatedString(text))
                Flash.show("Copied")
            }
        }
    }
    ListRow("Export", icon = Icons.FileText) {
        go {
            val path = Errands.export(wire, id, cwd)
            Flash.show("Exported to $path")
            share(path.substringAfterLast('/'), fetch(wire, path))
        }
    }
    ListRow("Fork", icon = Icons.Branch) {
        go {
            val fork = Errands.fork(wire, id, cwd)
            Tabs.of(wire).open(nav, fork, cwd, "$title (fork)", true)
            Flash.show("Forked")
            Shelf.of(wire).load()
        }
    }
}

@Composable
fun ChatMenu(wire: Wire, chat: Listed, onRename: () -> Unit, onClose: () -> Unit) = Sheet(onClose, true) {
    val shelf = Shelf.of(wire)
    val nav = nav
    fun go(act: () -> Unit) {
        onClose()
        act()
    }
    Column(Modifier.verticalScroll(rememberScrollState()).navigationBarsPadding()) {
        Words(chat.title, Modifier.padding(18.dp, 4.dp, 18.dp, 10.dp), type.strong)
        ListRow("Open in new tab", icon = Icons.Plus) { go { Tabs.of(wire).open(nav, chat, true) } }
        ListRow(if (chat.id in shelf.pins) "Unpin" else "Pin", icon = Icons.Pin) { go { shelf.pin(chat.id) } }
        if (!wire.looking) ListRow("Rename", icon = Icons.Compose) { go(onRename) }
        ListRow(if (chat.id in shelf.archive) "Unarchive" else "Archive", icon = Icons.Archive) { go { shelf.store(chat.id) } }
        if (!wire.looking) ErrandRows(wire, chat.id, chat.cwd, chat.title, onClose)
    }
}

@Composable
fun RenameSheet(wire: Wire, chat: Listed, onClose: () -> Unit) = Sheet(onClose, true) {
    var name by remember { mutableStateOf(TextFieldValue(chat.title, TextRange(0, chat.title.length))) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    fun keep() {
        onClose()
        if (name.text.trim() != chat.title) App.scope.launch { trying { Shelf.of(wire).rename(chat.id, name.text) } }
    }
    Column(Modifier.fillMaxWidth().padding(18.dp, 4.dp, 18.dp, 14.dp).navigationBarsPadding().imePadding(), Arrangement.spacedBy(12.dp)) {
        Words("Rename", style = type.title)
        BasicTextField(
            name, { name = it }, Modifier.fillMaxWidth().focusRequester(focus).semantics { contentDescription = "Name" }
                .clip(corner).background(shade.page).padding(14.dp, 13.dp),
            singleLine = true, textStyle = type.body.copy(color = shade.text), cursorBrush = SolidColor(shade.accent),
            keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions { keep() },
        )
        TextButton("Save", Modifier.fillMaxWidth(), Tone.Main, onClick = ::keep)
    }
}
