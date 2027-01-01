package id.alignment.gray.screens.chat.transcript

import androidx.compose.runtime.Immutable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

enum class Mark { Bold, Italic, Strike, Code, Link }

data class Span(val from: Int, val to: Int, val mark: Mark, val url: String? = null)

@Immutable
data class Inline(val text: String, val spans: List<Span>)

@Immutable
sealed interface Block {
    val indent: Int
    val quote: Int

    data class Para(val words: Inline, val level: Int, val marker: String?, override val indent: Int, override val quote: Int) : Block
    data class Code(val text: String, val language: String, override val indent: Int, override val quote: Int) : Block
    data class Table(val rows: List<List<Inline>>, val ends: List<Int>, override val indent: Int, override val quote: Int) : Block
    data class Rule(override val indent: Int, override val quote: Int) : Block
}

fun Block.texts() = when (this) {
    is Block.Para -> listOf(words.text)
    is Block.Code -> listOf(text)
    is Block.Table -> rows.flatten().map { it.text }
    is Block.Rule -> emptyList()
}

object Parsed {
    private val kept = MutableStateFlow(emptyMap<String, List<Block>>())

    fun known(text: String) = kept.value[text]

    fun of(text: String): List<Block> = known(text) ?: blocks(text).also { made ->
        kept.update { old -> (if (old.size > 800) old.entries.drop(200).associate { it.toPair() } else old) + (text to made) }
    }
}

private const val PIECE = 3500

fun pieces(text: String): List<String> {
    if (text.length <= PIECE) return listOf(text)
    val out = ArrayList<String>()
    var start = 0
    var safe = 0
    var at = 0
    var fence: String? = null
    while (at < text.length) {
        val end = text.indexOf('\n', at).let { if (it < 0) text.length else it + 1 }
        if (end - start > PIECE && safe > start) {
            out += text.substring(start, safe)
            start = safe
        }
        val bare = text.substring(at, end).trim()
        at = end
        val mark = "`~".firstNotNullOfOrNull { c -> bare.takeWhile { it == c }.takeIf { it.length >= 3 } }
        val open = fence
        if (open == null) fence = mark else if (mark != null && mark.startsWith(open) && mark == bare) fence = null
        if (fence == null && bare.isEmpty()) safe = at
    }
    out += text.substring(start)
    return out
}

private val HEADING = Regex("^ {0,3}(#{1,6})\\s+(.*)$")
private val RULE = Regex("^ {0,3}(?:(?:\\*\\s*){3,}|(?:-\\s*){3,}|(?:_\\s*){3,})$")
private val FENCE = Regex("^( {0,3})(`{3,}|~{3,})\\s*([^\\s`]*).*$")
private val BULLET = Regex("^(\\s{0,3})([-*+]|\\d{1,9}[.)])(\\s+)(.*)$")
private val DIVIDER = Regex("^\\s*\\|?\\s*:?-+:?\\s*(?:\\|\\s*:?-+:?\\s*)*\\|?\\s*$")
private val TASK = Regex("^\\[([ xX])]\\s+(.*)$")

fun blocks(text: String): List<Block> = ArrayList<Block>().also { read(text.replace("\t", "    ").split('\n'), 0, 0, it) }

private fun table(lines: List<String>, at: Int) =
    '|' in lines[at] && at + 1 < lines.size && '-' in lines[at + 1] && '|' in lines[at + 1] && DIVIDER.matches(lines[at + 1]) &&
        cells(lines[at]).isNotEmpty()

private fun titled(text: String): String {
    val whole = text.trimEnd()
    val bare = whole.trimEnd('#')
    return if (bare.isEmpty() || bare.last().isWhitespace()) bare.trimEnd() else whole
}

private fun starts(lines: List<String>, at: Int): Boolean {
    val line = lines[at]
    return line.isBlank() || HEADING.matches(line) || RULE.matches(line) || FENCE.matches(line) || line.trimStart().startsWith(">") ||
        BULLET.matchEntire(line)?.let { it.groupValues[4].isNotBlank() } == true || table(lines, at)
}

private fun cells(line: String): List<String> {
    val out = ArrayList<String>()
    val cell = StringBuilder()
    var code = false
    val bare = line.trim().removePrefix("|")
    var at = 0
    while (at < bare.length) {
        val c = bare[at]
        when {
            c == '\\' && bare.getOrNull(at + 1) == '|' -> { cell.append('|'); at++ }
            c == '`' -> { code = !code; cell.append(c) }
            c == '|' && !code -> { out += cell.toString().trim(); cell.clear() }
            else -> cell.append(c)
        }
        at++
    }
    if (cell.isNotBlank()) out += cell.toString().trim()
    return out
}

private fun read(lines: List<String>, indent: Int, quote: Int, out: MutableList<Block>) {
    var at = 0
    while (at < lines.size) {
        val line = lines[at]
        if (line.isBlank()) {
            at++
            continue
        }
        val fence = FENCE.matchEntire(line)
        if (fence != null) {
            val (pad, mark, language) = fence.destructured
            val body = ArrayList<String>()
            at++
            while (at < lines.size) {
                val bare = lines[at].trim()
                if (bare.startsWith(mark) && bare.all { it == mark[0] }) break
                body += lines[at].let { if (it.take(pad.length).isBlank()) it.drop(pad.length) else it }
                at++
            }
            at++
            out += Block.Code(body.joinToString("\n").trimEnd(), language.lowercase(), indent, quote)
            continue
        }
        val heading = HEADING.matchEntire(line)
        if (heading != null) {
            out += Block.Para(inline(titled(heading.groupValues[2])), heading.groupValues[1].length, null, indent, quote)
            at++
            continue
        }
        if (RULE.matches(line)) {
            out += Block.Rule(indent, quote)
            at++
            continue
        }
        if (line.trimStart().startsWith(">")) {
            val body = ArrayList<String>()
            while (at < lines.size && (lines[at].trimStart().startsWith(">") || !starts(lines, at))) {
                body += lines[at].trimStart().removePrefix(">").removePrefix(" ")
                at++
            }
            read(body, indent, quote + 1, out)
            continue
        }
        val bullet = BULLET.matchEntire(line)
        if (bullet != null) {
            val (pad, mark, space, rest) = bullet.destructured
            val deep = pad.length + mark.length + if (space.length > 4) 1 else space.length
            val task = TASK.matchEntire(rest)
            val body = arrayListOf(task?.groupValues?.get(2) ?: rest)
            at++
            while (at < lines.size) {
                val next = lines[at]
                val inside = next.takeWhile { it == ' ' }.length >= deep
                when {
                    next.isBlank() -> {
                        val more = (at + 1 until lines.size).firstOrNull { lines[it].isNotBlank() } ?: break
                        if (lines[more].takeWhile { it == ' ' }.length < deep) break
                        body += ""
                    }
                    inside -> body += next.drop(deep)
                    lines[at - 1].isBlank() || starts(lines, at) -> break
                    else -> body += next.trimStart()
                }
                at++
            }
            val inner = ArrayList<Block>()
            read(body, indent + 1, quote, inner)
            val sign = when {
                task != null -> if (task.groupValues[1] == " ") "☐" else "☑"
                mark[0].isDigit() -> mark.dropLast(1) + "."
                else -> "•"
            }
            val first = inner.firstOrNull()
            if (first is Block.Para && first.marker == null && first.indent == indent + 1) inner[0] = first.copy(marker = sign)
            else inner.add(0, Block.Para(Inline("", emptyList()), 0, sign, indent + 1, quote))
            out += inner
            continue
        }
        if (table(lines, at)) {
            val head = cells(line)
            val ends = cells(lines[at + 1]).map { if (it.endsWith(":")) if (it.startsWith(":")) 1 else 2 else 0 }
            val rows = arrayListOf(head.map(::inline))
            at += 2
            while (at < lines.size && '|' in lines[at] && lines[at].isNotBlank()) {
                val row = cells(lines[at])
                rows += head.indices.map { inline(row.getOrElse(it) { "" }) }
                at++
            }
            out += Block.Table(rows, head.indices.map { ends.getOrElse(it) { 0 } }, indent, quote)
            continue
        }
        if (line.startsWith("    ")) {
            val body = ArrayList<String>()
            while (at < lines.size && (lines[at].isBlank() || lines[at].startsWith("    "))) body += lines[at++].drop(4)
            out += Block.Code(body.joinToString("\n").trimEnd(), "", indent, quote)
            continue
        }
        val body = StringBuilder()
        do {
            val hard = lines[at].endsWith("  ") || lines[at].endsWith("\\")
            body.append(lines[at].trim().let { if (it.endsWith("\\")) it.dropLast(1) else it }).append(if (hard) '\n' else ' ')
            at++
        } while (at < lines.size && !starts(lines, at))
        out += Block.Para(inline(body.toString().trimEnd()), 0, null, indent, quote)
    }
}

private val ENTITIES = mapOf("&amp;" to "&", "&lt;" to "<", "&gt;" to ">", "&quot;" to "\"", "&nbsp;" to "\u00a0", "&#39;" to "'")
private const val MARKS = "\\`*_{}[]()#+-.!|~<>\"'$%&,/:;=?@^"

fun inline(source: String): Inline {
    val out = StringBuilder()
    val spans = ArrayList<Span>()
    Words(source, out, spans).read(0, source.length)
    return Inline(out.toString(), spans)
}

private class Words(val s: String, val out: StringBuilder, val spans: MutableList<Span>) {
    fun marked(mark: Mark, from: Int, to: Int, url: String? = null) {
        val start = out.length
        read(from, to, mark == Mark.Link)
        if (out.length > start) spans += Span(start, out.length, mark, url)
    }

    fun run(at: Int, end: Int): Int {
        var n = at
        while (n < end && s[n] == s[at]) n++
        return n - at
    }

    fun code(at: Int, end: Int): Int {
        val size = run(at, end)
        var n = at + size
        while (n < end) {
            if (s[n] != '`') n++ else {
                val more = run(n, end)
                if (more == size) return n
                n += more
            }
        }
        return -1
    }

    fun close(from: Int, end: Int, c: Char, size: Int): Int {
        var n = from
        while (n < end) {
            when (s[n]) {
                '\\' -> n += 2
                '`' -> n = code(n, end).let { if (it < 0) n + run(n, end) else it + run(it, end) }
                c -> {
                    val more = run(n, end)
                    val fits = more == size || more > size && size != 1 || more == 3
                    val solid = n > from && !s[n - 1].isWhitespace()
                    val apart = c != '_' || n + more >= s.length || !s[n + more].isLetterOrDigit()
                    if (fits && solid && apart) return n + more - size
                    n += more
                }
                else -> n++
            }
        }
        return -1
    }

    fun bracket(at: Int, end: Int, open: Char, close: Char): Int {
        var deep = 0
        var n = at
        while (n < end) {
            when (s[n]) {
                '\\' -> n++
                open -> deep++
                close -> if (--deep == 0) return n
            }
            n++
        }
        return -1
    }

    fun read(from: Int, end: Int, linked: Boolean = false) {
        var at = from
        while (at < end) {
            val c = s[at]
            when {
                c == '\\' && at + 1 < end && s[at + 1] in MARKS -> { out.append(s[at + 1]); at += 2; continue }
                c == '`' -> {
                    val stop = code(at, end)
                    val size = run(at, end)
                    if (stop > 0) {
                        val start = out.length
                        val inner = s.substring(at + size, stop)
                        out.append(if (inner.length > 2 && inner.startsWith(" ") && inner.endsWith(" ")) inner.trim() else inner)
                        spans += Span(start, out.length, Mark.Code)
                        at = stop + size
                    } else {
                        out.append(s, at, at + size)
                        at += size
                    }
                    continue
                }
                c == '[' || c == '!' && at + 1 < end && s[at + 1] == '[' -> {
                    val start = if (c == '!') at + 1 else at
                    val stop = bracket(start, end, '[', ']')
                    if (stop > 0 && stop + 1 < end && s[stop + 1] == '(') {
                        val last = bracket(stop + 1, end, '(', ')')
                        if (last > 0) {
                            val url = s.substring(stop + 2, last).trim().removePrefix("<").substringBefore('>').substringBefore(" \"")
                            marked(Mark.Link, start + 1, stop, url)
                            at = last + 1
                            continue
                        }
                    }
                }
                c == '<' -> {
                    val stop = s.indexOf('>', at)
                    if (stop in at + 1 until end) {
                        val inner = s.substring(at + 1, stop)
                        if (inner.lowercase().replace(" ", "").trimEnd('/') == "br") {
                            out.append('\n')
                            at = stop + 1
                            continue
                        }
                        if (web(inner) && ' ' !in inner) {
                            spans += Span(out.length, out.length + inner.length, Mark.Link, inner)
                            out.append(inner)
                            at = stop + 1
                            continue
                        }
                    }
                }
                c == '&' -> {
                    val known = ENTITIES.entries.find { s.startsWith(it.key, at) }
                    if (known != null) {
                        out.append(known.value)
                        at += known.key.length
                        continue
                    }
                }
                c == '*' || c == '_' || c == '~' -> {
                    val size = run(at, end)
                    val opens = at + size < end && !s[at + size].isWhitespace() && (c != '_' || at == 0 || !s[at - 1].isLetterOrDigit())
                    val use = if (c == '~') 2 else minOf(size, 2)
                    val stop = if (opens && (c != '~' || size == 2) && size <= 3) close(at + size, end, c, if (size == 3) 3 else use) else -1
                    if (stop > 0) {
                        if (size == 3) {
                            val start = out.length
                            marked(Mark.Bold, at + 3, stop)
                            spans += Span(start, out.length, Mark.Italic)
                        } else marked(if (c == '~') Mark.Strike else if (use == 2) Mark.Bold else Mark.Italic, at + size, stop)
                        at = stop + if (size == 3) 3 else use
                    } else {
                        out.append(s, at, at + size)
                        at += size
                    }
                    continue
                }
                c == 'h' && !linked && web(s, at) && (at == 0 || !s[at - 1].isLetterOrDigit()) -> {
                    var stop = at
                    while (stop < end && !s[stop].isWhitespace() && s[stop] !in "<>\"`|") stop++
                    while (s[stop - 1] in ".,;:!?'*_" || s[stop - 1] == ')' && s.substring(at, stop).let { url -> url.count { it == ')' } > url.count { it == '(' } }) stop--
                    val url = s.substring(at, stop)
                    spans += Span(out.length, out.length + url.length, Mark.Link, url)
                    out.append(url)
                    at = stop
                    continue
                }
            }
            out.append(c)
            at++
        }
    }
}

fun web(url: String, at: Int = 0) = url.startsWith("http://", at) || url.startsWith("https://", at) || at == 0 && url.startsWith("mailto:")
