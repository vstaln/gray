package id.alignment.gray.screens.chat.dock

import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import id.alignment.gray.App
import id.alignment.gray.Store
import id.alignment.gray.screens.chat.Draft
import id.alignment.gray.screens.home.HomeDoors
import id.alignment.gray.ui.Screen
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Link
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.here
import id.alignment.gray.wire.long
import id.alignment.gray.wire.nowhere
import id.alignment.gray.wire.origin
import id.alignment.gray.wire.text
import id.alignment.gray.wire.yes
import kotlin.io.encoding.Base64
import kotlin.uuid.Uuid
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.put

enum class Page { Where, Join, Attach, History, Models, Effort, Account, Limits, Usage, Folder, Branch, More }

data class Flash(val text: String, val bad: Boolean, val more: String? = null, val act: (() -> Unit)? = null)

class Sending(val file: Picked) {
    var share by mutableFloatStateOf(0f)
    var wrong by mutableStateOf<String?>(null)
    var job: Job? = null
}

val slash = Regex("^/([a-z][a-z0-9_:-]*)(\\s[\\s\\S]*)?$")
private val rewriting = setOf("undo", "redo", "retry", "compact")
internal val drafts = Store("drafts")

fun picture(path: String) = path.substringAfterLast('.', "").lowercase() in setOf("png", "jpg", "jpeg", "gif", "webp")

@Stable
class Seat(val wire: Wire, val draft: Draft, first: Chat?, folder: String?) {
    var chat by mutableStateOf(first)
        private set
    var talk by mutableStateOf(first?.let(::reach))
        private set
    private var chosen by mutableStateOf(folder)
    val folder get() = chosen ?: wire.origin ?: "~"
    private var shown by mutableStateOf<Page?>(null)
    var page
        get() = shown
        set(to) {
            shown = if (to != null && wire.nowhere) Page.Where else to
        }
    var starting by mutableStateOf(false)
        private set
    var flash by mutableStateOf<Flash?>(null)
    var meter by mutableStateOf(Meter())
    var stirred by mutableStateOf(false)
    var lane by mutableStateOf<String?>(null)
    var branch by mutableStateOf<String?>(null)
    val sending = mutableStateListOf<Sending>()
    val seen = mutableStateMapOf<String, ByteArray>()
    val stock = Stock.of(wire)

    val fresh = first == null
    private val turns = Mutex()
    val blank by derivedStateOf { fresh && chat?.items.isNullOrEmpty() && talk?.waiting.isNullOrEmpty() }
    private var saved = ""

    val cwd get() = chat?.cwd ?: folder
    val running get() = chat?.running == true
    val busy get() = sending.any { it.wrong == null }
    val status get() = chat?.hello
    val provider get() = status?.text("provider_id")
    val model get() = status?.text("model")
    val effort get() = status?.text("effort")
    private val spot get() = chat?.session?.takeIf { !blank } ?: "new:$cwd"
    private val place get() = "${wire.computer.id} $spot"
    private val unsent = Unsent(draft, { chat }) { "${wire.computer.id} unsent $spot" }

    init {
        if (draft.text.isEmpty()) draft.text = drafts[place].orEmpty()
        saved = draft.text
    }

    /** Brings back what the last run of the app still held, and holds on to the rest from now on. */
    fun mind() {
        unsent.bring()
        keep()
        unsent.follow(App.scope)
    }

    private fun reach(chat: Chat): Talk {
        if (!wire.looking) chat.changes = Doors.changes?.let { door -> { App.nav.push(door(this)) } }
        return Doors.talk?.invoke(chat) ?: Alone(chat)
    }

    fun start(): Chat = chat ?: Chat(wire, App.scope, null, folder).also {
        chat = it
        talk = reach(it)
    }

    fun move(to: String) {
        if (!blank || to == cwd) return
        drafts[place] = null
        chat?.leave()
        chat = null
        talk = null
        chosen = to
        branch = null
        saved = ""
        keep()
        if (draft.text.isNotEmpty()) start()
    }

    suspend fun twig() {
        if (wire.here) return
        branch = runCatching { wire.run(cwd, "git", "branch", "--show-current") }.getOrNull()?.takeIf { it.ok }?.out?.trim()?.ifEmpty { null }
    }

    fun leave() {
        keep()
        unsent.end()
        sending.forEach { it.job?.cancel() }
        chat?.leave()
    }

    fun keep() {
        if (draft.text == saved) return
        saved = draft.text
        drafts[place] = saved.ifBlank { null }
    }

    fun tell(text: String?, bad: Boolean = false) {
        flash = text?.let { Flash(it, bad) }
    }

    fun refused(instead: String): Boolean {
        val said = when {
            talk?.subagent == true -> "This is a subagent. You can only message or stop it."
            talk?.held != null -> "This chat is open in ${talk?.held}. $instead there."
            else -> return false
        }
        tell(said, true)
        return true
    }

    fun act(work: suspend () -> Unit) = App.scope.launch {
        try {
            work()
        } catch (why: Trouble) {
            tell(why.message, true)
        }
    }

    suspend fun look() {
        if (!fresh) chat?.look()
    }

    fun change(row: JsonObject) = act {
        look()
        start().request(row)
    }

    fun mention(path: String) {
        val from = draft.token()
        draft.input.edit {
            val at = from ?: selection.max
            val lead = if (from == null && at > 0 && !charAt(at - 1).isWhitespace()) " " else ""
            replace(at, selection.max, "$lead@$path ")
        }
    }

    fun attach(files: List<Picked>) = files.forEach { file ->
        val item = Sending(file)
        sending += item
        push(item)
    }

    fun again(item: Sending) {
        item.wrong = null
        push(item)
    }

    fun drop(item: Sending) {
        item.job?.cancel()
        sending -= item
    }

    private fun push(item: Sending) {
        item.job = App.scope.launch {
            try {
                val kept = if (picture(item.file.name)) ArrayList<ByteArray>() else null
                val path = turns.withLock {
                    wire.upload(item.file) { part, share ->
                        item.share = share
                        kept?.add(part)
                    }
                }
                if (kept != null) {
                    seen[path] = withContext(Dispatchers.Default) { joined(kept) }
                    draft.files += path
                } else mention(path)
                sending -= item
            } catch (stop: CancellationException) {
                throw stop
            } catch (why: Exception) {
                item.wrong = why.message ?: "The file could not be read."
            }
        }
    }

    fun submit(open: (Screen) -> Unit, back: () -> Unit) {
        val text = draft.text.trim()
        val files = draft.files.toList()
        val notes = draft.notes.toList()
        if (text.isEmpty() && files.isEmpty() && notes.isEmpty()) return
        if (wire.nowhere) return run { page = Page.Where }
        if (busy) return tell("Wait until the files have been sent.")
        if (files.isEmpty() && notes.isEmpty() && slash.matches(text)) when (route(text, open, back)) {
            null -> return
            true -> {
                Past.add(wire, text, files)
                draft.text = ""
                keep()
                return
            }
            false -> Unit
        }
        if (blank && !modelled()) return
        Past.add(wire, text, files)
        draft.text = ""
        draft.files.clear()
        draft.notes.clear()
        keep()
        flash = null
        val chat = start()
        chat.trouble = null
        chat.say((listOf(text) + notes.map { it.quoted() }).filter { it.isNotBlank() }.joinToString("\n\n"), files)
    }

    private fun modelled(): Boolean {
        if (stock.providers.isNotEmpty()) return true
        if (stock.catalog != null) {
            page = Page.Join
            return false
        }
        if (!wire.ready && !wire.here) return true
        if (!starting) App.scope.launch {
            starting = true
            withTimeoutOrNull(30_000) {
                snapshotFlow { wire.ready }.first { it }
                stock.models(cwd)
            }
            starting = false
            when {
                stock.catalog == null -> tell(stock.wrong ?: (wire.link as? Link.Trying)?.why ?: "Gray did not start. Try again.", true)
                stock.providers.isEmpty() -> page = Page.Join
                else -> submit(App.nav::push, App.nav::back)
            }
        }
        return false
    }

    private fun route(text: String, open: (Screen) -> Unit, back: () -> Unit): Boolean? {
        val name = text.drop(1).takeWhile { !it.isWhitespace() }
        val bare = text.length == name.length + 1
        val sheet = when (name) {
            "models", "model", "provider" -> Page.Models
            "effort" -> Page.Effort
            "usage", "limits", "usage-limits" -> Page.Limits
            else -> null
        }
        if (bare && sheet != null) {
            page = sheet
            return true
        }
        if (bare && name in setOf("account", "accounts")) {
            open(AccountsScreen(this))
            return true
        }
        when (name) {
            "new", "clear", "reset", "resume", "sessions" -> HomeDoors.slash(text, wire, App.nav, cwd)
            "quit", "exit" -> back()
            "agentsmd", "sys", "hehe" -> tell("/$name needs the terminal.")
            "machines", "machine", "remote", "settings", "update", "upgrade", "restart", "reboot" -> page(name, open)
            else -> {
                if (bare && name in setOf("theme", "plugins")) return page(name, open).let { true }
                return when {
                    refused("Run /$name") -> null
                    running && name in rewriting -> {
                        tell("Stop the current turn first.")
                        null
                    }
                    else -> false
                }
            }
        }
        return true
    }

    private fun page(name: String, open: (Screen) -> Unit) =
        Doors.page?.invoke(name, wire)?.let(open) ?: tell("/$name is not in the app yet.")
}

suspend fun Wire.upload(file: Picked, step: (ByteArray, Float) -> Unit): String {
    val key = Uuid.random().toString()
    var at = 0L
    var path: String? = null
    suspend fun send(part: ByteArray) {
        val data = withContext(Dispatchers.Default) { Base64.encode(part) }
        var tries = 0
        while (true) {
            try {
                val said = ask("upload") { put("key", key); put("name", file.name); put("at", at); put("data", data) }
                val held = said.long("held") ?: 0
                if (held != at + part.size) throw Trouble("The file could not be sent.")
                at = held
                path = said.text("path")
                break
            } catch (why: Trouble) {
                if (ready || ++tries > 20) throw why
                delay(1500)
            }
        }
        step(part, file.size?.takeIf { it > 0 }?.let { (at.toFloat() / it).coerceAtMost(1f) } ?: 0f)
    }
    file.parts().collect(::send)
    if (path == null) send(ByteArray(0))
    return path ?: throw Trouble("The file could not be sent.")
}

suspend fun Wire.load(path: String, most: Long = 40_000_000): ByteArray {
    val parts = ArrayList<ByteArray>()
    var at = 0L
    while (true) {
        val said = ask("fetch") { put("path", path); put("at", at) }
        if ((said.long("size") ?: 0) > most) throw Trouble("This file is too large.")
        val part = withContext(Dispatchers.Default) { Base64.decode(said.text("data").orEmpty()) }
        parts += part
        at += part.size
        if (!said.yes("more") || part.isEmpty()) break
    }
    return withContext(Dispatchers.Default) { joined(parts) }
}

private fun joined(parts: List<ByteArray>): ByteArray {
    val all = ByteArray(parts.sumOf { it.size })
    var at = 0
    for (part in parts) {
        part.copyInto(all, at)
        at += part.size
    }
    return all
}
