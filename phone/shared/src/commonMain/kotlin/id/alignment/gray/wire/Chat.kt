package id.alignment.gray.wire

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Clock
import kotlin.uuid.Uuid
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put

sealed interface Item {
    val key: String

    data class User(
        override val key: String, val text: String, val files: List<String>, val waiting: Boolean = false,
        val at: Long? = null, val state: String? = null, val steer: Boolean = false,
    ) : Item
    data class Text(override val key: String, val text: String, val live: Boolean = false) : Item
    data class Thinking(override val key: String, val text: String, val live: Boolean = false) : Item
    data class Tool(override val key: String, val id: String, val row: JsonObject, val done: Boolean) : Item {
        val name get() = row.text("name").orEmpty()
        val args by lazy {
            row.obj("args") ?: row.text("args")?.let { runCatching { json.parseToJsonElement(it) as? JsonObject }.getOrNull() }
        }
        val output get() = row.text("output")
        val exit by lazy {
            (row["exit"] as? JsonPrimitive)?.contentOrNull?.removePrefix("exit ")?.takeIf { it.isNotEmpty() && it != "0" }?.let { "exit $it" }
        }
        val failed get() = row.yes("is_error") || exit != null
    }
    data class Fold(override val key: String, val kind: String, val row: JsonObject, val steer: Boolean = false) : Item
    data class Note(override val key: String, val text: String, val level: String = "info", val retry: Boolean = false) : Item {
        val bad get() = level == "error"
    }
    data class End(override val key: String, val row: JsonObject) : Item
    data class Ask(override val key: String, val id: String, val row: JsonObject) : Item
}

enum class Panel { Find, Undo, Jobs, Agents }

private const val SILENT = "The chat stopped before it heard this."
private const val FAILED = "That did not work."
private const val NO_MODEL = "No model is connected. Open the model menu to connect one."
private const val OPEN_ELSEWHERE = "already open in another process"

private val REWRITES = setOf("undo", "redo", "retry", "compact")
private val SLASH = Regex("^/[a-zA-Z][^\\s/]*(\\s[\\s\\S]*)?$")

fun clock() = Clock.System.now().toEpochMilliseconds()

private class Owed(val row: JsonObject, val node: Item.User?, val done: CompletableDeferred<JsonObject>?) {
    val type get() = row.text("type")
    var seen = false
    var taken = false
}

class Chat(val wire: Wire, private val scope: CoroutineScope, session: String?, private val folder: String?) {
    val items = mutableStateListOf<Item>()
    val queued = mutableStateListOf<Item.User>()
    var session by mutableStateOf(session)
        private set
    var hello by mutableStateOf<JsonObject?>(null)
        private set
    var usage by mutableStateOf<JsonObject?>(null)
        private set
    var statuses by mutableStateOf<List<JsonObject>>(emptyList())
        private set
    var unconfigured by mutableStateOf(false)
        private set
    var running by mutableStateOf(false)
        private set
    var since by mutableLongStateOf(0)
        private set
    var live by mutableStateOf(false)
        private set
    var loaded by mutableStateOf(session == null)
        private set
    var trouble by mutableStateOf<String?>(null)
    var returned by mutableStateOf<String?>(null)
    var returnedFiles by mutableStateOf<List<String>>(emptyList())
    var earlier by mutableIntStateOf(0)
        private set
    var held by mutableStateOf<String?>(null)
        private set
    var looked by mutableStateOf(false)
        private set
    var agent by mutableStateOf<JsonObject?>(null)
    var jobs by mutableStateOf<List<JsonObject>>(emptyList())
        private set
    var jobless by mutableStateOf(false)
        private set
    var counted by mutableStateOf(false)
        private set
    var from by mutableStateOf<String?>(null)
        private set
    var panel by mutableStateOf<Panel?>(null)
    var changes by mutableStateOf<(() -> Unit)?>(null)

    val cwd get() = hello?.text("cwd") ?: folder
    private val restarted get() = "Gray on ${wire.computer.name} was restarted, so this chat stopped there."

    val agents = Agents(this)

    private val client = Uuid.random().toString()
    private val owed = LinkedHashMap<Long, Owed>()
    private val steers = HashMap<String, Long>()
    private val backs = HashMap<String, Back>()
    private val relays = HashMap<String, Relayed>()
    private var made = 0L
    private var k = 0L
    private var sub = 0L
    private var chat: String? = null
    private var after: Long? = null
    private var boot: String? = null
    private var rebooted = false
    private var broken = false
    private var tried = false
    private var left = false
    private var jumping = false
    private var spoke = false
    private var rewriting = false
    private var opened = 0L
    private var stamp: String? = null
    private var tree: String? = null
    private val heap = StringBuilder()
    private var musing = false
    private var flusher: Job? = null
    private var poller: Job? = null
    private val unwatch = wire.watch { on -> if (on) open() else fall() }

    private enum class Back { Edit, Drop, Later }
    private class Relayed(var id: String?, var gone: Long = 0)

    fun leave() {
        left = true
        unwatch()
        shut(sub)
        sub = 0
    }

    fun retry() {
        trouble = null
        broken = false
        if (wire.ready) open() else wire.hurry()
    }

    fun say(text: String, files: List<String> = emptyList()) {
        val item = Item.User(key(), text, files, waiting = true)
        when {
            !wire.ready -> {
                trouble = "Not connected to ${wire.computer.name}. Try again when it is back."
                giveBack(listOf(item))
                wire.hurry()
            }
            agent != null || held != null -> relay(item)
            running || queued.isNotEmpty() -> {
                val steers = files.isEmpty() && !command(text)
                queued += item.copy(state = if (steers) NEXT else LATER)
                if (running) pass() else after(true)
            }
            else -> dispatch(item)
        }
    }

    fun stop() {
        val sub = agent
        when {
            sub != null -> scope.launch {
                val why = agents.stop(sub)
                if (why != null) trouble = "The subagent was not stopped: $why."
            }
            held != null -> trouble = refusal("Stop it")
            else -> {
                queued.filter { it.key !in steers }.let { mine ->
                    queued.removeAll(mine)
                    giveBack(mine)
                }
                unqueue(queued.map { it.key }, Back.Edit)
                push(textRow("interrupt"))
            }
        }
    }

    fun defer(key: String) {
        val at = queued.indexOfFirst { it.key == key }
        val item = queued.getOrNull(at) ?: return
        when {
            key in steers -> unqueue(listOf(key), Back.Later)
            item.state == NEXT -> queued[at] = item.copy(state = LATER)
            item.files.isEmpty() && !command(item.text) -> {
                queued[at] = item.copy(state = NEXT)
                if (running) pass()
            }
        }
    }

    fun jump(key: String) {
        val item = queued.find { it.key == key } ?: return
        if (!running || held != null) return
        jumping = true
        if (item.files.isEmpty() && !command(item.text)) steer(item) else {
            queued.remove(item)
            queued.add(0, item)
        }
        push(textRow("interrupt"))
    }

    fun recall(key: String, edit: Boolean = true) {
        val item = queued.find { it.key == key } ?: return
        val relay = relays[key]
        when {
            key in steers -> unqueue(listOf(key), if (edit) Back.Edit else Back.Drop)
            relay == null -> {
                queued.remove(item)
                if (edit) giveBack(listOf(item))
            }
            item.state == DELIVERED -> scope.launch {
                val id = relay.id ?: return@launch
                val done = runCatching { wire.run(null, "sh", "-c", WITHDRAW, "sh", session.orEmpty(), id).ok }.getOrDefault(false)
                if (done && queued.removeAll { it.key == key }) {
                    relays.remove(key)
                    if (edit) giveBack(listOf(item))
                }
            }
        }
    }

    fun send(row: JsonObject) {
        when (row.text("type")) {
            "interrupt" -> return stop()
            "command" -> if (running && held == null) {
                queued += Item.User(key(), row.text("line").orEmpty(), emptyList(), waiting = true, state = LATER)
                return
            }
        }
        if (held != null || agent != null) trouble = refusal(instead(row)) else push(row)
    }

    suspend fun request(row: JsonObject): JsonObject {
        if (held != null || agent != null) throw Trouble(refusal(instead(row)))
        val done = CompletableDeferred<JsonObject>()
        push(row, done = done)
        val said = done.await()
        if (!said.yes("ok")) throw Trouble(said.text("error") ?: FAILED)
        return said
    }

    suspend fun answer(ask: Item.Ask, answers: JsonObject) {
        request(row { put("type", "approve"); ask.row["ask_id"]?.let { put("ask_id", it) }; put("answers", answers) })
        items.removeAll { it is Item.Ask && it.id == ask.id }
    }

    suspend fun older() {
        val before = earlier
        if (before == 0 || !live) return
        val said = wire.ask("earlier") { put("sub", sub); put("before", before) }
        if (earlier != before) return
        val from = said.long("earlier")?.toInt() ?: 0
        items.addAll(0, past(said.objects("items"), from, false))
        earlier = from
    }

    fun reread(rows: List<JsonObject>) {
        flush()
        fill(past(rows, 0, false), 0)
        items.removeAll { it is Item.Ask }
    }

    fun ask() {
        if (!live || held != null || agent != null || wire.looking) return
        push(textRow("status"))
    }

    fun refusal(instead: String) = when {
        agent != null -> "This is a subagent. You can only message or stop it."
        else -> "This chat is open in ${held ?: "another window"}. $instead there."
    }

    suspend fun look() {
        val id = session ?: return
        if (!live || wire.looking || left) return
        val waits = relays.filter { it.value.id != null && it.value.gone == 0L }
        val ids = waits.values.mapNotNull { it.id }
        val said = wire.run(null, "sh", "-c", LOOK, "sh", id, *ids.toTypedArray(), seconds = 20).out.lines()
        if (said.size < 4 || !live) return
        val (now, runs, who, busy) = said
        agents.look(runs)
        val place = when (who) {
            "terminal" -> "a terminal"
            "window" -> "another window"
            else -> null
        }
        val was = held
        val changed = stamp != null && stamp != now
        stamp = now
        if (agent != null) {
            held = null
            val mine = agents.here ?: agent
            agent = mine
            running = mine?.yes("running") == true
            if (changed) refresh()
            sweep()
            return
        }
        held = place
        looked = true
        when {
            place != null -> {
                jobs = emptyList()
                if (was == null || changed) refresh()
                val working = busy == "busy" && items.lastOrNull().let { it !is Item.Text && it !is Item.End && it != null }
                if (running != working) {
                    running = working
                    if (working) since = lately()
                }
                ids.forEachIndexed { n, send -> settled(waits.keys.elementAt(n), send, said.getOrNull(4 + n)) }
                sweep()
            }
            was != null -> takeOver()
            who == "ours" -> stamp = null
            changed && !running && owed.isEmpty() -> refresh()
        }
    }

    private fun lately() = items.filterIsInstance<Item.User>().lastOrNull()?.at ?: clock()

    private fun settled(key: String, send: String, fate: String?) {
        val at = queued.indexOfFirst { it.key == key }
        if (at < 0 || relays[key]?.id != send) return
        if (fate == "taken") {
            queued[at] = queued[at].copy(state = QUEUED)
            relays[key]?.gone = clock()
        }
    }

    private fun sweep() {
        val said = items.takeLast(40).filterIsInstance<Item.User>()
        queued.removeAll { item ->
            val relay = relays[item.key]?.takeIf { it.gone > 0 } ?: return@removeAll false
            val gone = said.any { it.text.contains(item.text.trim()) } ||
                !running && clock() - relay.gone > LINGER
            if (gone) relays.remove(item.key)
            gone
        }
    }

    private suspend fun takeOver() {
        running = false
        refresh()
        val back = ArrayList<Item.User>()
        for (item in queued.toList()) {
            val relay = relays[item.key] ?: continue
            val id = relay.id ?: continue
            val taken = relay.gone > 0 || !wire.run(null, "sh", "-c", WITHDRAW, "sh", session.orEmpty(), id).ok
            relays.remove(item.key)
            queued.removeAll { it.key == item.key }
            if (!taken) back += item.copy(state = LATER)
        }
        queued.addAll(0, back)
        after(true)
    }

    private fun relay(item: Item.User) {
        val sub = agent
        val refused = when {
            sub == null -> null
            !sub.yes("managed") -> "This subagent cannot take messages."
            item.files.isNotEmpty() -> "Files cannot be sent to a subagent."
            else -> null
        }
        if (refused != null) {
            trouble = refused
            return giveBack(listOf(item))
        }
        queued += item.copy(state = SENDING)
        val note = Relayed(null)
        relays[item.key] = note
        scope.launch {
            val why = try {
                if (sub != null) agents.steer(sub, item.text) else {
                    val files = item.files.flatMap { listOf("--attach", it) }
                    val ran = wire.run(cwd, "gray", "send", "--from", "Gray window", *files.toTypedArray(), "--", session.orEmpty(), item.text)
                    note.id = runCatching { (json.parseToJsonElement(ran.out) as JsonObject).text("id") }.getOrNull()
                    if (ran.ok && note.id != null) null else unsent(ran)
                }
            } catch (why: Trouble) {
                why.message.orEmpty().trimEnd('.')
            }
            val at = queued.indexOfFirst { it.key == item.key }
            if (at < 0) return@launch
            if (why == null) {
                trouble = null
                queued[at] = queued[at].copy(state = if (sub != null) QUEUED else DELIVERED)
                if (sub != null) note.gone = clock()
            } else {
                trouble = "The message was not sent: $why."
                queued.removeAt(at)
                relays.remove(item.key)
                giveBack(listOf(item))
            }
        }
    }

    private fun unsent(ran: Ran): String {
        val line = ran.last() ?: return "the gateway plugin did not answer"
        return if ("install plugin gateway" in line) "the gateway plugin is not installed" else line
    }

    private fun instead(row: JsonObject) = when (row.text("type")) {
        "set_model" -> if ("model" in row) "Change the model" else "Change the effort"
        "command" -> "Run /${name(row.text("line").orEmpty())}"
        "interrupt" -> "Stop it"
        else -> "Do this"
    }

    private fun key() = "i${++made}"

    private fun command(text: String) = SLASH.matches(text)

    private fun name(line: String) = line.removePrefix("/").trim().split(Regex("\\s")).first()

    private fun dispatch(item: Item.User) {
        val shown = item.copy(waiting = true, state = null)
        val slash = item.files.isEmpty() && command(item.text)
        rewriting = slash && name(item.text) in REWRITES
        if (!rewriting) items += shown
        spoke = false
        if (!slash) begun(clock())
        push(
            if (slash) textRow("command", "line" to item.text) else row {
                put("type", "prompt")
                put("text", item.text)
                if (item.files.isNotEmpty()) put("attachments", JsonArray(item.files.map(::JsonPrimitive)))
            },
            shown,
        )
    }

    private fun begun(at: Long) {
        running = true
        since = at
        val cwd = cwd
        tree = null
        from = null
        if (cwd != null && !wire.looking) scope.launch {
            tree = runCatching { wire.serve("tree") { put("cwd", cwd) }.text("tree") }.getOrNull()
            from = tree
        }
    }

    private fun steer(item: Item.User) {
        if (item.key in steers) return
        push(textRow("steer", "text" to item.text), item)
        steers[item.key] = k
    }

    private fun pass() = queued.filter { it.state == NEXT }.forEach(::steer)

    private fun unqueue(keys: List<String>, back: Back) {
        val asked = keys.mapNotNull { key -> steers[key]?.also { backs[key] = back } }
        if (asked.isNotEmpty()) push(row { put("type", "unqueue"); put("requests", JsonArray(asked.map(::JsonPrimitive))) })
    }

    private fun takenBack(row: JsonObject) {
        val removed = row.list("removed").mapNotNull { (it as? JsonPrimitive)?.contentOrNull?.toLongOrNull() }
        val edits = ArrayList<Item.User>()
        for (item in queued.toList()) {
            val sent = steers[item.key]
            val back = backs.remove(item.key)
            if (sent == null || sent !in removed || back == null) continue
            steers.remove(item.key)
            owed.remove(sent)
            val at = queued.indexOf(item)
            if (back == Back.Later) queued[at] = item.copy(state = LATER) else queued.removeAt(at)
            if (back == Back.Edit) edits += item
        }
        giveBack(edits)
        if (!running) after(true)
    }

    private fun used(text: String): List<Item.User> {
        val sent = queued.filter { it.key in steers }
        val exact = sent.firstOrNull { it.text.trim() == text.trim() }
        val gone = exact?.let(::listOf) ?: sent.filter { it.text in text }
        gone.forEach { steers.remove(it.key)?.let(owed::remove) }
        queued.removeAll(gone)
        return gone
    }

    private fun after(normal: Boolean) {
        if (running) return
        if (!normal && !jumping) {
            val mine = queued.filter { it.key !in steers && it.key !in relays }
            queued.removeAll(mine)
            return giveBack(mine)
        }
        jumping = false
        if (queued.none { it.key in steers || it.key in relays }) queued.removeFirstOrNull()?.let(::dispatch)
    }

    private fun push(said: JsonObject, node: Item.User? = null, done: CompletableDeferred<JsonObject>? = null) {
        if (wire.looking) {
            done?.complete(row { put("ok", false); put("error", "This device can only look at chats.") })
            return
        }
        val k = ++k
        val sent = Owed(said.with("id" to JsonPrimitive(k)), node, done)
        owed[k] = sent
        if (live) pass(k, sent.row) else if (sub == 0L) {
            broken = false
            open()
            if (sub == 0L && !left && !wire.ready) wire.hurry()
        }
    }

    private fun pass(k: Long, row: JsonObject) {
        scope.launch {
            try {
                wire.ask("send") { put("sub", sub); put("k", k); put("row", row) }
                owed[k]?.taken = true
            } catch (why: Trouble) {
                if (wire.ready && live) settle(k, row { put("ok", false); put("error", why.message) })
            }
        }
    }

    /** The computer had this and then lost it in a restart. Sending it again could do the work twice. */
    private fun forget(k: Long) {
        val sent = owed.remove(k) ?: return
        sent.done?.complete(row { put("ok", false); put("error", SILENT) })
        if (sent.type == "command") rewriting = false
        sent.node?.let(::undo)
        if (sent.node != null || sent.done != null) trouble = restarted
    }

    private fun settle(k: Long, said: JsonObject) {
        val sent = owed[k] ?: return
        val ok = said.yes("ok")
        if (said.yes("queued") && ok) {
            val node = sent.node ?: return
            if (sent.type == "prompt" && items.removeAll { it.key == node.key }) {
                queued += node.copy(state = NEXT)
                steers[node.key] = k
            }
            return
        }
        owed.remove(k)
        sent.done?.let { it.complete(said); return }
        when (sent.type) {
            "history" -> if (ok && !running) reread(said.objects("items"))
            "unqueue" -> return if (ok) takenBack(said) else backs.clear()
            "jobs" -> return listed(said)
            "stop_job" -> seeJobs()
            "status" -> if (ok) said.obj("status")?.let { greet(it); seeJobs() }
            "set_model" -> {
                if (ok) {
                    trouble = null
                    unconfigured = false
                    val now = listOf("model", "effort").mapNotNull { key -> (said[key] ?: sent.row[key])?.let { key to it } }
                    hello = hello?.with(*now.toTypedArray())
                }
                push(textRow("status"))
            }
            "command" -> {
                if (rewriting) push(textRow("history")) else if (ok) sent.node?.let(::close)
                rewriting = false
                push(textRow("status"))
            }
        }
        if (ok) return
        val node = sent.node
        if (sent.type == "prompt" && said.text("turn_id") != null) return
        trouble = said.text("error")?.takeIf { it != "no_provider" } ?: if (sent.type == "prompt") return else FAILED
        node?.let(::undo)
    }

    private fun undo(node: Item.User) {
        steers.remove(node.key)
        val idle = items.lastOrNull()?.key == node.key
        if (items.removeAll { it.key == node.key && it is Item.User && it.waiting } or queued.removeAll { it.key == node.key }) {
            if (idle) running = false
            giveBack(listOf(node))
        }
    }

    private fun close(node: Item.User) {
        val last = items.lastOrNull()
        if (last?.key != node.key) return confirm(node.key)
        confirm(node.key)
        val name = name(node.text)
        items += Item.Note(key(), if (spoke) "/$name has nothing to show." else "/$name needs the terminal.")
    }

    private fun confirm(key: String) {
        val at = items.indexOfFirst { it.key == key }
        (items.getOrNull(at) as? Item.User)?.let { items[at] = it.copy(waiting = false) }
    }

    private fun giveBack(mine: List<Item.User>) {
        if (mine.isEmpty()) return
        returnedFiles = returnedFiles + mine.flatMap { it.files }
        val text = mine.map { it.text }.filter { it.isNotBlank() }.joinToString("\n\n")
        if (text.isNotEmpty()) returned = listOfNotNull(returned, text).joinToString("\n\n")
    }

    private fun seeJobs() {
        if (owed.values.none { it.type == "jobs" } && !jobless) push(textRow("jobs"))
    }

    private fun listed(said: JsonObject) {
        jobless = !said.yes("ok")
        counted = true
        jobs = if (jobless) emptyList() else said.objects("jobs")
        if (jobs.isNotEmpty() && poller?.isActive != true) poller = scope.launch {
            while (jobs.isNotEmpty() && live && !left) {
                delay(1000)
                if (wire.visible && live) seeJobs()
            }
        }
    }

    private fun greet(row: JsonObject) {
        hello = JsonObject(hello.orEmpty() + row)
        if ("unconfigured" in row) unconfigured = row.yes("unconfigured")
        state(row)
    }

    private fun state(row: JsonObject) {
        statuses = row.obj("statuses")?.map { (name, value) ->
            row { put("name", name); put("text", (value as? JsonPrimitive)?.contentOrNull ?: value.toString()) }
        } ?: if ("statuses" in row) row.objects("statuses") else return
    }

    private fun shut(old: Long) {
        if (old == 0L) return
        wire.unlisten(old)
        wire.tell("close") { put("sub", old) }
    }

    private fun fall() {
        sub = 0
        live = false
        looked = false
    }

    private fun refresh() {
        if (owed.isNotEmpty() || sub == 0L) return
        val old = sub
        chat = null
        after = null
        sub = 0
        open()
        shut(old)
    }

    private fun open() {
        if (left || broken || sub != 0L || !wire.ready) return
        if (session == null && tried && chat == null) {
            trouble = "The connection dropped before the chat started. Check your chats before sending this again."
            return
        }
        tried = true
        val mine = wire.next()
        sub = mine
        opened = clock()
        wire.listen(mine) { if (sub == mine) hear(it) }
        scope.launch {
            try {
                val said = wire.ask("open") {
                    put("sub", mine)
                    put("client", client)
                    session?.let { put("session", it) }
                    cwd?.let { put("cwd", it) }
                    chat?.let { put("chat", it); after?.let { at -> put("after", at) } }
                }
                val now = said.text("boot")
                rebooted = boot != null && now != boot && running
                boot = now
            } catch (why: Trouble) {
                wire.unlisten(mine)
                if (sub != mine) return@launch
                fall()
                if (wire.ready) {
                    broken = true
                    trouble = why.message
                }
            }
        }
    }

    private fun hear(said: JsonObject) {
        if (said.yes("closed")) {
            wire.unlisten(sub)
            fall()
            if (!left && !broken) scope.launch { delay(maxOf(1000, 4000 - (clock() - opened))); open() }
            return
        }
        val body = said.obj("said") ?: return
        val row = body.obj("row")
        when {
            body.text("type") == "attached" -> {
                val now = body.text("chat")
                if (now != chat) after = null
                chat = now
                live = true
                val seen = body.long("seen") ?: 0
                owed.entries.toList().forEach { (k, sent) ->
                    if (k <= seen) sent.seen = true else if (sent.taken) forget(k) else pass(k, sent.row)
                }
            }
            row != null -> {
                val n = body.long("n") ?: 0
                val type = row.text("type")
                if (type == "stopped" && n == 0L) broken = true
                else if (type == "snapshot") after = n
                else if (n <= (after ?: -1)) return
                else after = n
                heard(row, type)
            }
            body.text("error") != null -> {
                broken = true
                trouble = body.text("error")
            }
        }
    }

    private fun flush() {
        flusher?.cancel()
        if (heap.isEmpty()) return
        val more = heap.toString()
        heap.clear()
        val last = items.lastOrNull()
        when {
            musing && last is Item.Thinking && last.live -> items[items.lastIndex] = last.copy(text = last.text + more)
            !musing && last is Item.Text && last.live -> items[items.lastIndex] = last.copy(text = last.text + more)
            more.isBlank() -> {}
            else -> {
                still()
                items += if (musing) Item.Thinking(key(), more.trimStart(), true) else Item.Text(key(), more.trimStart(), true)
            }
        }
    }

    private fun still() {
        val last = items.lastOrNull()
        if (last is Item.Text && last.live) items[items.lastIndex] = last.copy(live = false)
        if (last is Item.Thinking && last.live) items[items.lastIndex] = last.copy(live = false)
    }

    private fun stream(delta: String, thinking: Boolean) {
        if (heap.isNotEmpty() && thinking != musing) flush()
        musing = thinking
        heap.append(delta)
        if (flusher?.isActive != true) flusher = scope.launch { delay(60); flusher = null; flush() }
    }

    private fun tool(row: JsonObject, done: Boolean) {
        val id = row.text("id") ?: return
        val at = items.indexOfLast { it is Item.Tool && it.id == id && !it.done }
        val old = items.getOrNull(at) as? Item.Tool
        val now = Item.Tool(old?.key ?: key(), id, JsonObject(old?.row.orEmpty() + row.filterValues { it !is JsonNull }), done)
        if (old == null) {
            still()
            items += now
        } else items[at] = now
    }

    private fun wonder(row: JsonObject) {
        val id = (row["ask_id"] as? JsonPrimitive)?.contentOrNull ?: return
        if (row.objects("questions").isEmpty() || items.any { it is Item.Ask && it.id == id }) return
        items += Item.Ask(key(), id, row)
    }

    private fun past(rows: List<JsonObject>, from: Int, busy: Boolean) =
        rows.mapIndexedNotNull { n, row -> saved(row, "h${from + n}", busy) }

    private fun saved(row: JsonObject, key: String, busy: Boolean, steer: Boolean = false): Item? {
        val text = row.text("text").orEmpty()
        return when (val kind = row.text("kind")) {
            "user" -> row.texts("attachments").let { Item.User(key, unmarked(text, it.size), it, at = row.long("at"), steer = steer) }
            "text" -> text.trim().takeIf { it.isNotEmpty() }?.let { Item.Text(key, it) }
            "thinking" -> text.trim().takeIf { it.isNotEmpty() }?.let { Item.Thinking(key, it) }
            "tool" -> Item.Tool(key, row.text("id") ?: key, row, !busy || (row["output"] ?: JsonNull) !is JsonNull)
            "relay", "report" -> Item.Fold(key, kind, row, steer)
            "compacted" -> Item.Note(key, "Context compacted", "divider")
            "turn_end" -> Item.End(key, row)
            else -> readable(text).takeIf { it.isNotBlank() }?.let { Item.Note(key, it) }
        }
    }

    private fun fill(now: List<Item>, from: Int) {
        var kept = 0
        if (from > earlier && earlier >= 0) {
            while (kept < items.size && items[kept].key.let { it[0] == 'h' && it.drop(1).toInt() < from }) kept++
        }
        if (kept == 0) earlier = from
        val open = items.associateBy { it.key }
        now.forEachIndexed { n, item ->
            val at = kept + n
            val old = open[item.key]
            val next = if (old is Item.End && item is Item.End) old else item
            if (at >= items.size) items += next else if (items[at] != next) items[at] = next
        }
        if (items.size > kept + now.size) items.removeRange(kept + now.size, items.size)
    }

    private fun finish() {
        running = false
        still()
        items.removeAll { it is Item.Ask }
        for (at in items.indices) {
            val item = items[at]
            if (item is Item.Tool && !item.done) items[at] = item.copy(done = true)
        }
    }

    private fun end(row: JsonObject) {
        finish()
        val end = Item.End(key(), row)
        items += end
        val from = tree
        val cwd = cwd
        tree = null
        if (from != null && cwd != null) scope.launch {
            val diff = runCatching { wire.serve("diff") { put("cwd", cwd); put("from", from) }.text("diff") }.getOrNull() ?: return@launch
            val count = diff.lineSequence().count { it.startsWith("diff --git ") }
            val at = items.indexOfFirst { it.key == end.key }
            if (at >= 0) items[at] = end.copy(row = row.with("changed" to JsonPrimitive(count)))
        }
    }

    private fun turnStart(row: JsonObject) {
        val at = clock() - (row.long("ago") ?: 0)
        val mine = row.long("req")?.let { owed[it]?.run { taken = true; node?.key } }
            ?: row.text("prompt")?.takeIf { !row.yes("elsewhere") }?.let { said ->
                items.lastOrNull { it is Item.User && it.waiting && it.text.trim() == unmarked(said, it.files.size).trim() }?.key
            }
        if (!running) begun(at) else since = at
        if (mine != null && items.any { it.key == mine }) confirm(mine) else {
            val prompt = row.text("prompt").orEmpty()
            val used = used(prompt)
            val more = row.objects("items")
            if (more.isNotEmpty()) more.forEach { saved(it, key(), false)?.let(items::add) }
            else {
                val files = used.flatMap { it.files }
                items += Item.User(key(), unmarked(prompt, files.size), files, at = at)
            }
        }
        pass()
    }

    private fun steered(row: JsonObject) {
        still()
        val text = row.text("text").orEmpty()
        val files = used(text).flatMap { it.files }
        val more = row.objects("items")
        if (more.isNotEmpty() && files.isEmpty()) more.forEach { saved(it, key(), false, true)?.let(items::add) }
        else items += Item.User(key(), text, files, at = clock(), steer = true)
    }

    private fun note(row: JsonObject, said: String) {
        val retry = row.text("kind") == "provider_retry"
        val why = row.text("details")?.takeIf { retry && it.isNotBlank() }?.let { full ->
            if (full.startsWith("quota exhausted: ")) full.removePrefix("quota exhausted: ").substringAfterLast(": ").trim() else full.trim()
        }
        val text = readable(why ?: said).trim()
        val level = row.text("level")?.takeIf { it == "info" || it == "warn" } ?: "error"
        if (text.startsWith("no provider configured")) {
            unconfigured = true
            return
        }
        if (text.isEmpty()) {
            spoke = true
            return
        }
        val quiet = owed.values.any { it.type == "set_model" }
        if (quiet || rewriting) {
            if (quiet && level == "info") return
            if (!running) {
                trouble = text
                return
            }
        }
        still()
        val last = items.lastOrNull()
        if (retry && last is Item.Note && last.level != "divider") items[items.lastIndex] = last.copy(text = text)
        else items += Item.Note(key(), text, level, retry)
    }

    private fun snapshot(row: JsonObject) {
        val rows = row.objects("items")
        val busy = row.yes("running") || held != null || agent?.yes("running") == true
        val from = row.long("earlier")?.toInt() ?: 0
        val fresh = past(rows, from, busy)
        val waiting = items.filter { it is Item.User && it.waiting }.filter { item ->
            val sent = owed.values.find { it.node?.key == item.key }
            sent != null && !(sent.seen && fresh.any { it is Item.User && it.text == (item as Item.User).text })
        }
        fill(fresh, from)
        val limits = row.filterKeys { it == "context_used" || it == "context_window" }
        if (limits.isNotEmpty()) usage = JsonObject(limits)
        row.obj("hello")?.let(::greet)
        if (held == null) {
            running = row.yes("running") || agent?.yes("running") == true
            if (running) since = lately()
        }
        row.objects("asks").forEach(::wonder)
        items += waiting
        if (rebooted) {
            rebooted = false
            finish()
            trouble = restarted
        }
        if (row.yes("running")) seeJobs()
        loaded = true
    }

    private fun stopped(row: JsonObject) {
        val said = row.text("text")?.trim().orEmpty()
        val was = running
        finish()
        val lost = owed.values.toList()
        owed.clear()
        steers.clear()
        jobs = emptyList()
        lost.forEach { it.done?.complete(row { put("ok", false); put("error", SILENT) }) }
        val mine = lost.mapNotNull { it.node }.filter { node -> items.any { it.key == node.key && it is Item.User && it.waiting } }
        items.removeAll { item -> mine.any { it.key == item.key } }
        if (OPEN_ELSEWHERE in said) {
            held = "another window"
            stamp = null
            mine.forEach(::relay)
            return
        }
        if (was && mine.isEmpty()) items += Item.End(key(), row { put("ok", false) })
        val unsent = queued.filter { it.key !in relays }
        queued.removeAll(unsent)
        giveBack(mine + unsent)
        trouble = said.ifEmpty { "This chat stopped." }
        loaded = true
    }

    private fun heard(row: JsonObject, type: String?) {
        if (type != "text" && type != "thinking") flush()
        row.text("session_id")?.let { session = it }
        when (type) {
            "snapshot" -> snapshot(row)
            "hello" -> {
                greet(row)
                loaded = true
            }
            "turn_start" -> turnStart(row)
            "steered" -> steered(row)
            "text" -> stream(row.text("delta").orEmpty(), false)
            "thinking" -> stream(row.text("delta").orEmpty(), true)
            "tool_start", "tool_call" -> tool(row, false)
            "tool_result" -> {
                tool(row, true)
                if (row.text("name") == "bash") seeJobs()
            }
            "usage" -> usage = JsonObject(usage.orEmpty() - "context_used" + row)
            "statuses" -> state(row)
            "ask" -> { still(); wonder(row) }
            "answered" -> items.removeAll { it is Item.Ask && it.id == (row["ask_id"] as? JsonPrimitive)?.contentOrNull }
            "compacted" -> {
                still()
                row["tokens_after"]?.let { usage = JsonObject(usage.orEmpty() - "usage" + ("context_used" to it)) }
                items += Item.Note(key(), "Context compacted", "divider")
            }
            "say" -> if (row.text("kind") != "in_turn") note(row, row.text("text").orEmpty())
            "error" -> note(row, row.text("message").orEmpty())
            "turn_end" -> {
                if (row.text("error") == "no_provider") {
                    unconfigured = true
                    items += Item.Note(key(), NO_MODEL, "error")
                }
                val broke = (items.lastOrNull() as? Item.Note)?.bad == true
                stamp = null
                end(row)
                push(textRow("status"))
                after(row.yes("ok") && !row.yes("interrupted") && !broke)
            }
            "stopped" -> stopped(row)
            "result" -> (row.long("id") ?: row.long("req"))?.let { settle(it, row) }
        }
    }

    private companion object {
        const val NEXT = "Next step"
        const val LATER = "After this turn"
        const val SENDING = "Sending"
        const val DELIVERED = "Delivered"
        const val QUEUED = "Queued"
        const val LINGER = 20_000L

        val LOOK = """
            cd "${'$'}HOME/.gray" || exit 1
            s=${'$'}1; shift
            at() { stat -c %Y.%s "${'$'}1" 2>/dev/null || stat -f %m.%z "${'$'}1" 2>/dev/null || echo 0; }
            at "sessions/${'$'}s.jsonl"
            at subagents/runs
            o="sessions/${'$'}s.open"; who=free
            if [ -e "${'$'}o" ]; then
              pid=${'$'}(sed -n 's/.*"pid": *\([0-9]*\).*/\1/p' "${'$'}o")
              if command -v flock >/dev/null; then flock -n 9 9<"${'$'}o" || who=held
              elif kill -0 "${'$'}pid" 2>/dev/null; then who=held; fi
              if [ ${'$'}who = held ]; then
                up=${'$'}(ps -o ppid= -p "${'$'}pid" | tr -d ' \n')
                case " ${'$'}(ps -o args= -p "${'$'}up") " in
                  *" serve "*) who=ours ;;
                  *) case " ${'$'}(ps -o args= -p "${'$'}pid") " in *" --stdio "*) who=window ;; *) who=terminal ;; esac ;;
                esac
              fi
            fi
            echo ${'$'}who
            if [ -e "sessions/${'$'}s.ended" ]; then echo idle; else echo busy; fi
            for id; do
              if grep -qs "\"id\": *\"${'$'}id\"" "cron/inbox/${'$'}s"/*; then echo waiting
              elif [ -e "cron/send-receipts/${'$'}id.json" ]; then echo taken
              else echo gone; fi
            done
        """.trimIndent()

        val WITHDRAW = """
            f=${'$'}(grep -ls "\"id\": *\"${'$'}2\"" "${'$'}HOME/.gray/cron/inbox/${'$'}1"/* | head -n 1)
            [ -n "${'$'}f" ] && rm -- "${'$'}f"
        """.trimIndent()
    }
}

fun unmarked(text: String, files: Int): String {
    var out = text
    repeat(files) {
        val at = out.indexOf("[image: ")
        val end = if (at < 0) -1 else out.indexOf(']', at)
        if (end < 0) return out
        out = out.removeRange(at, end + 1).trim()
    }
    return out
}

private val escapes = Regex("\u001b(?:\\[[^@-~]*[@-~]|[\\]P^_X][^\u0007\u009c\u001b]*(?:\u0007|\u009c|\u001b\\\\?)|[ -/]+[0-~]|[\\s\\S])")

fun readable(text: String) = text.replace(escapes, "").filter { it == '\n' || it == '\t' || !it.isISOControl() }
