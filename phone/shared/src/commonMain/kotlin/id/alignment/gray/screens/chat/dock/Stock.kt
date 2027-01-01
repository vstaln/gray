package id.alignment.gray.screens.chat.dock

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import id.alignment.gray.Store
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.obj
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.row
import id.alignment.gray.wire.text
import id.alignment.gray.wire.textRow
import id.alignment.gray.wire.with
import id.alignment.gray.wire.yes
import kotlin.time.Clock
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.put

@Stable
class Stock(private val wire: Wire) {
    var catalog by mutableStateOf<JsonObject?>(null)
        private set
    var wrong by mutableStateOf<String?>(null)
        private set
    var commands by mutableStateOf<List<Pair<String, String>>>(emptyList())
        private set
    var accounts by mutableStateOf<List<JsonObject>?>(null)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set
    var checking by mutableStateOf(false)
        private set
    var changing by mutableStateOf<String?>(null)
        private set
    var recent by mutableStateOf(store["recent ${wire.computer.id}"]?.lines().orEmpty())
        private set
    private var read = 0L

    val providers get() = catalog?.objects("providers").orEmpty().filter {
        it.yes("connected") || it.text("kind") == "free" && it.objects("models").isNotEmpty()
    }
    val offers: List<JsonObject>
        get() {
            val had = providers.map { it.text("id") }
            return catalog?.objects("offers").orEmpty().filter { it.text("id") !in had }
        }

    fun origin(provider: String?, model: String?): JsonObject? =
        providers.find { it.text("id") == provider }
            ?: providers.filter { found(it, model) != null }.maxByOrNull { it.yes("active") }

    fun found(provider: JsonObject?, model: String?): JsonObject? {
        val models = provider?.objects("models").orEmpty()
        return models.find { it.text("id") == model } ?: models.find { it.text("id") == model?.substringBefore('[') }
    }

    suspend fun models(cwd: String, live: Boolean = false) {
        try {
            val said = wire.query(cwd, false, row { put("type", "list_models"); if (live) put("live", true) }).firstOrNull()
            val new = said?.obj("catalog")
            if (new != null) catalog = new
            wrong = if (new == null) said?.text("error") ?: "Gray did not answer" else null
        } catch (why: Trouble) {
            wrong = why.message
        }
    }

    suspend fun learn(cwd: String) {
        val said = try {
            wire.query(cwd, true, textRow("list_commands")).firstOrNull() ?: return
        } catch (_: Trouble) {
            return
        }
        val out = setOf("new", "sessions", "update", "reload", "agentsmd", "help", "models", "resume")
        commands = said.objects("commands")
            .filter { it.text("source") == "plugin" || it.text("surface") == "text" }
            .mapNotNull { row -> row.text("name")?.removePrefix("/")?.takeIf { it !in out }?.let { it to sentence(row.text("description").orEmpty()) } }
            .plus(listOf("models" to "Change model", "new" to "New session", "resume" to "Open a session"))
            .distinctBy { it.first }
    }

    fun used(provider: String, model: String, old: Pair<String, String>?) {
        val new = listOfNotNull("$provider\t$model", old?.let { "${it.first}\t${it.second}" })
        recent = (new + recent).distinct().take(6)
        if (!wire.forgotten) store["recent ${wire.computer.id}"] = recent.joinToString("\n")
    }

    suspend fun account(cwd: String, force: Boolean = false) {
        val now = Clock.System.now().toEpochMilliseconds()
        if (checking || changing != null || !force && now - read < 600_000) return
        checking = true
        read = now
        try {
            hear(cwd, false)
            if (trouble == null) hear(cwd, true)
        } finally {
            checking = false
        }
    }

    private suspend fun hear(cwd: String, live: Boolean) {
        val ask = row { put("type", "accounts"); put("live", live) }
        listen(cwd, ask) { said ->
            accounts = said.map { new ->
                val old = accounts?.find { it.text("id") == new.text("id") }
                if (old == null) new else plans(new, old)
            }
        }
    }

    private suspend fun listen(cwd: String, ask: JsonObject, take: (List<JsonObject>) -> Unit) {
        trouble = try {
            val said = wire.query(cwd, false, ask).firstOrNull()
            when {
                said == null -> "Gray did not answer"
                said.yes("ok") -> {
                    take(said.objects("providers"))
                    null
                }
                said.text("error")?.startsWith("unknown") == true -> "Update Gray to manage accounts here."
                else -> said.text("error") ?: "Gray did not answer"
            }
        } catch (why: Trouble) {
            why.message
        }
    }

    suspend fun manage(cwd: String, id: String, action: String, value: String?): String? {
        if (changing != null) return null
        changing = id
        val ask = row { put("type", "account"); put("provider", id); put("action", action); put("value", value) }
        listen(cwd, ask) { said ->
            accounts = accounts?.map { old -> said.find { it.text("id") == old.text("id") }?.let { plans(it, old) } ?: old }
        }
        changing = null
        val wrong = trouble
        trouble = null
        if (wrong == null) account(cwd, true)
        return wrong
    }

    private fun plans(new: JsonObject, old: JsonObject) = new.with("accounts" to JsonArray(new.objects("accounts").map { account ->
        if (account.text("plan") != null) account
        else account.with("plan" to old.objects("accounts").find { it.text("label") == account.text("label") }?.get("plan"))
    }))

    companion object {
        private val store = Store("models")
        private val all = HashMap<Wire, Stock>()
        fun of(wire: Wire) = all.getOrPut(wire) { Stock(wire) }
    }
}

private fun sentence(about: String) = about.substringBefore(" (").replaceFirstChar { it.uppercase() }

fun lane(provider: JsonObject) = provider.text("name").orEmpty().removeSuffix(" subscription")

fun label(model: JsonObject, provider: JsonObject) =
    (model.text("name") ?: model.text("id").orEmpty()).removeSuffix(" (${lane(provider)})")

fun level(name: String) = if (name == "xhigh") "XHigh" else name.replaceFirstChar { it.uppercase() }
