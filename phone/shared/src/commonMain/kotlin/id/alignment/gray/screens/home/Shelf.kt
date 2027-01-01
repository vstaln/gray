package id.alignment.gray.screens.home

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import id.alignment.gray.App
import id.alignment.gray.Store
import id.alignment.gray.screens.ChatScreen
import id.alignment.gray.screens.ago
import id.alignment.gray.screens.name
import id.alignment.gray.ui.nav
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.json
import id.alignment.gray.wire.long
import id.alignment.gray.wire.obj
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.text
import id.alignment.gray.wire.texts
import id.alignment.gray.wire.yes
import kotlin.io.encoding.Base64
import kotlin.time.Clock
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

@Immutable
@Serializable
data class Listed(val id: String, val cwd: String?, val title: String, val at: Long) {
    val folder get() = cwd?.trimEnd('/')?.substringAfterLast('/')?.ifEmpty { "/" }
}

@Serializable
private data class Kept(
    val pins: List<String> = emptyList(), val archive: Set<String> = emptySet(), val unread: List<String> = emptyList(),
    val group: String = "date", val busy: Set<String> = emptySet(), val away: Set<String> = emptySet(),
    val items: List<String> = emptyList(), val begun: Boolean = false, val chats: List<Listed> = emptyList(),
)

enum class Mark(val word: String) { Asks("Waiting"), Works("Working"), Unread("Unread"), Elsewhere("Open elsewhere") }

class Shelf private constructor(val wire: Wire) {
    private val store = Store("home-${wire.computer.id}")
    private var kept = store["kept"]?.let { runCatching { json.decodeFromString<Kept>(it) }.getOrNull() } ?: Kept()

    var chats by mutableStateOf(kept.chats.ifEmpty { null })
        private set
    var trouble by mutableStateOf<String?>(null)
        private set
    var pins by mutableStateOf(kept.pins)
        private set
    var archive by mutableStateOf(kept.archive)
        private set
    var unread by mutableStateOf(kept.unread)
        private set
    var group by mutableStateOf(kept.group)
        private set
    var items by mutableStateOf(kept.items)
        private set
    var archived by mutableStateOf(false)
    var away by mutableStateOf(emptyMap<String, Boolean>())
        private set
    var helpers by mutableStateOf(emptyMap<String, Int>())
        private set
    private var loading: Job? = null
    private var rounds = 0

    init {
        App.scope.launch {
            snapshotFlow { wire.ready to wire.working }.collectLatest { (ready, working) ->
                if (!ready) return@collectLatest
                val done = kept.busy - working
                if (done.isNotEmpty()) delay(3000)
                settle(done)
                if (kept.busy != working) save { copy(busy = working) }
                load()
            }
        }
        App.scope.launch {
            snapshotFlow { wire.ready }.collect { if (it && !kept.begun && !wire.looking) begin() }
        }
    }

    private fun save(change: Kept.() -> Kept) {
        kept = kept.change()
        if (!wire.forgotten) store["kept"] = json.encodeToString(kept)
    }

    private suspend fun begin() {
        try {
            val window = whole(wire, "~/.gray/gui/window.json")
            val unsent = whole(wire, "~/.gray/gui/unsent.json")
            val bar = whole(wire, "~/.gray/gui/settings.json")?.obj("sidebar")
            pins = (pins + window?.texts("pinned").orEmpty()).distinct()
            archive = archive + window?.texts("archived").orEmpty()
            unread = (unread + unsent?.texts("unread").orEmpty()).distinct()
            bar?.text("group")?.let { group = it }
            items = bar?.texts("items").orEmpty()
            save { copy(pins = this@Shelf.pins, archive = this@Shelf.archive, unread = this@Shelf.unread, group = this@Shelf.group, items = this@Shelf.items, begun = true) }
        } catch (_: Trouble) {
        }
    }

    private suspend fun whole(wire: Wire, path: String): JsonObject? {
        val there = wire.run(null, "sh", "-c", "test -f \"\$HOME/\$1\"", "sh", path.removePrefix("~/")).ok
        if (!there) return null
        val text = fetch(wire, path).decodeToString()
        return withContext(Dispatchers.Default) { runCatching { json.parseToJsonElement(text).jsonObject }.getOrNull() }
    }

    private fun settle(done: Set<String>) {
        val fresh = done.filter { it !in unread && !onScreen(it) }
        if (fresh.isEmpty()) return
        unread = unread + fresh
        save { copy(unread = this@Shelf.unread) }
    }

    private fun onScreen(id: String): Boolean {
        val top = App.nav.top as? ChatScreen
        return wire.visible && top?.wire === wire && top.chat?.session == id
    }

    fun seen(id: String) {
        if (id !in unread) return
        unread = unread - id
        save { copy(unread = this@Shelf.unread) }
    }

    fun pin(id: String) {
        pins = if (id in pins) pins - id else pins + id
        save { copy(pins = this@Shelf.pins) }
    }

    fun store(id: String) {
        val back = id in archive
        archive = if (back) archive - id else archive + id
        save { copy(archive = this@Shelf.archive) }
        Flash.show(if (back) "Restored" else "Archived")
    }

    fun group(by: String) {
        group = by
        save { copy(group = by) }
    }

    fun load(): Job {
        loading?.takeIf { it.isActive }?.let { return it }
        return App.scope.launch { read() }.also { loading = it }
    }

    private suspend fun read() {
        try {
            val said = if (wire.looking) wire.ask("sessions") else wire.serve("sessions") { put("limit", 200) }
            val rows = withContext(Dispatchers.Default) {
                said.objects("sessions").mapNotNull { row ->
                    val at = row.long("last_message_at") ?: 0
                    Listed(row.text("id") ?: return@mapNotNull null, row.text("cwd"), name(row), if (at < 100_000_000_000) at * 1000 else at)
                }.sortedByDescending { it.at }
            }
            if (chats != rows) {
                chats = rows
                save { copy(chats = rows.take(60)) }
            }
            trouble = null
        } catch (why: Trouble) {
            trouble = why.message
        }
    }

    suspend fun scan() {
        if (!wire.ready || wire.looking) return
        val ran = try {
            wire.run(null, "sh", "-c", if (rounds++ % 4 == 0) SCAN + HELPERS else SCAN, seconds = 20)
        } catch (_: Trouble) {
            return
        }
        val now = HashMap<String, Boolean>()
        val busy = HashMap<String, Int>()
        ran.out.lineSequence().map { it.split(' ') }.forEach {
            if (it.size == 2) now[it[0]] = it[1] == "1"
            if (it.size == 3) busy[it[1]] = it[2].toIntOrNull() ?: 0
        }
        if (rounds % 4 == 1) helpers = busy
        val works = now.filterValues { it }.keys
        val ended = kept.away - works
        settle(ended)
        if (kept.away != works) save { copy(away = works) }
        if (now != away) {
            away = now
            load()
        }
    }

    fun mark(id: String) = when {
        id in wire.asking -> Mark.Asks
        id in wire.working || away[id] == true -> Mark.Works
        id in unread -> Mark.Unread
        id in away -> Mark.Elsewhere
        else -> null
    }

    fun under(chat: Listed): String {
        val busy = helpers[chat.id] ?: 0
        val whenever = when (mark(chat.id)) {
            Mark.Asks -> "Waiting for you"
            Mark.Works -> null
            else -> if (busy > 0) "$busy ${if (busy == 1) "subagent" else "subagents"} working" else ago(chat.at)
        }
        return listOfNotNull(place(chat.cwd), whenever).joinToString(" · ")
    }

    fun place(cwd: String?) = when {
        cwd == null -> null
        cwd.trimEnd('/') == wire.home?.trimEnd('/') -> "Home"
        else -> cwd.trimEnd('/').substringAfterLast('/').ifEmpty { "/" }
    }

    fun groups(): List<Pair<String, List<Listed>>> {
        val all = chats ?: return emptyList()
        val by = all.associateBy { it.id }
        val pinned = pins.mapNotNull { by[it] }
        val rest = all.filter { it.id !in pins && (it.id in archive) == archived }
        val groups = when (group) {
            "project" -> rest.groupBy { place(it.cwd) ?: "Home" }.toList()
            "none" -> listOf("Sessions" to rest)
            else -> rest.groupBy { day(it.at) }.toList()
        }
        return (listOf("Pinned" to pinned) + groups).filter { it.second.isNotEmpty() }
    }

    suspend fun rename(id: String, title: String) {
        val name = title.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ").take(80)
        val ran = wire.run(null, "sh", "-c", RENAME, "sh", id, stdin = name)
        if (!ran.ok) throw Trouble(ran.err.trim())
        load().join()
        load().join()
    }

    companion object {
        private val all = HashMap<String, Shelf>()
        fun of(wire: Wire) = all[wire.computer.id]?.takeIf { it.wire === wire } ?: Shelf(wire).also { all[wire.computer.id] = it }

        private const val RENAME = $$"""f="${GRAY_HOME:-$HOME/.gray}/sessions/$1.title"
t=$(cat)
if [ -n "$t" ]; then printf %s "$t" >"$f"; else rm -f "$f"; fi"""

        private const val SCAN = $$"""cd "${GRAY_HOME:-$HOME/.gray}/sessions" 2>/dev/null || exit 0
command -v flock >/dev/null || exit 0
for f in *.open; do
[ -f "$f" ] || continue
if ( flock -n -s 9 ) 9<"$f"; then continue; fi
id=${f%.open}
w=0
if [ ! -e "$id.ended" ]; then
last=$(tail -c 262144 "$id.jsonl" 2>/dev/null | grep -a '"role":"\(user\|assistant\)"' | grep -av '"injected":true' | tail -n 1)
since=$(grep -o '"started_ms":[0-9]*' "$f" | tr -dc 0-9)
at=$(printf %s "$last" | grep -ao '"timestamp":[0-9]*' | head -n 1 | tr -dc 0-9)
case "$last" in *'"role":"user"'*|*'"type":"tool_use"'*) [ "${at:-0}" -ge "${since:-0}" ] && w=1;; esac
fi
echo "$id $w"
done
"""

        private const val HELPERS = $$"""[ -n "$(find ../subagents/runs -name '*.json' -mmin -15 2>/dev/null | head -n 1)" ] || exit 0
gray subagents entries --all 2>/dev/null | awk -F'"' '/^ *"owner": /{o=$4} /^ *"running": true/{n[o]++} END{for(o in n) print "+", o, n[o]}'
"""
    }
}

fun day(at: Long): String {
    val now = Clock.System.now().toEpochMilliseconds()
    val days = (now + offset(now)).floorDiv(86_400_000L) - (at + offset(at)).floorDiv(86_400_000L)
    return when {
        days <= 0 -> "Today"
        days == 1L -> "Yesterday"
        days < 7 -> "Last 7 days"
        else -> "Older"
    }
}

fun clock(at: Long): String {
    val now = Clock.System.now().toEpochMilliseconds()
    val here = at + offset(at)
    val today = (now + offset(now)).floorDiv(86_400_000L)
    val days = here.floorDiv(86_400_000L)
    val minutes = here.mod(86_400_000L) / 60_000
    val time = "${(minutes / 60).toString().padStart(2, '0')}:${(minutes % 60).toString().padStart(2, '0')}"
    if (days == today) return time
    val z = days + 719_468
    val era = z.floorDiv(146_097L)
    val of = z.mod(146_097L)
    val year = (of - of / 1460 + of / 36_524 - of / 146_096) / 365
    val passed = of - (365 * year + year / 4 - year / 100)
    val month = (5 * passed + 2) / 153
    val date = passed - (153 * month + 2) / 5 + 1
    val names = listOf("Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec", "Jan", "Feb")
    return if (era < 0) time else "$date ${names[month.toInt()]}, $time"
}

suspend fun fetch(wire: Wire, path: String, most: Long = 100_000_000): ByteArray {
    val parts = ArrayList<ByteArray>()
    var at = 0L
    do {
        val said = wire.ask("fetch") { put("path", path); put("at", at) }
        if ((said.long("size") ?: 0) > most) throw Trouble("This file is too large for the phone.")
        val part = withContext(Dispatchers.Default) { Base64.decode(said.text("data").orEmpty()) }
        parts += part
        at += part.size
    } while (said.yes("more") && part.isNotEmpty())
    val out = ByteArray(at.toInt())
    var to = 0
    parts.forEach { it.copyInto(out, to); to += it.size }
    return out
}
