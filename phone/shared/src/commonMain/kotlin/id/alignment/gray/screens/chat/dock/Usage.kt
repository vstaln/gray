package id.alignment.gray.screens.chat.dock

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.json
import id.alignment.gray.wire.long
import id.alignment.gray.wire.number
import id.alignment.gray.wire.obj
import id.alignment.gray.wire.text
import id.alignment.gray.wire.texts
import id.alignment.gray.wire.yes
import kotlin.math.roundToInt
import kotlin.math.roundToLong
import kotlin.time.Clock
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

@Immutable
data class Meter(
    val used: Double = 0.0, val window: Double = 0.0, val cached: Double? = null, val cost: Double? = null,
    val keeps: Long = 0, val until: Long? = null,
) {
    val known get() = used > 0 && window > 0
    val full get() = used / window
    val short get() = "${tokens(used)} / ${tokens(window)}"

    private fun limits(row: JsonObject) = copy(window = row.number("context_window") ?: window, keeps = row.long("cache_ttl_ms") ?: keeps)

    private fun look(usage: JsonObject?): Meter {
        val used = usage?.number("input_tokens")?.takeIf { it > 0 } ?: return this
        val read = maxOf(usage.number("cache_read_input_tokens") ?: 0.0, usage.number("cached_tokens") ?: 0.0)
        val told = usage.yes("cache_reported") || read + (usage.number("cache_write_input_tokens") ?: 0.0) > 0
        return copy(cached = if (told) read / used * 100 else null)
    }

    private fun fill(row: JsonObject) = copy(used = row.number("context_used") ?: used)

    private fun sent(usage: JsonObject?): Meter {
        val sent = (usage?.number("input_tokens") ?: 0.0) + (usage?.number("output_tokens") ?: 0.0)
        val now = if (sent > 0) sent else usage?.number("total_tokens") ?: 0.0
        return if (now > 0) copy(used = now) else this
    }

    fun read(status: JsonObject): Meter = limits(status).look(status.obj("last_turn_usage")).fill(status).let { now ->
        val cost = status.obj("totals")?.number("cost_usd")?.takeIf { it > 0 }
        now.copy(cost = cost ?: now.cost, until = status.long("cache_left_ms")?.let { clock() + it } ?: now.until)
    }

    fun step(row: JsonObject): Meter = limits(row).fill(row).sent(row.obj("usage")).look(row.obj("usage")).let { now ->
        now.copy(until = if (now.cached != null && now.keeps > 0) clock() + now.keeps else null)
    }

    fun left(now: Long) = until?.let { (it - now) / 1000 }?.takeIf { it > 0 }

    fun rows(now: Long) = listOfNotNull(
        "Context" to "${tokens(used)} of ${tokens(window)}",
        "Full" to "${(full * 100).roundToInt()}%",
        cached?.let { "From cache" to "${tenth(it, true)}%" },
        left(now)?.let { "Cache expires in" to span(it) },
        cost?.let { "Cost" to dollars(it) },
    )
}

private fun clock() = Clock.System.now().toEpochMilliseconds()

private fun tenth(n: Double, always: Boolean = false): String {
    val tens = (n * 10).roundToLong()
    return if (tens % 10 == 0L && !always) "${tens / 10}" else "${tens / 10}.${tens % 10}"
}

fun tokens(count: Double) = when {
    count < 1000 -> "${count.roundToLong()}"
    count < 999_950 -> "${tenth(count / 1000)}k"
    else -> "${tenth(count / 1_000_000)}M"
}

fun dollars(cost: Double): String {
    if (cost < 0.01) return "under $0.01"
    val cents = (cost * 100).roundToLong()
    return "$${cents / 100}.${(cents % 100).toString().padStart(2, '0')}"
}

fun span(secs: Long) = if (secs >= 60) "${secs / 60}m" else "${secs}s"

@Composable
fun ticking(until: Long?): Long {
    val now by produceState(clock(), until) {
        value = clock()
        while (until != null && until > value) {
            val left = (until - value) / 1000
            delay(if (left > 60) (left % 60 + 1) * 1000 else 1000)
            value = clock()
        }
    }
    return now
}

@Composable
fun Gauge(seat: Seat) {
    val meter = seat.meter
    if (!meter.known) return
    Chip(meter.short, Modifier.semantics { contentDescription = "Context ${meter.short}" }) { seat.page = Page.Usage }
}

@Composable
fun UsageSheet(seat: Seat) = Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
    val meter = seat.meter
    Heading("Usage")
    if (!meter.known) Words("Nothing has been used yet.", Modifier.padding(18.dp, 12.dp), color = shade.mute)
    else meter.rows(ticking(meter.until)).forEach { (name, value) ->
        Row(Modifier.fillMaxWidth().heightIn(min = 40.dp).padding(18.dp, 6.dp), Arrangement.spacedBy(12.dp)) {
            Words(name, Modifier.weight(1f), color = shade.mute)
            Words(value, color = if (name == "Full" && meter.full > 0.85) shade.warn else shade.text)
        }
    }
}

@Composable
fun Standing(seat: Seat) {
    val chat = seat.chat ?: return
    val meter = seat.meter
    val left = meter.left(ticking(meter.until))
    val statuses = chat.statuses.mapNotNull { it.text("text") }
    val wake = wake(seat)
    val widget = widget(seat)
    widget?.let { Words(it, Modifier.padding(18.dp, 4.dp), type.code, shade.mute, 8) }
    val warm = if (meter.known) listOfNotNull(
        "${(meter.full * 100).roundToInt()}% full".takeIf { meter.full > 0.85 },
        meter.cached?.let { "${tenth(it, true)}% cache" }, left?.let(::span),
    ) else emptyList()
    val line = (statuses.map { it.trim() }.filter { it.isNotEmpty() } + listOfNotNull(wake) + warm).joinToString("   ")
    if (line.isNotEmpty()) Words(line, Modifier.fillMaxWidth().padding(18.dp, 2.dp), type.small, if (meter.known && meter.full > 0.85) shade.warn else shade.mute, 2)
}

private fun until(secs: Long): String {
    val days = secs / 86_400
    val hours = secs % 86_400 / 3600
    return when {
        secs < 60 -> "${secs}s"
        secs < 3600 -> "${(secs + 59) / 60}m"
        secs < 86_400 -> if (secs % 3600 / 60 == 0L) "${hours}h" else "${hours}h ${secs % 3600 / 60}m"
        else -> if (hours == 0L) "${days}d" else "${days}d ${hours}h"
    }
}

@Composable
private fun wake(seat: Seat): String? {
    val id = seat.chat?.session
    val ready = seat.wire.ready && !seat.wire.looking
    val scope = rememberCoroutineScope()
    var due by remember(id) { mutableStateOf(emptyList<Long>()) }
    var now by remember { mutableLongStateOf(clock() / 1000) }
    LifecycleResumeEffect(id, ready) {
        val job = scope.launch {
            while (id != null && ready) {
                val said = runCatching { seat.wire.run(null, "cat", ".gray/cron/jobs.json").out }.getOrDefault("")
                due = withContext(Dispatchers.Default) { due(said, id) }
                now = clock() / 1000
                delay(30_000)
            }
        }
        onPauseOrDispose { job.cancel() }
    }
    val first = due.minOrNull() ?: return null
    LaunchedEffect(first) {
        while (first > now) {
            delay(if (first - now < 90) 1000 else 15_000)
            now = clock() / 1000
        }
    }
    val at = if (first <= now) "now" else "in ${until(first - now)}"
    return if (due.size == 1) "wake $at" else "${due.size} wakes · next $at"
}

private fun due(said: String, id: String): List<Long> {
    val rows = runCatching { json.parseToJsonElement(said) as JsonArray }.getOrNull().orEmpty().filterIsInstance<JsonObject>()
    return rows.filter { job ->
        val state = job.text("state")
        val origin = job.obj("origin")
        job["enabled"] != JsonPrimitive(false) && (state == null || state == "active") && job.text("deliver") == "origin" &&
            origin?.text("platform") == "repl" && origin.text("chat") == id
    }.mapNotNull { it.long("next_run_at") }
}

@Composable
private fun widget(seat: Seat): String? {
    val ready = seat.wire.ready && !seat.wire.looking
    val cwd = seat.cwd
    val scope = rememberCoroutineScope()
    var text by remember(seat) { mutableStateOf<String?>(null) }
    LifecycleResumeEffect(cwd, ready) {
        val job = scope.launch {
            val argv = if (ready) runCatching { program(seat.wire) }.getOrNull() else null
            while (argv != null) {
                val said = runCatching { json.parseToJsonElement(seat.wire.run(cwd, *argv.toTypedArray(), seconds = 10).out) as JsonObject }.getOrNull()
                text = said?.takeIf { it.long("version") == 1L }?.text("text")?.trimEnd()?.ifBlank { null }
                delay(if (text == null) 15_000 else 5_000)
            }
            text = null
        }
        onPauseOrDispose { job.cancel() }
    }
    return text
}

private suspend fun program(wire: Wire): List<String>? {
    val row = json.parseToJsonElement(wire.run(null, "cat", ".gray/plugins/widgets.json").out) as? JsonObject
    return row?.takeIf { it.text("name") != "subagents" }?.texts("argv")?.ifEmpty { null }
}
