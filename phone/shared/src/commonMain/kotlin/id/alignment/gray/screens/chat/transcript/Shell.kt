package id.alignment.gray.screens.chat.transcript

enum class Verb(val past: String, val now: String) {
    View("Viewed", "Viewing"),
    List("Listed", "Listing"),
    Search("Searched for", "Searching for"),
    Edit("Edited", "Editing"),
    Write("Wrote", "Writing"),
    Wait("Waited", "Waiting"),
}

typealias Deed = Pair<Verb, List<String>>

private class Part(val piped: Boolean = false) {
    val words = ArrayList<String>()
    var writes: String? = null
}

private val IGNORED = setOf("cd", "echo", "printf", "true", "pwd", "wc", "stat", "file", "date")
private val FILTERS = setOf("head", "tail", "sed", "grep", "rg", "awk", "sort", "uniq", "wc", "cut", "tr", "cat", "nl", "jq")
private val ACTS = setOf("-exec", "-execdir", "-delete", "-ok", "-x", "-X")

private class Unknown : Exception()

private fun unknown(): Nothing = throw Unknown()

private class Reader(val text: String) {
    var at = 0
    val peek get() = text.getOrNull(at)

    fun next() = text.getOrNull(at)?.also { at++ }

    fun take(c: Char) = (peek == c).also { if (it) at++ }

    fun quoted(end: Char): String {
        val out = StringBuilder()
        while (true) {
            val c = next() ?: unknown()
            when {
                c == end -> return out.toString()
                end != '"' -> out.append(c)
                c == '`' || c == '$' && peek == '(' -> unknown()
                c == '\\' -> {
                    val more = next() ?: unknown()
                    if (more !in "\"\\$`\n") out.append('\\')
                    out.append(more)
                }
                else -> out.append(c)
            }
        }
    }

    fun target(): String {
        while (peek == ' ') at++
        val out = StringBuilder()
        while (true) {
            val c = peek ?: break
            when {
                c == '\'' || c == '"' -> { at++; out.append(quoted(c)) }
                c in "`()<>" -> unknown()
                c in " \t\n;|" || c == '&' && out.isNotEmpty() -> break
                else -> { at++; out.append(c) }
            }
        }
        return out.toString().ifEmpty { unknown() }
    }

    fun skip(end: String) {
        while (true) {
            val stop = text.indexOf('\n', at)
            val line = text.substring(at, if (stop < 0) text.length else stop)
            at = if (stop < 0) text.length else stop + 1
            if (stop < 0 || line.trimStart('\t') == end) return
        }
    }
}

private fun parts(command: String): List<Part> {
    val out = ArrayList<Part>()
    var part = Part()
    var word: StringBuilder? = null
    val bodies = ArrayList<String>()
    val from = Reader(command)
    fun into() = word ?: StringBuilder().also { word = it }
    fun put() {
        word?.let { part.words += it.toString() }
        word = null
    }
    while (true) {
        val c = from.next() ?: break
        when {
            c == '\'' || c == '"' -> from.quoted(c).let { into().append(it) }
            c == '\\' -> (from.next() ?: unknown()).let { if (it != '\n') into().append(it) }
            c == '#' && word == null -> while (from.peek.let { it != null && it != '\n' }) from.next()
            c in "`()" || c == '$' && from.peek == '(' -> unknown()
            c == '>' -> {
                val mark = word?.toString()
                if (mark == "1" || mark == "2") word = null else put()
                from.take('>')
                val to = from.target()
                when {
                    to == "/dev/null" || to == "&1" || to == "&2" -> Unit
                    mark == "2" -> unknown()
                    else -> part.writes = to
                }
            }
            c == '<' -> {
                if (!from.take('<') || from.peek == '<') unknown()
                from.take('-')
                put()
                bodies += from.target()
            }
            c == ' ' || c == '\t' -> put()
            c in "\n;&|" -> {
                val twice = c != '\n' && from.take(c)
                if (c == '&' && !twice) unknown()
                put()
                out += part
                part = Part(c == '|' && !twice)
                if (c == '\n') {
                    bodies.forEach(from::skip)
                    bodies.clear()
                }
            }
            else -> into().append(c)
        }
    }
    put()
    out += part
    return out
}

private fun plain(words: List<String>, vararg valued: String): List<String> {
    var skip = false
    return words.filter {
        when {
            skip -> { skip = false; false }
            it.startsWith('-') && it.length > 1 -> { skip = it in valued; false }
            else -> true
        }
    }
}

private fun range(script: String): String? {
    if (!script.endsWith('p') || ',' !in script) return null
    val from = script.dropLast(1).substringBefore(',')
    val to = script.dropLast(1).substringAfter(',')
    fun number(s: String) = s.isNotEmpty() && s.all { it in '0'..'9' }
    return when {
        !number(from) -> null
        to == "$" -> "from line $from"
        number(to) -> "$from–$to"
        else -> null
    }
}

fun base(path: String) = path.trimEnd('/').substringAfterLast('/')

private fun span(time: String): String {
    val s = time.toLongOrNull() ?: return time
    return when {
        s >= 60 && s % 60 == 0L -> "${s / 60}m"
        s >= 60 -> "${s / 60}m ${s % 60}s"
        else -> "${s}s"
    }
}

fun gist(line: String): String {
    var rest = line
    while (true) {
        val at = rest.indexOfFirst { it == ';' || it == '&' }
        if (at < 0) return rest
        val first = rest.take(at)
        val after = rest.drop(at + 1).trimStart('&').trimStart()
        val lead = first.trim().substringBefore(' ')
        if (after.isEmpty() || first.any { it in "'\"`(|><" } || lead !in setOf("sleep", "cd", "export")) return rest
        rest = after
    }
}

private fun deed(part: Part): Deed? {
    val at = part.words.indexOfFirst { word -> '=' !in word || !word.substringBefore('=').all { it.isLetterOrDigit() || it == '_' } }
    if (at < 0) return null
    val program = part.words[at]
    val words = part.words.drop(at + 1)
    part.writes?.let { to ->
        if (part.piped || program !in setOf("cat", "echo", "printf")) unknown()
        return Verb.Write to listOf(base(to))
    }
    val changes = program == "sed" && words.any { it.startsWith("--in-place") || it.startsWith("-i") || it == "-Ei" }
    if (part.piped) return if (program in FILTERS && !changes) null else unknown()
    fun some(verb: Verb, what: List<String>): Deed = if (what.isEmpty()) unknown() else verb to what
    return when (program) {
        in IGNORED -> null
        "sleep" -> some(Verb.Wait, words.map(::span))
        "cat", "nl", "bat", "head", "tail" -> some(Verb.View, plain(words, "-n", "-c").map(::base))
        "sed" -> {
            val files = plain(words, "-e")
            val given = "-e" in words
            val script = if (given) null else files.firstOrNull()
            val names = (if (given) files else files.drop(1)).map(::base)
            when {
                changes -> some(Verb.Edit, names)
                "-n" !in words -> unknown()
                else -> {
                    val lines = script?.let(::range)
                    some(Verb.View, if (names.size == 1 && lines != null) listOf("${names[0]} $lines") else names)
                }
            }
        }
        "ls", "tree" -> some(Verb.List, plain(words, "-L", "-I").map(::base).ifEmpty { listOf("files") })
        "find", "fd" -> {
            if (words.any { it in ACTS }) unknown()
            val flag = words.dropLast(1).indexOfFirst { it == "-name" || it == "-iname" || it == "-path" }
            when {
                flag >= 0 -> some(Verb.Search, listOf(words[flag + 1]))
                program == "fd" -> some(Verb.Search, plain(words, "-e", "-t").take(1))
                else -> some(Verb.List, listOf(words.firstOrNull()?.takeIf { !it.startsWith('-') }?.let(::base) ?: "files"))
            }
        }
        "rg", "grep", "egrep", "fgrep" -> {
            if ("--files" in words) return some(Verb.List, listOf("files"))
            val given = words.indexOfFirst { it == "-e" || it == "--regexp" }
            val pattern = when {
                given >= 0 -> words.getOrNull(given + 1)
                else -> plain(words, "-A", "-B", "-C", "-m", "-g", "-t", "--glob", "--type").firstOrNull()
            } ?: unknown()
            some(Verb.Search, listOf(if (pattern.length > 48) "${pattern.take(48)}…" else pattern))
        }
        else -> unknown()
    }
}

fun deeds(command: String): List<Deed>? {
    val out = LinkedHashMap<Verb, LinkedHashSet<String>>()
    try {
        for (part in parts(command)) {
            val (verb, what) = deed(part) ?: continue
            out.getOrPut(verb) { LinkedHashSet() } += what
        }
    } catch (_: Unknown) {
        return null
    }
    if (out.keys.any { it != Verb.Wait }) out.remove(Verb.Wait)
    return out.map { (verb, what) -> verb to what.toList() }.ifEmpty { null }
}

fun summary(deeds: List<Deed>, now: Boolean) = deeds.withIndex().joinToString("") { (n, deed) ->
    val (verb, what) = deed
    val lead = if (n > 0) ", ${(if (now) verb.now else verb.past).lowercase()} " else ""
    val more = if (what.size > 4) " and ${what.size - 4} more" else ""
    lead + what.take(4).joinToString(", ") + more
}

fun language(name: String) = when (name.substringBefore(' ').substringAfterLast('.', "")) {
    "rs" -> "rust"
    "py" -> "python"
    "ts" -> "typescript"
    "tsx" -> "tsx"
    "js", "jsx", "mjs" -> "javascript"
    "kt", "kts" -> "kotlin"
    "json" -> "json"
    "toml" -> "toml"
    "yml", "yaml" -> "yaml"
    "sh", "bash", "zsh" -> "bash"
    "html" -> "html"
    "css" -> "css"
    "go" -> "go"
    "c", "h" -> "c"
    "cpp", "cc", "hpp" -> "cpp"
    else -> ""
}
