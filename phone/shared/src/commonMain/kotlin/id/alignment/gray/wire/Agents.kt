package id.alignment.gray.wire

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.serialization.json.JsonObject

class Agents(private val chat: Chat) {
    private var all by mutableStateOf<List<JsonObject>>(emptyList())
    private var argv: List<String>? = null
    private var stamp: String? = null
    private var next = 0L

    val mine get() = all.filter { it.text("owner") == chat.session }.sortedByDescending { it.yes("running") }
    val here get() = all.find { it.text("session") == chat.session }

    suspend fun look(now: String) {
        if (now == "0" || clock() < next || now == stamp && all.none { it.yes("running") }) return
        val began = clock()
        val id = chat.session ?: return
        val program = argv() ?: return
        val ran = chat.wire.run(null, "sh", "-c", LIST, "sh", id, *program.toTypedArray())
        val said = runCatching { json.parseToJsonElement(ran.out) as JsonObject }.getOrNull()
        next = clock() + maxOf(4000, (clock() - began) * 4)
        if (said == null) return
        stamp = now
        val found = said.objects("entries")
        if (found != all) all = found
    }

    suspend fun steer(sub: JsonObject, text: String) = act(sub, "steer", "--", sub.text("target").orEmpty(), text)

    suspend fun stop(sub: JsonObject) = act(sub, "stop", sub.text("target").orEmpty())

    private suspend fun act(sub: JsonObject, vararg words: String): String? = try {
        val program = argv()
        if (program == null) "the subagents plugin is off" else {
            val ran = chat.wire.run(null, "env", "GRAY_SESSION_ID=${sub.text("owner")}", *program.toTypedArray(), *words)
            if (ran.ok) null else ran.last() ?: "the subagents plugin did not answer"
        }
    } catch (why: Trouble) {
        why.message.orEmpty().trimEnd('.')
    }

    private suspend fun argv(): List<String>? {
        argv?.let { return it }
        val said = chat.wire.run(null, "sh", "-c", "cat \"\$HOME/.gray/plugins/lock.json\"").out
        val lock = runCatching { json.parseToJsonElement(said) as JsonObject }.getOrNull()
        val mine = lock?.obj("plugins")?.obj("subagents") ?: return null
        if (mine.text("enabled") == "false" || "enabled" in mine && !mine.yes("enabled")) return null
        return mine.texts("cli_argv").ifEmpty { mine.texts("argv") }.ifEmpty { null }.also { argv = it }
    }

    private companion object {
        val LIST = """
            id=${'$'}1; shift
            "${'$'}@" entries --all | awk -v id="${'$'}id" '
              BEGIN { printf "{\"entries\":[" }
              /^    \{/ { block = ""; keep = 0 }
              { block = block ${'$'}0 "\n" }
              index(${'$'}0, "\"owner\": \"" id "\"") || index(${'$'}0, "\"session\": \"" id "\"") { keep = 1 }
              /^    \}/ { if (keep) { sub(/,\n${'$'}/, "", block); printf "%s%s", comma, block; comma = "," } }
              END { print "]}" }'
        """.trimIndent()
    }
}

fun Ran.last() = err.lines().lastOrNull { it.isNotBlank() }?.trimStart('⬢', '✗', '└', ' ')?.trim()
    ?.removePrefix("Error: ")?.removePrefix("gray send: ")?.trimEnd('.')
