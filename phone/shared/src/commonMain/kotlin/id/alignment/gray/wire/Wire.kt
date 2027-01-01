package id.alignment.gray.wire

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import id.alignment.gray.web
import io.ktor.client.plugins.websocket.webSocket
import io.ktor.client.request.header
import io.ktor.websocket.Frame
import io.ktor.websocket.readText
import kotlin.random.Random
import kotlin.time.TimeSource
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

class Trouble(message: String) : Exception(message)

sealed interface Link {
    data object Off : Link
    data class Trying(val why: String?) : Link
    data class Ready(val welcome: JsonObject) : Link
    data object Refused : Link
}

data class Ran(val code: Int?, val out: String, val err: String) {
    val ok get() = code == 0
}

private val began = TimeSource.Monotonic.markNow()
private fun now() = began.elapsedNow().inWholeMilliseconds

private class Line {
    val out = Channel<String>(Channel.UNLIMITED)
    var job: Job? = null

    fun send(text: String) = out.trySend(text).isSuccess

    fun cancel() {
        out.close()
        job?.cancel()
    }
}

class Wire(
    val computer: Computer, private val scope: CoroutineScope, private val wake: suspend () -> Unit = {}, private val refused: () -> Unit,
) {
    var link by mutableStateOf<Link>(Link.Off)
        private set
    var working by mutableStateOf(emptySet<String>())
        private set
    var asking by mutableStateOf(emptySet<String>())
        private set
    var visible = false
        set(on) {
            field = on
            if (ready) beat()
        }

    val ready get() = link is Link.Ready
    val welcome get() = (link as? Link.Ready)?.welcome
    val looking get() = welcome?.text("role") == "view"
    val home get() = welcome?.text("home") ?: computer.home

    private var socket: Line? = null
    private var keeper: Job? = null
    private var count = 0L
    private var tries = 0
    private var heard = 0L
    private var joined = 0L
    private val fell = Channel<Unit>(Channel.CONFLATED)
    private var doubt: Job? = null
    private val waiting = HashMap<Long, CompletableDeferred<JsonObject>>()
    private val subs = HashMap<Long, (JsonObject) -> Unit>()
    private val terms = HashMap<String, (JsonObject) -> Unit>()
    private val watchers = LinkedHashSet<(Boolean) -> Unit>()

    fun start() {
        if (nowhere) return
        if (keeper?.isActive == true) return
        keeper = scope.launch {
            while (true) {
                if (link == Link.Refused) return@launch
                val since = now() - heard
                when {
                    socket == null -> {
                        connect()
                        val pause = minOf(15_000L, 500L shl minOf(tries++, 5))
                        delay((pause * Random.nextDouble(0.7, 1.3)).toLong())
                        continue
                    }
                    since > 45_000 -> drop("The connection timed out.")
                    ready -> beat()
                }
                withTimeoutOrNull(if (ready) 15_000 else 1_000) { fell.receive() }
            }
        }
    }

    fun stop() {
        keeper?.cancel()
        keeper = null
        drop(null)
        link = Link.Off
    }

    fun hurry() {
        if (link == Link.Refused || nowhere) return
        tries = 0
        if (ready && now() - heard > 25_000) drop(null) else if (ready) check()
        if (!ready) {
            keeper?.cancel()
            keeper = null
            if (socket != null) drop(null)
        }
        start()
    }

    /** The clock behind [heard] stands still while the phone sleeps, so a line that looks fresh can be long dead. */
    private fun check() {
        val line = socket
        val asked = now()
        if (!tell("term_list")) return
        doubt?.cancel()
        doubt = scope.launch {
            delay(5_000)
            if (socket !== line || heard >= asked) return@launch
            drop("The connection timed out.")
            hurry()
        }
    }

    fun watch(act: (Boolean) -> Unit): () -> Unit {
        watchers += act
        act(ready)
        return { watchers -= act }
    }

    fun next() = ++count

    fun listen(sub: Long, hear: (JsonObject) -> Unit) {
        subs[sub] = hear
    }

    fun unlisten(sub: Long) {
        subs.remove(sub)
    }

    fun listen(term: String, hear: (JsonObject) -> Unit) {
        terms[term] = hear
    }

    fun unlisten(term: String) {
        terms.remove(term)
    }

    fun tell(op: String, build: JsonObjectBuilder.() -> Unit = {}): Boolean {
        if (!ready) return false
        return socket?.send(row { put("id", next()); put("op", op); build() }.toString()) == true
    }

    suspend fun ask(op: String, seconds: Long = 100, build: JsonObjectBuilder.() -> Unit = {}): JsonObject =
        withContext(Dispatchers.Main.immediate) {
            if (!ready) throw Trouble("Not connected to $whom.")
            val id = next()
            val answer = CompletableDeferred<JsonObject>()
            waiting[id] = answer
            try {
                val text = row { put("id", id); put("op", op); build() }.toString()
                if (socket?.send(text) != true) throw Trouble("The connection dropped.")
                val said = withTimeout(seconds * 1000) { answer.await() }
                if (!said.yes("ok")) throw Trouble(said.text("error") ?: "That did not work.")
                said
            } catch (_: TimeoutCancellationException) {
                throw Trouble("${whom.replaceFirstChar { it.uppercase() }} took too long to answer.")
            } finally {
                waiting.remove(id)
            }
        }

    suspend fun serve(op: String, build: JsonObjectBuilder.() -> Unit = {}): JsonObject =
        ask("ask") { put("row", row { put("op", op); build() }) }

    suspend fun query(cwd: String, plugins: Boolean = false, vararg requests: JsonObject): List<JsonObject> =
        serve("query") {
            put("cwd", cwd)
            put("plugins", plugins)
            putJsonArray("requests") { requests.forEach { add(it) } }
        }.objects("answers")

    suspend fun run(cwd: String?, vararg argv: String, stdin: String? = null, seconds: Long = 60): Ran {
        val said = ask("run", seconds + 10) {
            cwd?.let { put("cwd", it) }
            putJsonArray("argv") { argv.forEach { add(it) } }
            stdin?.let { put("stdin", it) }
            put("seconds", seconds)
        }
        return Ran(said.long("code")?.toInt(), said.text("out").orEmpty(), said.text("err").orEmpty())
    }

    private fun beat() {
        socket?.send(row { put("op", "beat"); put("visible", visible) }.toString())
    }

    private fun connect() {
        if (link !is Link.Trying) link = Link.Trying(null)
        heard = now()
        val line = Line()
        socket = line
        line.job = scope.launch {
            var why: String? = null
            try {
                wake()
                heard = now()
                web.webSocket(computer.url.replaceFirst("http", "ws") + "/socket", { header("Origin", computer.url) }) {
                    val sender = launch { for (text in line.out) send(Frame.Text(text)) }
                    for (frame in incoming) {
                        val text = (frame as? Frame.Text)?.readText() ?: continue
                        val said = withContext(Dispatchers.Default) {
                            runCatching { json.parseToJsonElement(text).jsonObject }.getOrNull()
                        }
                        if (said != null) hear(line, said)
                    }
                    sender.cancel()
                }
            } catch (trouble: Exception) {
                currentCoroutineContext().ensureActive()
                why = trouble.message
            }
            if (socket === line) {
                socket = null
                line.cancel()
                lost(why)
            }
        }
    }

    private fun drop(why: String?) {
        val old = socket ?: return
        socket = null
        old.cancel()
        lost(why)
    }

    private fun lost(why: String?) {
        val was = ready
        if (link != Link.Refused) link = Link.Trying(why)
        waiting.values.toList().forEach { it.completeExceptionally(Trouble("The connection dropped.")) }
        waiting.clear()
        subs.clear()
        terms.clear()
        if (was) {
            if (now() - joined > 5_000) fell.trySend(Unit)
            watchers.toList().forEach { it(false) }
        }
    }

    private fun hear(line: Line, said: JsonObject) {
        if (socket !== line) return
        heard = now()
        when (said.text("type")) {
            "challenge" -> {
                val host = said.text("host").orEmpty()
                if (host != computer.host) return drop("Another computer answered.")
                val signed = runCatching {
                    Keys.sign(computer.key, "gray-remote-v1\n$host\n${said.text("nonce")}")
                }.getOrElse { return drop("This phone's key could not be read.") }
                line.send(row { put("device", computer.id); put("signature", signed) }.toString())
            }
            "refused" -> {
                link = Link.Refused
                drop(null)
                refused()
            }
            "welcome" -> {
                tries = 0
                joined = now()
                link = Link.Ready(said)
                beat()
                watchers.toList().forEach { it(true) }
            }
            "chats" -> {
                working = said.texts("working").toSet()
                asking = said.texts("asking").toSet()
            }
            "beat" -> {}
            else -> {
                val sub = said.long("sub")
                val term = said.text("term")
                val id = said.long("id")
                when {
                    id != null -> waiting[id]?.complete(said)
                    sub != null -> subs[sub]?.invoke(said)
                    term != null -> terms[term]?.invoke(said)
                }
            }
        }
    }
}

fun textRow(type: String, vararg more: Pair<String, String?>): JsonObject = row {
    put("type", JsonPrimitive(type))
    more.forEach { (key, value) -> if (value != null) put(key, value) }
}
