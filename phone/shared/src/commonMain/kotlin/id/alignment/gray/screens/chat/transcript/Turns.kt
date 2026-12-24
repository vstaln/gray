package id.alignment.gray.screens.chat.transcript

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.vector.ImageVector
import id.alignment.gray.Store
import id.alignment.gray.ui.Icons
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.long
import id.alignment.gray.wire.text
import id.alignment.gray.wire.texts
import id.alignment.gray.wire.yes
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

enum class Fold { Hidden, Folded, Listed, Open }

object Reading {
    private val store = Store("reading")
    private fun fold(key: String) = Fold.entries.find { it.name == store[key] } ?: Fold.Folded
    var thinking by mutableStateOf(fold("thinking"))
        private set
    var tools by mutableStateOf(fold("tools"))
        private set
    var headline by mutableStateOf(store["headline"] == "yes")
        private set

    fun set(thinking: Fold = this.thinking, tools: Fold = this.tools, headline: Boolean = this.headline) {
        this.thinking = thinking
        this.tools = tools
        this.headline = headline
        store["thinking"] = thinking.name
        store["tools"] = tools.name
        store["headline"] = if (headline) "yes" else null
    }
}

data class Steps(val thinking: Fold, val tools: Fold) {
    fun of(item: Item) = when (item) {
        is Item.Thinking -> thinking
        is Item.Tool -> tools
        else -> null
    }
}

@Immutable
data class Folds(
    val turns: Map<String, Boolean> = emptyMap(), val groups: Map<String, Boolean> = emptyMap(),
    val items: Map<String, Boolean> = emptyMap(), val whole: Set<String> = emptySet(),
)

@Immutable
class Face(val item: Item.Tool) {
    val name = item.name.substringAfterLast("__")
    val title = when (name) {
        "bash", "shell" -> "Run"
        "" -> "Tool"
        else -> name.replace('_', ' ').replace('-', ' ').replaceFirstChar { it.uppercase() }
    }
    val subject = item.args?.let { map ->
        SUBJECTS.firstNotNullOfOrNull(map::text) ?: map.values.firstNotNullOfOrNull { (it as? JsonPrimitive)?.takeIf { word -> word.isString }?.content }
    } ?: item.row.text("args").orEmpty()
    val shell = title == "Run" && subject.isNotEmpty()
    private val line = subject.lineSequence().first().trim()
    val deeds: List<Deed>? = when {
        subject.isEmpty() -> null
        shell -> deeds(subject)
        else -> when (name.lowercase()) {
            "edit", "multiedit", "multi_edit", "str_replace" -> Verb.Edit to base(line)
            "write", "write_file" -> Verb.Write to base(line)
            "read", "read_file", "view" -> Verb.View to base(line)
            "ls", "list" -> Verb.List to base(line)
            "grep", "glob", "search", "web_search", "websearch" -> Verb.Search to line
            else -> null
        }?.let { listOf(it.first to listOf(it.second)) }
    }
    private val told = deeds.takeIf { !item.failed }
    val verb = told?.first()?.first
    val images = item.row.texts("images")
    val language = deeds?.singleOrNull()?.takeIf { it.first == Verb.View && it.second.size == 1 }?.let { language(it.second[0]) }.orEmpty()
    val input = item.args?.takeIf { !shell && it.size > 1 }?.entries?.joinToString("\n") { (key, value) ->
        val said = (value as? JsonPrimitive)?.contentOrNull ?: value.toString()
        if ('\n' in said) "$key:\n$said" else "$key: $said"
    } ?: subject
    val output = item.output.orEmpty().trim('\n').trimEnd().let { said ->
        val first = said.substringBefore('\n')
        val marked = images.isNotEmpty() && first.startsWith("Shown: ") && "; skipped:" !in first && "(showing first" !in first
        if (marked) said.substringAfter('\n', "").trimStart('\n') else said
    }
    val path = item.args?.let { it.text("path") ?: it.text("file_path") }
    val label = when {
        told != null -> told[0].first.let { if (item.done) it.past else it.now } to summary(told, !item.done)
        else -> title to firstLine(subject)
    }
    val doing = when {
        deeds != null -> deeds[0].first.now to summary(deeds, true)
        title != "Run" -> title to line
        line.isEmpty() -> "Working" to ""
        else -> "Running" to gist(line)
    }
    val suffix = item.exit?.let { ", $it" } ?: if (item.failed) ", failed" else ""
    val titled = verb == null && '\n' !in input && input.length <= 80
    val icon: ImageVector = when (verb) {
        Verb.View -> Icons.File
        Verb.List -> Icons.Folder
        Verb.Search -> Icons.Search
        Verb.Edit, Verb.Write -> Icons.FileText
        Verb.Wait -> Icons.Clock
        null -> item.name.lowercase().let { name ->
            fun has(vararg words: String) = words.any { it in name }
            when {
                has("bash", "shell", "exec") -> Icons.SquareTerminal
                has("edit", "write", "patch") -> Icons.FileText
                has("search", "grep", "glob", "find") -> Icons.Search
                has("fetch", "web", "browser", "url") -> Icons.ExternalLink
                has("read", "file", "view") -> Icons.File
                has("agent", "task") -> Icons.Bot
                else -> Icons.Settings
            }
        }
    }

    fun asks() = input.isNotBlank() && !(titled && output.isNotEmpty())

    private companion object {
        val SUBJECTS = listOf("command", "path", "file_path", "query", "pattern", "url", "prompt", "description", "name")
    }
}

fun firstLine(text: String) = text.lineSequence().map { it.trim().trim('*', '#', '`').trim() }.find { it.isNotEmpty() }.orEmpty().take(240)

fun took(ms: Long): String {
    val s = ms / 1000
    return when {
        s < 60 -> "${maxOf(s, 1)}s"
        s < 3600 -> "${s / 60}m ${s % 60}s"
        else -> "${s / 3600}h ${s % 3600 / 60}m"
    }
}

@Immutable
sealed interface Row {
    val key: String
    val gap: Int

    data class Head(
        override val key: String, override val gap: Int, val said: String, val about: String, val tally: String,
        val open: Boolean, val foldable: Boolean, val failed: Boolean, val running: Boolean, val asking: Boolean,
    ) : Row
    data class Group(
        override val key: String, override val gap: Int, val said: String, val failed: Int, val open: Boolean, val images: List<String>,
    ) : Row
    data class Step(
        override val key: String, override val gap: Int, val item: Item, val face: Face?, val open: Boolean,
        val live: Boolean, val asking: Boolean, val inset: Boolean,
    ) : Row
    data class Body(
        override val key: String, override val gap: Int, val item: Item, val face: Face?, val whole: Boolean, val inset: Boolean,
    ) : Row
    data class Said(override val key: String, override val gap: Int, val item: Item.User) : Row
    data class Piece(override val key: String, override val gap: Int, val text: String, val live: Boolean,
        val mute: Boolean = false, val inset: Boolean = false,
    ) : Row
    data class Note(override val key: String, override val gap: Int, val item: Item.Note) : Row
    data class Foot(override val key: String, override val gap: Int, val changed: Int, val answer: String) : Row
}

data class View(val items: List<Item>, val running: Boolean, val folds: Folds, val steps: Steps) {
    val asking = items.any { it is Item.Ask }
}

private fun asks(item: Item?) = item is Item.User || item is Item.Fold

class Turn(val all: List<Item>, val running: Boolean, private val asking: Boolean, val folds: Folds, val steps: Steps, faces: Map<String, Face>) {
    val key = "t${all.first().key}"
    val items = all.filter { it !is Item.End }
    private val end = all.lastOrNull { it is Item.End } as? Item.End
    private val interrupted = end?.row?.yes("interrupted") == true
    private val failed = end != null && !interrupted && "ok" in end.row && !end.row.yes("ok")
    val faces = items.filterIsInstance<Item.Tool>().associate { tool -> tool.key to (faces[tool.key]?.takeIf { it.item === tool } ?: Face(tool)) }
    private fun work(item: Item) = item is Item.Thinking || item is Item.Tool
    private val worked = items.any(::work)
    private val thought = worked && items.none { it is Item.Tool }
    private val foldable = items.any { steps.of(it).let { mode -> mode != null && mode != Fold.Hidden } }
    private val steered = items.dropWhile(::asks).any { it is Item.User }
    private val open = foldable && (folds.turns[key] ?: (interrupted || failed || steered || usual(items)))
    val answer = items.drop(items.indexOfLast(::work) + 1).filterIsInstance<Item.Text>().joinToString("\n\n") { it.text.trim() }
    val rows = rows()

    fun same(all: List<Item>, running: Boolean, asking: Boolean, folds: Folds, steps: Steps) =
        this.running == running && this.asking == asking && this.folds === folds && this.steps == steps &&
            this.all.size == all.size && all.indices.all { this.all[it] === all[it] }

    private fun usual(items: List<Item>): Boolean {
        val mode = when {
            items.any { it is Item.Tool } && steps.tools != Fold.Hidden -> steps.tools
            items.any { it is Item.Thinking } -> steps.thinking
            else -> Fold.Folded
        }
        return mode == Fold.Listed || mode == Fold.Open
    }

    fun groups(): List<List<Item>> {
        val out = ArrayList<ArrayList<Item>>()
        var next = true
        for (item in items) {
            val mode = steps.of(item)
            if (mode == null) {
                next = true
                continue
            }
            if (mode == Fold.Hidden && !(item is Item.Tool && item.failed)) continue
            if (next) out += arrayListOf(item) else out.last() += item
            next = false
        }
        return out
    }

    private fun spread(group: List<Item>) = folds.groups[group[0].key] ?: (group.any { folds.items[it.key] == true } || usual(group))

    private fun finished(item: Item) = if (item is Item.Tool) item.done else !running || item !== items.last()

    private fun opened(item: Item) = folds.items[item.key] ?: when (item) {
        is Item.Fold -> item.kind == "report" && !item.row.yes("event")
        else -> steps.of(item) == Fold.Open
    }

    private fun tally(group: List<Item>): Pair<String, Int> {
        val counts = IntArray(7)
        var bad = 0
        for (item in group.filter(::finished)) {
            if (item !is Item.Tool) {
                counts[0]++
                continue
            }
            val face = faces.getValue(item.key)
            if (item.failed) bad++
            val deed = face.deeds?.first()?.takeIf { !item.failed }
            val many = maxOf(1, deed?.second?.size ?: 1)
            when (deed?.first) {
                null -> counts[if (face.title == "Run") 1 else 6]++
                Verb.Wait -> counts[1]++
                Verb.View -> counts[2] += many
                Verb.Edit, Verb.Write -> counts[3] += many
                Verb.Search -> counts[4]++
                Verb.List -> counts[5] += many
            }
        }
        return counts.withIndex().filter { it.value > 0 }.joinToString(", ") { (n, count) ->
            "$count ${if (count == 1) ONE[n] else MANY[n]}"
        } to bad
    }

    private fun current(): Pair<String, String> {
        val busy = items.filter { it is Item.Tool && !it.done }
        if (busy.isNotEmpty()) {
            val (verb, what) = faces.getValue(busy[0].key).doing
            return verb to if (busy.size > 1 && what.isNotEmpty()) "$what and ${busy.size - 1} more" else what
        }
        return when (val last = items.lastOrNull()) {
            is Item.Tool -> faces.getValue(last.key).doing
            is Item.Thinking -> "Thinking" to ""
            is Item.Text -> "Writing" to ""
            else -> "Working" to ""
        }
    }

    private fun headline(): String {
        val ms = end?.row?.let { it.long("took") ?: it.long("duration_ms") }
        val verb = when {
            interrupted -> "Stopped"
            failed -> "Failed"
            thought -> "Thought"
            else -> "Worked"
        }
        return if (ms == null) verb else "$verb ${if (interrupted || failed) "after" else "for"} ${took(ms)}"
    }

    private fun head(gap: Int): Row {
        val waits = running && asking
        val (said, about) = when {
            waits -> "Waiting for your answer" to ""
            running -> current()
            else -> headline() to ""
        }
        val tally = if (running || !foldable || thought) "" else tally(groups().flatten()).first
        return Row.Head(key, gap, said, about, tally, open, foldable && !running, failed, running, waits)
    }

    private fun changed(): Int = end?.row?.long("changed")?.toInt() ?: faces.values.filter { face ->
        !face.item.failed && face.item.name.lowercase().let { "edit" in it || "write" in it || "patch" in it }
    }.mapNotNull { it.path }.distinct().size

    private fun rows(): List<Row> {
        val out = ArrayList<Row>()
        val last = items.indexOfLast(::work) + 1
        val headed = !running && (interrupted || failed || foldable)
        val told = running || !foldable || open
        val groups = groups()
        val single = !running && groups.size == 1
        val starts = groups.associateBy { it[0].key }
        var head = !headed
        fun step(last: Row?) = if (last is Row.Step || last is Row.Group || last is Row.Head) 0 else 12
        fun write(item: Item, text: String, live: Boolean, inset: Boolean = false, first: Int = 6) = pieces(text).forEachIndexed { at, piece ->
            if (!live) Parsed.of(piece)
            out += Row.Piece("${item.key}/$at", if (at == 0) first else 14, piece, live, item !is Item.Text, inset)
        }
        fun add(item: Item, inset: Boolean) {
            val live = running && if (item is Item.Tool) !item.done else item === items.last()
            val bare = item is Item.Thinking && thought && !running
            val open = bare || opened(item)
            if (!bare) out += Row.Step(item.key, step(out.lastOrNull()), item, faces[item.key], open, live, asking && live, inset)
            if (!open) return
            if (item is Item.Thinking) write(item, item.text, live, inset)
            val event = item is Item.Fold && item.row.yes("event")
            if (item is Item.Fold && !event) item.row.text("text")?.takeIf { it.isNotBlank() }?.let { write(item, it, false) }
            if (item is Item.Tool || item is Item.Fold && (event || item.kind == "relay" || item.row.texts("attachments").isNotEmpty())) {
                out += Row.Body("b${item.key}", 2, item, faces[item.key], item.key in folds.whole, inset)
            }
        }
        items.forEachIndexed { n, item ->
            if (!head && (!asks(item) || n > 0)) {
                out += head(16)
                head = true
            }
            if (steps.of(item) != null) {
                val group = starts[item.key]?.takeIf { told } ?: return@forEachIndexed
                val wide = single || spread(group)
                val shown = group.filter { wide || finished(it) }
                val listed = shown.size > 1 && !single
                if (listed) {
                    val (said, bad) = tally(group)
                    val images = if (wide) emptyList() else group.flatMap { faces[it.key]?.images.orEmpty() }
                    out += Row.Group("g${item.key}", step(out.lastOrNull()), said.ifEmpty { "Working" }, bad, wide, images)
                }
                if (wide || shown.size == 1) shown.forEach { add(it, listed) }
                return@forEachIndexed
            }
            val always = asks(item) || item is Item.Note && item.level != "info" && item.level != "divider"
            if (!always && !told && n < last) return@forEachIndexed
            when (item) {
                is Item.User -> out += Row.Said(item.key, 32, item)
                is Item.Fold -> add(item, false)
                is Item.Note -> out += Row.Note(item.key, 16, item)
                is Item.Text -> write(item, item.text, item.live && running, first = 14)
                else -> Unit
            }
        }
        if (!head || running) out += head(16)
        val changed = if (running) 0 else changed()
        if (!running && (answer.isNotEmpty() || changed > 0)) out += Row.Foot("f$key", 2, changed, answer)
        return out
    }

    private companion object {
        val ONE = listOf("thought", "command", "file read", "file edit", "search", "folder listed", "other tool")
        val MANY = listOf("thoughts", "commands", "files read", "file edits", "searches", "folders listed", "other tools")
    }
}

fun turns(view: View, old: List<Turn>): List<Turn> {
    val split = ArrayList<ArrayList<Item>>()
    var closed = true
    for (item in view.items) {
        if (item is Item.Ask) continue
        val last = split.lastOrNull()?.last()
        val steering = !closed && (last is Item.Tool || asks(last))
        val opens = split.isEmpty() || when (item) {
            is Item.User -> !item.steer && (item.waiting || !steering)
            is Item.Fold -> !item.steer && !steering
            is Item.Note -> closed
            else -> false
        }
        if (opens) split += arrayListOf(item) else split.last() += item
        closed = item is Item.End
    }
    val known = old.associateBy { it.key }
    return split.mapIndexed { n, all ->
        val running = view.running && n == split.lastIndex && !closed
        val asking = running && view.asking
        val was = known["t${all[0].key}"]
        if (was != null && was.same(all, running, asking, view.folds, view.steps)) was
        else Turn(all, running, asking, view.folds, view.steps, was?.faces.orEmpty())
    }
}
