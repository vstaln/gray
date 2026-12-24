package id.alignment.gray.screens.chat.transcript

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import id.alignment.gray.ui.Shade

private class Speech(words: String, val line: List<String>, val block: Pair<String, String>? = null, val quotes: String = "\"'", val calls: Boolean = true) {
    val words = words.split(' ').toHashSet()
}

private val C = Speech(
    "auto break case catch char class const constexpr continue default delete do double else enum extern false final float for friend goto if include inline int long namespace new noexcept nullptr operator override private protected public register return short signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual void volatile while NULL define ifdef ifndef endif pragma",
    listOf("//"), "/*" to "*/",
)
private val JS = Speech(
    "abstract any as async await boolean break case catch class const continue debugger declare default delete do else enum export extends false finally for from function get if implements import in instanceof interface keyof let namespace never new null number of private protected public readonly return satisfies set static string super switch this throw true try type typeof undefined unknown var void while with yield",
    listOf("//"), "/*" to "*/", "\"'`",
)
private val KOTLIN = Speech(
    "abstract actual as break by case catch class companion const constructor continue data default do else enum expect extends extension false final finally for fun func get guard if implements import in init inline inner instanceof interface internal is lateinit let native new null nil object open operator out override package private protected public reified return sealed self set static struct super suspend switch synchronized this throw throws transient true try typealias val value var vararg void volatile when where while int long boolean double float char byte short",
    listOf("//"), "/*" to "*/",
)
private val RUST = Speech(
    "as async await box break const continue crate dyn else enum extern false fn for if impl in let loop macro_rules match mod move mut pub ref return self Self static struct super trait true type union unsafe use where while bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize",
    listOf("//"), "/*" to "*/", "\"",
)
private val GO = Speech(
    "any bool break byte case chan const continue default defer else error fallthrough false float32 float64 for func go goto if import int int32 int64 interface iota map nil package range return rune select string struct switch true type uint uint64 var",
    listOf("//"), "/*" to "*/", "\"'`",
)
private val PYTHON = Speech(
    "False None True and as assert async await break case class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return self try while with yield",
    listOf("#"),
)
private val RUBY = Speech(
    "alias and begin break case class def defined do else elsif end ensure false for if in module next nil not or redo rescue retry return self super then true undef unless until when while yield require local function nil repeat",
    listOf("#"),
)
private val SHELL = Speech(
    "case do done elif else esac export fi for function if in local return select set shift source then trap unset until while exit cd echo sudo",
    listOf("#"), quotes = "\"'", calls = false,
)
private val SQL = Speech(
    "select from where insert into values update set delete create table index view drop alter add primary key foreign references not null default unique and or in is like between join left right inner outer on group by order having limit offset union all distinct as case when then else end exists begin commit rollback with returning true false integer text boolean",
    listOf("--"), "/*" to "*/",
)
private val DATA = Speech("true false null yes no on off", listOf("#"), calls = false)
private val JSON = Speech("true false null", listOf("//"), quotes = "\"", calls = false)
private val CSS = Speech("important from to auto none inherit initial unset", emptyList(), "/*" to "*/")
private val HTML = Speech("", emptyList(), "<!--" to "-->", calls = false)

private fun speech(language: String?) = when (language?.lowercase()) {
    "c", "h", "cpp", "c++", "cc", "hpp", "objc", "cuda" -> C
    "js", "jsx", "javascript", "mjs", "ts", "tsx", "typescript", "json5" -> JS
    "kt", "kts", "kotlin", "java", "swift", "scala", "dart", "groovy", "gradle", "cs", "csharp", "c#", "php", "zig" -> KOTLIN
    "rs", "rust" -> RUST
    "go", "golang" -> GO
    "py", "python", "python3" -> PYTHON
    "rb", "ruby", "lua", "elixir", "ex" -> RUBY
    "sh", "bash", "zsh", "shell", "fish", "console", "dockerfile", "docker", "makefile", "make", "powershell", "ps1" -> SHELL
    "sql", "sqlite", "postgresql", "mysql" -> SQL
    "toml", "yaml", "yml", "ini", "env", "conf", "properties" -> DATA
    "json", "jsonc" -> JSON
    "css", "scss", "less" -> CSS
    "html", "xml", "svg", "vue", "svelte" -> HTML
    else -> null
}

fun highlight(code: String, language: String?, shade: Shade): AnnotatedString {
    val low = language?.lowercase()
    if (low == "diff" || low == "patch") return patch(code, shade)
    val speech = speech(low) ?: return AnnotatedString(code)
    return buildAnnotatedString {
        append(code)
        fun paint(from: Int, to: Int, color: Color) = addStyle(SpanStyle(color), from, to)
        val end = code.length
        var at = 0
        while (at < end) {
            val c = code[at]
            val line = speech.line.any { code.startsWith(it, at) } && (at == 0 || speech.line[0] != "#" || code[at - 1].isWhitespace())
            val block = speech.block?.takeIf { code.startsWith(it.first, at) }
            when {
                line || block != null -> {
                    val stop = if (block == null) code.indexOf('\n', at) else code.indexOf(block.second, at + block.first.length).let { if (it < 0) it else it + block.second.length }
                    val to = if (stop < 0) end else stop
                    paint(at, to, shade.mute)
                    at = to
                }
                c in speech.quotes -> {
                    val triple = code.startsWith("$c$c$c", at)
                    var to = at + if (triple) 3 else 1
                    while (to < end) {
                        if (code[to] == '\\') to += 2
                        else if (triple && code.startsWith("$c$c$c", to)) { to += 3; break }
                        else if (!triple && code[to] == c) { to++; break }
                        else if (!triple && code[to] == '\n' && c != '`') break
                        else to++
                    }
                    to = minOf(to, end)
                    val next = (to until end).firstOrNull { code[it] != ' ' }?.let { code[it] }
                    paint(at, to, if (next == ':' && (speech === JSON || speech === DATA)) shade.key else shade.str)
                    at = to
                }
                speech === HTML && c == '<' -> {
                    var to = at + 1
                    while (to < end && (code[to].isLetterOrDigit() || code[to] in "/-:!")) to++
                    paint(at, to, shade.key)
                    at = to
                }
                c.isDigit() && (at == 0 || !code[at - 1].isLetterOrDigit() && code[at - 1] != '_') -> {
                    var to = at + 1
                    while (to < end && (code[to].isLetterOrDigit() || code[to] == '.' || code[to] == '_')) to++
                    paint(at, to, shade.num)
                    at = to
                }
                c.isLetter() || c == '_' || c == '$' || c == '@' -> {
                    var to = at + 1
                    while (to < end && (code[to].isLetterOrDigit() || code[to] == '_' || code[to] == '-' && (speech === DATA || speech === CSS))) to++
                    val word = code.substring(at, to)
                    val next = code.getOrNull(to)
                    when {
                        speech === DATA && (next == ':' || next == '=' || code.startsWith(" =", to)) -> paint(at, to, shade.key)
                        speech === CSS && next == ':' || speech === HTML && next == '=' -> paint(at, to, shade.func)
                        (if (speech === SQL) word.lowercase() else word) in speech.words -> paint(at, to, shade.key)
                        c == '$' && speech === SHELL -> paint(at, to, shade.num)
                        speech.calls && (next == '(' || next == '!' && speech === RUST) -> paint(at, to, shade.func)
                        speech.calls && speech !== SQL && c.isUpperCase() -> paint(at, to, shade.kind)
                    }
                    at = to
                }
                else -> at++
            }
        }
    }
}

private fun patch(code: String, shade: Shade) = buildAnnotatedString {
    append(code)
    var at = 0
    for (line in code.lineSequence()) {
        val color = when {
            line.startsWith("+++") || line.startsWith("---") || line.startsWith("diff ") || line.startsWith("index ") -> shade.mute
            line.startsWith("@@") -> shade.func
            line.startsWith("+") -> shade.add
            line.startsWith("-") -> shade.del
            else -> null
        }
        if (color != null) addStyle(SpanStyle(color), at, at + line.length)
        at += line.length + 1
    }
}
