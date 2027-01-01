package id.alignment.gray.screens.chat.dock

import androidx.compose.runtime.snapshotFlow
import id.alignment.gray.screens.chat.Draft
import id.alignment.gray.screens.chat.Note
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.json
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.row
import id.alignment.gray.wire.text
import id.alignment.gray.wire.texts
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

/** Keeps what the draft text leaves out, so that it outlives the app: files, notes, and messages that wait for their turn. */
class Unsent(private val draft: Draft, private val chat: () -> Chat?, private val place: () -> String) {
    private var at: String? = null
    private var held: String? = null
    private var job: Job? = null

    /** Waiting messages come back into the box. Sending them unasked could surprise, as the chat may have moved on. */
    fun bring() {
        val saved = drafts[place()]?.let { runCatching { json.parseToJsonElement(it).jsonObject }.getOrNull() } ?: return
        saved.text("text")?.let(draft::add)
        draft.files += saved.texts("files").filter { it !in draft.files }
        draft.notes += saved.objects("notes").map {
            Note(it.text("path").orEmpty(), it.text("lines").orEmpty(), it.text("quote").orEmpty(), it.text("text").orEmpty())
        }
    }

    fun follow(scope: CoroutineScope) {
        job = scope.launch { snapshotFlow { place() to said() }.collect { (at, said) -> save(at, said) } }
    }

    fun end() {
        job?.cancel()
        save(place(), said())
    }

    private fun save(to: String, said: String?) {
        if (to == at && said == held) return
        at?.takeIf { it != to && drafts[it] == held }?.let { drafts[it] = null }
        drafts[to] = said
        at = to
        held = said
    }

    private fun said(): String? {
        val chat = chat()
        val waiting = chat?.unsent.orEmpty()
        val text = (listOfNotNull(chat?.returned) + waiting.map { it.text }).filter { it.isNotBlank() }.joinToString("\n\n")
        val files = (draft.files + chat?.returnedFiles.orEmpty() + waiting.flatMap { it.files }).distinct()
        val notes = draft.notes.toList()
        if (text.isEmpty() && files.isEmpty() && notes.isEmpty()) return null
        return row {
            if (text.isNotEmpty()) put("text", text)
            put("files", JsonArray(files.map(::JsonPrimitive)))
            put("notes", JsonArray(notes.map { note ->
                row { put("path", note.path); put("lines", note.lines); put("quote", note.quote); put("text", note.text) }
            }))
        }.toString()
    }
}
