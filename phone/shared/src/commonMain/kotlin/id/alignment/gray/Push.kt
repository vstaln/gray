package id.alignment.gray

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import id.alignment.gray.wire.Computer
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.clock
import id.alignment.gray.wire.json
import id.alignment.gray.wire.row
import id.alignment.gray.wire.text
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.contentType
import kotlin.io.encoding.Base64
import kotlin.uuid.Uuid
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

private const val MONTH = 30 * 24 * 60 * 60 * 1000L

// The phone's own push service. Without one, or before it is set up, `relay` is null and nothing here runs.
expect object Mailbox {
    val relay: String?
    fun open()
    fun allow()
}

data class News(val computer: String, val key: String, val title: String, val text: String)

object Push {
    private val store = Store("push")
    private var pass by mutableStateOf(store["pass"])
    private var opened = false

    private val begin by lazy {
        App.scope.launch {
            snapshotFlow { pass to App.computers.wires.filter { it.ready && !it.looking } }.collectLatest { (pass, wires) ->
                if (pass != null) coroutineScope { wires.forEach { launch { give(it, pass) } } }
            }
        }
    }

    fun wake() {
        if (Mailbox.relay == null) return
        begin
        if (opened && fresh(store["address"])) return
        opened = true
        Mailbox.open()
    }

    fun reached(address: String) {
        App.scope.launch { if (!fresh(address)) trade(address) }
    }

    private fun fresh(address: String?) = address != null && address == store["address"] && store["from"] == Mailbox.relay &&
        pass != null && clock() - (store["at"]?.toLongOrNull() ?: 0) in 0..MONTH

    private suspend fun trade(address: String) {
        val relay = Mailbox.relay ?: return
        try {
            val body = row { put("v", 1); put("platform", "android"); put("address", address) }
            val said = withTimeout(30_000) {
                val answer = web.post("$relay/v1/passes") {
                    contentType(ContentType.Application.Json)
                    setBody(body.toString())
                }
                answer.bodyAsText().takeIf { answer.status.value == 200 }
            } ?: return
            val new = json.parseToJsonElement(said).jsonObject.text("pass") ?: return
            store["address"] = address
            store["from"] = relay
            store["at"] = clock().toString()
            store["pass"] = new
            pass = new
        } catch (why: Exception) {
            if (why is CancellationException && why !is TimeoutCancellationException) throw why
        }
    }

    private suspend fun give(wire: Wire, pass: String) {
        val id = wire.computer.id
        if (store["given/$id"] == pass) return
        val key = store["key/$id"] ?: mint().also {
            store["key/$id"] = it
            store["phone/${name(it)}"] = id
        }
        val details = row {
            put("name", phone)
            put("relay", Mailbox.relay)
            put("pass", pass)
            put("key", key)
        }
        // A gateway that is missing or too old to know phones refuses. The next connection asks again.
        val ran = try {
            wire.run(null, "gray", "gateway", "phone", "add", stdin = details.toString(), seconds = 20)
        } catch (_: Trouble) {
            return
        }
        if (!ran.ok) return
        store["given/$id"] = pass
        Mailbox.allow()
    }

    suspend fun leave(wire: Wire) {
        val id = wire.computer.id
        val key = store["key/$id"] ?: return
        listOf("key/$id", "given/$id", "phone/${name(key)}").forEach { store[it] = null }
        withTimeoutOrNull(4_000) {
            runCatching { wire.run(null, "gray", "gateway", "phone", "remove", name(key), seconds = 4) }
        }
    }

    // Runs when an alert wakes the phone, so it must not open the app's connections.
    fun hear(data: Map<String, String>, paired: String?, unseal: (ByteArray, String, ByteArray) -> ByteArray?): News? {
        val name = data["phone"] ?: return null
        val alert = data["alert"] ?: return null
        val computer = store["phone/$name"] ?: return null
        val all = paired?.let { runCatching { json.decodeFromString<List<Computer>>(it) }.getOrNull() }.orEmpty()
        if (all.none { it.id == computer }) return null
        val seen = store["seen"].orEmpty().split(' ').filter { it.isNotEmpty() }
        if (alert in seen) return null
        store["seen"] = (seen + alert).takeLast(50).joinToString(" ")
        val said = runCatching {
            val key = Base64.decode(store["key/$computer"]!!)
            val text = unseal(key, "gray-alert-1:$name:$alert", Base64.decode(data["sealed"]!!))!!
            json.parseToJsonElement(text.decodeToString()).jsonObject
        }.getOrNull()
        return News(computer, said?.text("chat") ?: alert, said?.text("title") ?: "Gray", said?.text("body") ?: "Gray needs you")
    }

    // The computer works out the same name from the key.
    private fun name(key: String) = Vault.sha256(Base64.decode(key)).take(8).joinToString("") { (it.toInt() and 255).toString(16).padStart(2, '0') }

    // Three secure random ids hold more than the 256 random bits that the key needs.
    private fun mint() = Base64.encode(Vault.sha256(List(3) { Uuid.random().toString() }.joinToString("").encodeToByteArray()))
}
