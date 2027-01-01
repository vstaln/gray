package id.alignment.gray.screens.home

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import id.alignment.gray.App
import id.alignment.gray.screens.chat.transcript.Markdown
import id.alignment.gray.screens.connection
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.Sheet
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Ran
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.clock as now
import id.alignment.gray.wire.json
import id.alignment.gray.wire.long
import id.alignment.gray.wire.obj
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.text
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject

private const val STALE = 300_000L

private const val RUN = $$"""f=$(mktemp) || exit 1
nohup gray cron run "$1" </dev/null >"$f" 2>&1 &
p=$!
sleep 2
if kill -0 $p 2>/dev/null; then rm -f "$f"; exit 0; fi
wait $p
c=$?
cat "$f"
rm -f "$f"
exit $c"""

private const val LATEST = $$"""cd "${GRAY_HOME:-$HOME/.gray}/cron/output/$1" 2>/dev/null || exit 0
f=$(ls -t | grep '\.md$' | head -n 1)
[ -n "$f" ] && sed '1,/^$/d' "$f" | head -c 20000"""

data class Routine(
    val id: String, val name: String, val prompt: String, val rhythm: String, val state: String, val next: Long?,
    val last: Long?, val trouble: String?,
) {
    val active get() = state == "active"

    companion object {
        fun read(job: JsonObject): Routine? {
            val id = job.text("id") ?: return null
            val bad = when (job.text("last_status")) {
                "error" -> job.text("last_error") ?: "The last run failed."
                "delivery_failed" -> job.text("last_delivery_error") ?: "The last result could not be delivered."
                else -> null
            }
            return Routine(
                id, job.text("name")?.ifBlank { null } ?: "Untitled", job.text("prompt").orEmpty(), rhythm(job.obj("schedule")),
                if (job["enabled"] == JsonPrimitive(false)) "paused" else job.text("state") ?: "active",
                job.long("next_run_at")?.times(1000), job.long("last_run_at")?.times(1000), bad,
            )
        }

        private fun rhythm(schedule: JsonObject?): String {
            schedule?.obj("Interval")?.long("secs")?.let { return "Every ${span(it)}" }
            schedule?.obj("Cron")?.text("expr")?.let { return it }
            return if (schedule?.obj("Once") != null) "Once" else "Unknown schedule"
        }

        private fun span(secs: Long): String {
            val (count, unit) = when {
                secs % 86_400 == 0L -> secs / 86_400 to "day"
                secs % 3600 == 0L -> secs / 3600 to "hour"
                else -> secs / 60 to "minute"
            }
            return if (count == 1L) unit else "$count ${unit}s"
        }
    }
}

class RoutinesScreen(private val wire: Wire) : Screen() {
    private var all by mutableStateOf<List<Routine>?>(null)
    private var trouble by mutableStateOf<String?>(null)
    private var asleep by mutableStateOf(false)
    private var open by mutableStateOf<String?>(null)

    private suspend fun load() {
        try {
            val said = done(wire.run(null, "gray", "cron", "list", "--json", seconds = 20))
            val row = runCatching { json.parseToJsonElement(said).jsonObject }.getOrNull() 
                ?: throw Trouble("The gateway plugin on this computer is too old to list routines.")
            val jobs = row.objects("jobs").mapNotNull(Routine::read)
            val tick = row.obj("health")?.obj("last_tick")?.long("at")?.times(1000)
            all = jobs
            asleep = row.obj("health") != null && jobs.any { it.active } && (tick == null || now() - tick > STALE)
            trouble = null
        } catch (why: Trouble) {
            trouble = why.message
        }
    }

    private fun done(ran: Ran): String {
        if (ran.ok) return ran.out
        val said = (ran.err.lines() + ran.out.lines()).map { it.trim() }.filter { it.isNotEmpty() }
        throw Trouble(said.lastOrNull()?.removePrefix("Error: ") ?: "Gray could not do this")
    }

    private fun act(said: String, vararg argv: String) {
        App.scope.launch {
            trying {
                done(wire.run(null, *argv))
                Flash.show(said)
            }
            load()
        }
    }

    @Composable
    override fun Show() {
        val nav = nav
        LaunchedEffect(wire.ready) {
            while (wire.ready) {
                if (wire.visible) load()
                delay(15_000)
            }
        }
        val jobs = all
        Column(Modifier.fillMaxSize().background(shade.page)) {
            Bar("Routines", nav::back, connection(wire))
            LazyColumn(contentPadding = WindowInsets.navigationBars.asPaddingValues()) {
                if (asleep) item("asleep") {
                    Words(
                        "The gateway is not running on ${title(wire)}, so nothing here will start by itself. Run gray gateway install there to keep it on.",
                        Modifier.padding(18.dp, 8.dp), type.small, shade.warn,
                    )
                }
                if (jobs != null && trouble != null) item("trouble") { Words(trouble.orEmpty(), Modifier.padding(18.dp, 8.dp), type.small, shade.del) }
                when {
                    jobs == null && trouble != null -> item("none") {
                        Empty("The routines could not be loaded", trouble) { TextButton("Try again") { App.scope.launch { load() } } }
                    }
                    jobs == null -> item("loading") { Empty("Loading routines") }
                    jobs.isEmpty() -> item("empty") {
                        Empty("No routines yet", "Ask Gray in a chat to do something later or again and again, such as checking the build every morning.")
                    }
                }
                listOf("Coming up" to "active", "Paused" to "paused", "Done" to "done").forEach { (label, state) ->
                    val some = jobs.orEmpty().filter { it.state == state }
                    if (some.isEmpty()) return@forEach
                    item("label $state") { Heading(label) }
                    items(some, { it.id }) { job -> Line(job) }
                }
            }
        }
        jobs?.find { it.id == open }?.let { Details(it) { open = null } }
    }

    @Composable
    private fun Line(job: Routine) = ListRow(
        job.name, under = listOfNotNull(job.rhythm, due(job)).joinToString(" · "), icon = Icons.Clock,
        end = { if (job.trouble != null) Glyph(Icons.Warning, color = shade.del, size = 18.dp) },
    ) { open = job.id }

    private fun due(job: Routine) = when {
        job.active -> job.next?.let { "next ${clock(it)}" }
        else -> job.last?.let { "last ${clock(it)}" }
    }

    @Composable
    private fun Details(job: Routine, onClose: () -> Unit) = Sheet(onClose, true) {
        var latest by remember(job.id) { mutableStateOf<String?>(null) }
        LaunchedEffect(job.id, job.last) {
            latest = try {
                wire.run(null, "sh", "-c", LATEST, "sh", job.id, seconds = 20).out.trim()
            } catch (_: Trouble) {
                null
            }
        }
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(18.dp, 4.dp, 18.dp, 14.dp).navigationBarsPadding(),
            Arrangement.spacedBy(12.dp),
        ) {
            Words(job.name, style = type.title)
            Words(
                listOfNotNull(job.rhythm, job.next?.takeIf { job.active }?.let { "next ${clock(it)}" }, job.last?.let { "last ${clock(it)}" })
                    .joinToString(" · "),
                style = type.small, color = shade.mute,
            )
            if (job.state != "done") Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
                if (job.active) TextButton("Run now", Modifier.weight(1f), Tone.Main) { act("Started", "sh", "-c", RUN, "sh", job.id) }
                if (job.active) TextButton("Pause", Modifier.weight(1f), Tone.Quiet) { act("Paused", "gray", "cron", "pause", job.id) }
                else TextButton("Resume", Modifier.weight(1f), Tone.Main) { act("Resumed", "gray", "cron", "resume", job.id) }
            }
            job.trouble?.let { Words(it, style = type.small, color = shade.del) }
            if (job.prompt.isNotBlank() && job.prompt.trim() != job.name) SelectionContainer { Words(job.prompt.trim()) }
            latest?.ifEmpty { null }?.let {
                Words("Latest result", style = type.small, color = shade.mute)
                SelectionContainer { Markdown(it) }
            }
        }
    }
}
