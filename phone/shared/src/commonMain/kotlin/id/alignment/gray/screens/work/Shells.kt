package id.alignment.gray.screens.work

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import id.alignment.gray.App
import id.alignment.gray.Store
import id.alignment.gray.screens.chat.Draft
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.long
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.text
import id.alignment.gray.wire.yes
import kotlin.io.encoding.Base64
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.put

private const val BURST = 32 * 1024

class Term(private val wire: Wire, val cwd: String, private var typed: String?) {
    var frame by mutableStateOf<Frame?>(null)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set
    var over by mutableStateOf(false)
        private set

    var live by mutableStateOf(false)
        private set

    private val lane = Dispatchers.Default.limitedParallelism(1)
    private val vt = Vt(80, 24)
    private var due = false
    private var fed = 0L
    private var quiet = false
    private var head = false

    private var id: String? = null
    private var next = 0L
    private var size: Pair<Int, Int>? = null
    private var joining: Job? = null

    private fun act(act: Vt.() -> String?) {
        App.scope.launch(lane) {
            val reply = vt.act()
            if (!reply.isNullOrEmpty()) send(reply)
            show()
        }
    }

    private fun show() {
        if (due) return
        due = true
        App.scope.launch(lane) {
            if (vt.held) delay(150)
            due = false
            frame = vt.frame()
        }
    }

    fun colors(ink: Int, page: Int) = act { this.ink = ink; this.page = page; null }

    fun size(cols: Int, rows: Int) {
        if (cols < 2 || rows < 1 || size == cols to rows) return
        size = cols to rows
        act { resize(cols, rows); null }
        id?.let { term -> wire.tell("term_size") { put("term", term); put("cols", cols); put("rows", rows) } }
        join()
    }

    fun join() {
        val (cols, rows) = size ?: return
        if (over || !wire.ready || joining?.isActive == true) return
        joining = App.scope.launch {
            try {
                val term = id ?: Shells.adopt(wire, cwd)?.also { quiet = true } ?: wire.ask("term_open") {
                    put("cwd", cwd)
                    put("cols", cols)
                    put("rows", rows)
                }.text("term")?.also { Shells.keep(wire, it) } ?: throw Trouble("The shell could not start")
                id = term
                wire.listen(term, ::hear)
                size?.let { (cols, rows) -> wire.ask("term_size") { put("term", term); put("cols", cols); put("rows", rows) } }
                wire.ask("term_watch") { put("term", term); put("after", next) }
                trouble = null
                live = true
                typed?.let { send(it) }
                typed = null
            } catch (why: Trouble) {
                val gone = why.message == "This terminal was closed."
                if (wire.ready) trouble = if (id != null || gone) why.message else "The shell could not start: ${why.message}"
                if (gone) {
                    id?.let { Shells.forget(wire, it) }
                    id = null
                    next = 0
                    act { fed = 0; feed("\u001bc".encodeToByteArray()); null }
                }
            }
        }
    }

    private fun hear(said: JsonObject) {
        if (said.yes("over")) {
            over = true
            Shells.drop(wire, this)
            return
        }
        val at = said.long("at") ?: return
        val data = said.text("data") ?: return
        next = at + data.length / 4 * 3 - data.takeLast(2).count { it == '=' }
        App.scope.launch(lane) {
            val bytes = Base64.decode(data)
            if (at > fed && fed > 0) vt.feed("\u001bc".encodeToByteArray())
            val from = if (at < fed) (fed - at).toInt() else 0
            if (from < bytes.size) {
                val reply = vt.feed(bytes, from)
                fed = at + bytes.size
                if (!quiet && reply.isNotEmpty()) send(reply)
            }
            if (bytes.size < BURST) quiet = false
            show()
        }
    }

    fun send(text: String) {
        App.scope.launch { id?.let { term -> wire.tell("term_send") { put("term", term); put("text", text) } } }
    }

    fun type(text: String) = act { follow(); text }
    fun press(key: Press, ctrl: Boolean, alt: Boolean, shift: Boolean) = act { follow(); encode(key, ctrl, alt, shift, keys) }
    fun paste(text: String) = act { follow(); paste(text) }
    fun scroll(by: Int) = act { scroll(by); null }
    fun wheel(by: Int, col: Int, row: Int) = act { wheel(by, col, row) }
    fun click(col: Int, row: Int) = act { click(col, row) }
    fun pick(col: Int, row: Int) = act { pick(col, row); head = false; null }
    fun hold(first: Boolean) = act { head = first; null }
    fun stretch(col: Int, row: Int, by: Int = 0) = act { if (by != 0) scroll(by); head = stretch(col, row, head); null }
    fun unpick() = act { unpick(); null }

    suspend fun picked() = withContext(lane) { vt.picked() }
    suspend fun read() = withContext(lane) { vt.read() }

    fun enter(command: String) {
        if (id == null) typed = command else send(command)
    }

    fun rest() {
        val term = id ?: return
        wire.unlisten(term)
        wire.tell("term_unwatch") { put("term", term) }
    }

    fun close() {
        val term = id ?: return
        id = null
        over = true
        wire.unlisten(term)
        wire.tell("term_close") { put("term", term) }
        Shells.forget(wire, term)
    }

    fun holds(term: String) = id == term
    fun forget() = id?.let { Shells.forget(wire, it) }
}

object Shells {
    private val all = ArrayList<Triple<Wire, Any, Term>>()
    private val store by lazy { Store("shells") }

    fun of(wire: Wire, cwd: String, draft: Draft?, typed: String?): Term {
        val key: Any = draft ?: cwd
        all.find { it.first === wire && it.second == key }?.third?.let { term ->
            typed?.let(term::enter)
            return term
        }
        return Term(wire, cwd, typed).also { all += Triple(wire, key, it) }
    }

    fun close(wire: Wire, draft: Draft?) {
        val found = all.find { draft != null && it.first === wire && it.second === draft } ?: return
        found.third.close()
        all -= found
    }

    fun drop(wire: Wire, term: Term) {
        term.forget()
        all.removeAll { it.first === wire && it.third === term }
    }

    private fun mine(wire: Wire) = store[wire.computer.id].orEmpty().split(' ').filter { it.isNotEmpty() }

    private fun save(wire: Wire, terms: List<String>) {
        if (!wire.forgotten) store[wire.computer.id] = terms.joinToString(" ")
    }

    fun keep(wire: Wire, term: String) {
        save(wire, mine(wire) + term)
    }

    fun forget(wire: Wire, term: String) {
        save(wire, mine(wire) - term)
    }

    suspend fun adopt(wire: Wire, cwd: String): String? {
        val mine = mine(wire)
        if (mine.isEmpty()) return null
        val live = wire.ask("term_list").objects("terminals").filter { !it.yes("over") }
        save(wire, mine.filter { term -> live.any { it.text("term") == term } })
        return live.find { row ->
            val term = row.text("term")
            term in mine && row.text("cwd") == cwd && all.none { it.third.holds(term.orEmpty()) }
        }?.text("term")
    }
}
