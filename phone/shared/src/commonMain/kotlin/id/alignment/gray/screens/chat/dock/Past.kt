package id.alignment.gray.screens.chat.dock

import id.alignment.gray.App
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.json
import id.alignment.gray.wire.row
import id.alignment.gray.wire.text
import id.alignment.gray.wire.texts
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

data class Sent(val text: String, val files: List<String>)

object Past {
    private val KEEP = """
        umask 077
        mkdir -p "${'$'}HOME/.gray" && cd "${'$'}HOME/.gray" || exit 1
        f=history.jsonl
        IFS= read -r l
        [ "${'$'}(tail -n 1 "${'$'}f" 2>/dev/null)" = "${'$'}l" ] && exit 0
        printf '%s\n' "${'$'}l" >> "${'$'}f"
        if [ "${'$'}(wc -l < "${'$'}f")" -gt 500 ]; then
          tail -n 500 "${'$'}f" > "${'$'}f.${'$'}${'$'}.part" && cat "${'$'}f.${'$'}${'$'}.part" > "${'$'}f"
          rm -f "${'$'}f.${'$'}${'$'}.part"
        fi
    """.trimIndent()

    fun add(wire: Wire, text: String, files: List<String>) {
        val line = if (files.isEmpty()) JsonPrimitive(text) else row {
            put("text", text)
            putJsonArray("attachments") { files.forEach { add(it) } }
        }
        App.scope.launch { runCatching { wire.run(null, "sh", "-c", KEEP, stdin = "$line\n") } }
    }

    suspend fun list(wire: Wire): List<Sent> {
        val said = wire.run(null, "sh", "-c", "tail -n 500 \"\$HOME/.gray/history.jsonl\" 2>/dev/null | tail -c 600000")
        return withContext(Dispatchers.Default) {
            said.out.lines().asReversed().mapNotNull { line ->
                when (val it = runCatching { json.parseToJsonElement(line) }.getOrNull()) {
                    is JsonPrimitive -> it.takeIf { it.isString }?.let { Sent(it.content, emptyList()) }
                    is JsonObject -> Sent(it.text("text").orEmpty(), it.texts("attachments"))
                    else -> null
                }
            }.filter { it.text.isNotBlank() || it.files.isNotEmpty() }.distinct()
        }
    }
}
