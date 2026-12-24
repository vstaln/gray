package id.alignment.gray.screens.work

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import id.alignment.gray.App
import id.alignment.gray.screens.home.HomeDoors
import id.alignment.gray.ui.Shade
import id.alignment.gray.ui.shade
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

enum class Side { Same, Add, Del }

@Immutable
class Strip(val side: Side, val old: Int, val new: Int, val text: String, val hunk: Hunk, val at: Int) {
    val number get() = if (side == Side.Del) old else new
}

@Stable
class Hunk(val number: Int, val file: Changed) {
    val rows = ArrayList<Strip>()
    var ink by mutableStateOf<List<AnnotatedString>?>(null)
        private set
    private var drawn: Shade? = null

    fun color(shade: Shade) {
        val paint = HomeDoors.highlight ?: return
        if (drawn == shade || rows.sumOf { it.text.length } > 200_000) return
        drawn = shade
        App.scope.launch {
            val made = withContext(Dispatchers.Default) { lined(paint(rows.joinToString("\n") { it.text }, language(file.path), shade)) }
            if (drawn == shade) ink = made
        }
    }
}

@Stable
class Changed(val id: Int, val path: String, val was: String?, val state: String?) {
    val hunks = ArrayList<Hunk>()
    var add = 0
    var del = 0
    val rows by lazy { hunks.flatMap { it.rows } }
}

fun language(path: String): String {
    val name = path.substringAfterLast('/')
    return name.substringAfterLast('.', name).lowercase()
}

fun lined(text: AnnotatedString): List<AnnotatedString> {
    val spans = text.spanStyles.sortedBy { it.start }
    val out = ArrayList<AnnotatedString>()
    val open = ArrayList<AnnotatedString.Range<SpanStyle>>()
    var next = 0
    var from = 0
    while (from <= text.length) {
        val to = text.text.indexOf('\n', from).let { if (it < 0) text.length else it }
        while (next < spans.size && spans[next].start < to) open += spans[next++]
        open.removeAll { it.end <= from }
        out += AnnotatedString(text.text.substring(from, to), open.map {
            AnnotatedString.Range(it.item, maxOf(it.start, from) - from, minOf(it.end, to) - from)
        })
        from = to + 1
    }
    return out
}

private val starts = Regex("^@@ -(\\d+)(?:,(\\d+))? \\+(\\d+)(?:,(\\d+))? @@")

fun parse(diff: String): List<Changed> {
    val out = ArrayList<Changed>()
    var head = ArrayList<String>()
    var file: Changed? = null
    var hunk: Hunk? = null
    var old = 0
    var new = 0
    var oldLeft = 0
    var newLeft = 0
    fun begin(): Changed? {
        val made = headed(out.size, head) ?: return null
        head = ArrayList()
        out += made
        return made
    }
    diff.splitToSequence('\n').forEach { line ->
        val now = hunk
        if (now != null && (oldLeft > 0 || newLeft > 0)) {
            val text = line.drop(1).removeSuffix("\r")
            val side = when (line.firstOrNull()) {
                '+' -> Side.Add
                '-' -> Side.Del
                '\\' -> return@forEach
                else -> Side.Same
            }
            now.file.apply { if (side == Side.Add) add++ else if (side == Side.Del) del++ }
            now.rows += Strip(side, old, new, text, now, now.rows.size)
            if (side != Side.Add) { old++; oldLeft-- }
            if (side != Side.Del) { new++; newLeft-- }
            return@forEach
        }
        when {
            line.startsWith("diff --git ") -> {
                begin()
                head += line
                file = null
                hunk = null
            }
            line.startsWith("@@ ") -> {
                val found = starts.find(line) ?: return@forEach
                val owner = file ?: begin()?.also { file = it } ?: return@forEach
                val (a, b, c, d) = found.destructured
                old = a.toInt()
                new = c.toInt()
                oldLeft = b.ifEmpty { "1" }.toInt()
                newLeft = d.ifEmpty { "1" }.toInt()
                hunk = Hunk(owner.hunks.size, owner).also { owner.hunks += it }
            }
            line.startsWith("\\") -> Unit
            else -> if (file == null) head += line
        }
    }
    begin()
    return out
}

private fun headed(id: Int, head: List<String>): Changed? {
    val first = head.firstOrNull() ?: return null
    fun after(start: String) = head.firstOrNull { it.startsWith(start) }?.removePrefix(start)?.let(::plain)
    val from = after("--- ")?.takeIf { it != "/dev/null" }?.removePrefix("a/")
    val to = after("+++ ")?.takeIf { it != "/dev/null" }?.removePrefix("b/")
    val was = after("rename from ")
    val now = after("rename to ")
    val same = first.removePrefix("diff --git ").let { both ->
        if (both.startsWith('"')) plain(both.substring(0, both.indexOf('"', 1) + 1)).removePrefix("a/")
        else both.substring(0, both.length / 2).removePrefix("a/")
    }
    val state = when {
        head.any { it.startsWith("new file") } -> "New"
        head.any { it.startsWith("deleted file") } -> "Deleted"
        was != null -> "Renamed from $was"
        head.any { it.startsWith("Binary files") } -> "Binary"
        head.any { it.startsWith("old mode") } -> "Mode changed"
        else -> null
    }
    return Changed(id, now ?: to ?: from ?: same, was, state)
}

private fun plain(path: String): String {
    val name = path.trimEnd('\t')
    if (!name.startsWith('"')) return name
    val bytes = ArrayList<Byte>()
    val text = name.trim('"')
    var at = 0
    while (at < text.length) {
        val c = text[at]
        if (c != '\\' || at + 1 >= text.length) {
            c.toString().encodeToByteArray().forEach { bytes += it }
            at++
            continue
        }
        val octal = text.substring(at + 1, minOf(at + 4, text.length)).takeIf { it.length == 3 }?.toIntOrNull(8)
        if (octal != null) {
            bytes += octal.toByte()
            at += 4
        } else {
            bytes += when (val e = text[at + 1]) { 't' -> 9; 'n' -> 10; else -> e.code }.toByte()
            at += 2
        }
    }
    return bytes.toByteArray().decodeToString()
}

fun between(from: Strip, to: Strip): String {
    val (a, b) = from.number to to.number
    val (x, y) = (from.side == Side.Del) to (to.side == Side.Del)
    return when {
        x && y -> if (a == b) "removed line $a" else "removed lines $a-$b"
        x -> "removed line $a to line $b"
        y -> "line $a to removed line $b"
        else -> if (a == b) "line $a" else "lines $a-$b"
    }
}

fun near(path: String, top: String?, cwd: String): String {
    if (top == null || top.trimEnd('/') == cwd.trimEnd('/')) return path
    val full = "${top.trimEnd('/')}/$path"
    return full.removePrefix("${cwd.trimEnd('/')}/")
}
