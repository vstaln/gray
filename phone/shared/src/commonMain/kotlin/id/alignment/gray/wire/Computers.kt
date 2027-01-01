package id.alignment.gray.wire

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import id.alignment.gray.Store
import id.alignment.gray.phone
import id.alignment.gray.web
import io.ktor.client.request.header
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.contentType
import kotlin.uuid.Uuid
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

@Serializable
data class Computer(val id: String, val url: String, val key: String, val name: String, val home: String? = null) {
    val host get() = url.substringAfter("://").removeSuffix(":443").lowercase()
}

data class Ticket(val url: String, val secret: String) {
    companion object {
        fun read(text: String): Ticket? {
            val link = text.trim()
            val scheme = link.substringBefore("://", "").lowercase()
            val rest = link.substringAfter("://")
            val authority = rest.takeWhile { it !in "/?#" }
            val host = authority.substringAfterLast('@').substringBefore(':').lowercase()
            if (host.isEmpty() || link.any { it.isWhitespace() }) return null
            if (scheme == "gray" && host == "pair") {
                val parts = rest.substringBefore('#').substringAfter('?', "").split('&')
                    .associate { it.substringBefore('=') to it.substringAfter('=') }
                val port = parts["port"]?.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
                return parts["secret"]?.takeIf { it.isNotEmpty() }?.let { Ticket("http://localhost:$port", it) }
            }
            val secret = rest.substringAfter('#', "").takeIf { it.startsWith("pair=") }?.removePrefix("pair=") ?: return null
            val near = scheme == "http" && host in listOf("localhost", "127.0.0.1")
            if (scheme != "https" && !near) return null
            return Ticket("$scheme://$authority", secret)
        }
    }
}

class Computers(private val scope: CoroutineScope) {
    private val store = Store("computers")
    val wires = mutableStateListOf<Wire>()
    val here = if (Local.why == null) Wire(Local.computer(), scope, Local::wake) {} else null
    private val nowhere = Wire(Computer(NOWHERE, "", "", "No computer yet"), scope) {}
    val all get() = listOfNotNull(here) + wires
    var current by mutableStateOf(nowhere)
        private set
    var lost by mutableStateOf<String?>(null)

    init {
        val saved = store["list"]?.let { runCatching { json.decodeFromString<List<Computer>>(it) }.getOrNull() }
        saved.orEmpty().forEach { wires += open(it) }
        current = all.find { it.computer.id == store["current"] } ?: wires.firstOrNull() ?: here ?: nowhere
        wires.forEach(::begin)
        if (current === here) current.start()
        here?.let { own ->
            scope.launch {
                snapshotFlow { (own.working + own.asking).isNotEmpty() to own.asking.isNotEmpty() }
                    .collect { (on, asking) -> Local.busy(on, asking) }
            }
        }
    }

    private fun open(computer: Computer): Wire = Wire(computer, scope) {
        lost = computer.name
        wires.find { it.computer.id == computer.id }?.let(::remove)
    }

    private fun begin(wire: Wire) {
        wire.watch { if (it) save() }
        wire.start()
    }

    fun choose(wire: Wire) {
        current = wire
        wire.hurry()
        save()
    }

    fun remove(wire: Wire) {
        wire.stop()
        wires.remove(wire)
        runCatching { Keys.forget(wire.computer.key) }
        if (current === wire) current = wires.firstOrNull() ?: here ?: nowhere
        save()
        wire.forgotten = true
        wipe(wire.computer.id)
    }

    private fun wipe(id: String) {
        Store("tabs-$id").clear()
        Store("home-$id").clear()
        Store("drafts").clear("$id ")
        Store("models")["recent $id"] = null
        Store("shells")[id] = null
    }

    private fun save() {
        store["list"] = json.encodeToString(wires.map { it.computer.copy(home = it.home) })
        store["current"] = current.computer.id
    }

    suspend fun pair(ticket: Ticket, code: (String) -> Unit): Wire {
        val alias = "gray-${Uuid.random()}"
        val public = Keys.create(alias)
        code(Keys.code(ticket.secret, public))
        try {
            val body = row {
                put("secret", ticket.secret)
                put("key", public)
                put("name", phone)
            }
            val (status, text) = withTimeout(150_000) {
                val answer = web.post("${ticket.url}/pair") {
                    header("Origin", ticket.url)
                    contentType(ContentType.Application.Json)
                    setBody(body.toString())
                }
                answer.status.value to answer.bodyAsText()
            }
            val said = runCatching { json.parseToJsonElement(text).jsonObject }.getOrNull()
            val id = said?.text("device") ?: throw Trouble(said?.text("error") ?: "Your computer answered $status.")
            val wire = open(Computer(id, ticket.url, alias, ticket.url.substringAfter("://").substringBefore('.').substringBefore(':')))
            wires += wire
            begin(wire)
            return wire
        } catch (why: Exception) {
            runCatching { Keys.forget(alias) }
            val stopped = why is CancellationException && why !is TimeoutCancellationException
            throw if (why is Trouble || stopped) why else Trouble("Your computer could not be reached.")
        }
    }
}
