package id.alignment.gray.screens.work

import androidx.compose.runtime.Immutable
import id.alignment.gray.screens.name
import id.alignment.gray.ui.type
import id.alignment.gray.wire.text
import kotlinx.coroutines.flow.first
import kotlinx.serialization.json.add
import kotlinx.serialization.json.put

const val BOLD = 1
const val DIM = 2
const val ITALIC = 4
const val UNDER = 8
const val INVERSE = 16
const val HIDDEN = 32
const val STRIKE = 64
const val WIDE = 128
const val SPACER = 256

const val INDEXED = 1 shl 24
const val EXACT = 2 shl 24

private const val HISTORY = 10_000
private const val BREAKS = ",│`|:\"' ()[]{}<>\t"
private const val DRAWN = "◆▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·"

class Shot(line: Line) {
    val cols = line.cols
    val chars = line.chars.copyOf()
    val fore = line.fore.copyOf()
    val back = line.back.copyOf()
    val flags = line.flags.copyOf()
    val marks = line.marks?.toMap()
}

@Immutable
class Frame(
    val rows: List<Shot>, val cols: Int, val x: Int, val y: Int, val shape: Int, val shown: Boolean, val keys: Boolean,
    val flipped: Boolean, val offset: Int, val inside: Boolean, val clicks: Boolean, val first: Long, val start: Spot?, val end: Spot?,
)

class Line(val cols: Int) {
    val chars = IntArray(cols)
    val fore = IntArray(cols)
    val back = IntArray(cols)
    val flags = IntArray(cols)
    var marks: HashMap<Int, String>? = null
    var wrapped = false
    private var shot: Shot? = null

    fun shot() = shot ?: Shot(this).also { shot = it }

    val used: Int
        get() {
            var end = cols
            while (end > 0 && empty(end - 1)) end--
            return end
        }

    private fun empty(x: Int) = (chars[x] == 0 || chars[x] == 32) && back[x] == 0 && flags[x] and (UNDER or INVERSE or SPACER) == 0

    fun put(x: Int, char: Int, fore: Int, back: Int, flags: Int) {
        chars[x] = char
        this.fore[x] = fore
        this.back[x] = back
        this.flags[x] = flags
        marks?.remove(x)
        shot = null
    }

    fun copy(x: Int, from: Line, at: Int) {
        put(x, from.chars[at], from.fore[at], from.back[at], from.flags[at])
        from.marks?.get(at)?.let { mark(x, it) }
    }

    fun mark(x: Int, more: String) {
        val held = marks ?: HashMap<Int, String>().also { marks = it }
        held[x] = held[x].orEmpty() + more
        shot = null
    }

    fun wipe(from: Int, to: Int, back: Int) {
        for (x in from until to) put(x, 0, 0, back, 0)
    }

    fun shift(from: Int, by: Int, back: Int) {
        if (by > 0) for (x in cols - 1 downTo from + by) copy(x, this, x - by)
        else for (x in from until cols + by) copy(x, this, x - by)
        if (by > 0) wipe(from, minOf(cols, from + by), back) else wipe(maxOf(from, cols + by), cols, back)
    }

    fun sized(to: Int): Line {
        if (to == cols) return this
        val made = Line(to)
        for (x in 0 until minOf(to, cols)) made.copy(x, this, x)
        return made
    }

    fun text(from: Int, to: Int): String {
        val out = StringBuilder()
        for (x in from until minOf(to, cols)) {
            if (flags[x] and SPACER != 0) continue
            out.point(if (chars[x] == 0) 32 else chars[x])
            marks?.get(x)?.let(out::append)
        }
        return out.toString()
    }
}

private class Cursor(
    val x: Int = 0, val y: Int = 0, val fore: Int = 0, val back: Int = 0, val flags: Int = 0,
    val origin: Boolean = false, val drawn: Boolean = false,
)

class Spot(val line: Long, val col: Int) : Comparable<Spot> {
    override fun compareTo(other: Spot) = compareValuesBy(this, other, { it.line }, { it.col })
}

private val WIDES = intArrayOf(
    0x1100, 0x115f, 0x231a, 0x231b, 0x2329, 0x232a, 0x23e9, 0x23ec, 0x23f0, 0x23f0, 0x23f3, 0x23f3, 0x25fd, 0x25fe,
    0x2614, 0x2615, 0x2630, 0x2637, 0x2648, 0x2653, 0x267f, 0x267f, 0x268a, 0x268f, 0x2693, 0x2693, 0x26a1, 0x26a1,
    0x26aa, 0x26ab, 0x26bd, 0x26be, 0x26c4, 0x26c5, 0x26ce, 0x26ce, 0x26d4, 0x26d4, 0x26ea, 0x26ea, 0x26f2, 0x26f3,
    0x26f5, 0x26f5, 0x26fa, 0x26fa, 0x26fd, 0x26fd, 0x2705, 0x2705, 0x270a, 0x270b, 0x2728, 0x2728, 0x274c, 0x274c,
    0x274e, 0x274e, 0x2753, 0x2755, 0x2757, 0x2757, 0x2795, 0x2797, 0x27b0, 0x27b0, 0x27bf, 0x27bf, 0x2b1b, 0x2b1c,
    0x2b50, 0x2b50, 0x2b55, 0x2b55, 0x2e80, 0x303e, 0x3041, 0x3247, 0x3250, 0xa4c6, 0xa960, 0xa97c, 0xac00, 0xd7a3,
    0xf900, 0xfad9, 0xfe10, 0xfe6b, 0xff01, 0xff60, 0xffe0, 0xffe6, 0x16fe0, 0x1b2fb, 0x1d300, 0x1d376,
    0x1f004, 0x1f004, 0x1f0cf, 0x1f0cf, 0x1f18e, 0x1f18e, 0x1f191, 0x1f19a, 0x1f200, 0x1f320, 0x1f32d, 0x1f335,
    0x1f337, 0x1f37c, 0x1f37e, 0x1f393, 0x1f3a0, 0x1f3ca, 0x1f3cf, 0x1f3d3, 0x1f3e0, 0x1f3f0, 0x1f3f4, 0x1f3f4,
    0x1f3f8, 0x1f43e, 0x1f440, 0x1f440, 0x1f442, 0x1f4fc, 0x1f4ff, 0x1f53d, 0x1f54b, 0x1f54e, 0x1f550, 0x1f567,
    0x1f57a, 0x1f57a, 0x1f595, 0x1f596, 0x1f5a4, 0x1f5a4, 0x1f5fb, 0x1f64f, 0x1f680, 0x1f6c5, 0x1f6cc, 0x1f6cc,
    0x1f6d0, 0x1f6d2, 0x1f6d5, 0x1f6df, 0x1f6eb, 0x1f6ec, 0x1f6f4, 0x1f6fc, 0x1f7e0, 0x1f7f0, 0x1f90c, 0x1f93a,
    0x1f93c, 0x1f945, 0x1f947, 0x1f9ff, 0x1fa70, 0x1faf8, 0x20000, 0x323af,
)

fun StringBuilder.point(c: Int) {
    if (c < 0x10000) append(c.toChar())
    else append(((c - 0x10000 shr 10) + 0xd800).toChar()).append(((c - 0x10000 and 0x3ff) + 0xdc00).toChar())
}

fun wide(char: Int): Int {
    if (char < 0x300) return 1
    if (char in 0x1160..0x11ff || char in 0xe0000..0xe0fff) return 0
    if (char < 0x10000) when (char.toChar().category) {
        CharCategory.NON_SPACING_MARK, CharCategory.ENCLOSING_MARK, CharCategory.FORMAT -> return 0
        else -> Unit
    }
    var low = 0
    var high = WIDES.size / 2 - 1
    while (low <= high) {
        val mid = (low + high) / 2
        when {
            char < WIDES[mid * 2] -> high = mid - 1
            char > WIDES[mid * 2 + 1] -> low = mid + 1
            else -> return 2
        }
    }
    return 1
}

class Vt(cols: Int, rows: Int) {
    var cols = cols
        private set
    var rows = rows
        private set
    var x = 0
        private set
    var y = 0
        private set
    var shape = 0
        private set
    var shown = true
        private set
    var keys = false
        private set
    var pasted = false
        private set
    var held = false
        private set
    var flipped = false
        private set
    var offset = 0
        private set
    var start: Spot? = null
        private set
    var end: Spot? = null
        private set
    var ink = 0xebece8
    var page = 0x121213

    val inside get() = other != null
    val clicks get() = mouse != 0

    private val old = ArrayDeque<Line>()
    private var screen = blank(rows)
    private var other: Array<Line>? = null
    private var gone = 0L
    private var saved = Cursor()
    private var savedMain = Cursor()
    private var left = Cursor()
    private var fore = 0
    private var back = 0
    private var flags = 0
    private var top = 0
    private var bottom = rows - 1
    private var late = false
    private var wrap = true
    private var origin = false
    private var insert = false
    private var feeds = false
    private var mouse = 0
    private var exactMouse = false
    private var wheels = true
    private var sets = BooleanArray(2)
    private var set = 0
    private var last = 32
    private var stops = stops(cols)

    private var state = GROUND
    private val nums = IntArray(32)
    private val subs = BooleanArray(32)
    private var count = 0
    private var lead = 0
    private var mid = 0
    private val said = StringBuilder()
    private var left8 = 0
    private var code = 0
    private val reply = StringBuilder()

    private fun blank(rows: Int) = Array(rows) { Line(cols) }
    private fun stops(cols: Int) = BooleanArray(cols) { it % 8 == 0 }

    fun feed(bytes: ByteArray, from: Int = 0): String {
        for (at in from until bytes.size) decode(bytes[at].toInt() and 255)
        return reply.toString().also { reply.setLength(0) }
    }

    private fun decode(byte: Int) {
        if (left8 > 0) {
            if (byte and 0xc0 == 0x80) {
                code = code shl 6 or (byte and 0x3f)
                if (--left8 == 0) take(if (code in 0xd800..0xdfff || code > 0x10ffff) 0xfffd else code)
                return
            }
            left8 = 0
            take(0xfffd)
        }
        when {
            byte < 0x80 -> take(byte)
            byte in 0xc2..0xdf -> { left8 = 1; code = byte and 0x1f }
            byte in 0xe0..0xef -> { left8 = 2; code = byte and 0x0f }
            byte in 0xf0..0xf4 -> { left8 = 3; code = byte and 0x07 }
            else -> take(0xfffd)
        }
    }

    private fun take(c: Int) {
        when (state) {
            OSC -> when (c) {
                7 -> { told(); state = GROUND }
                27 -> state = OSC_END
                24, 26 -> state = GROUND
                else -> if (said.length < 4096) said.point(c)
            }
            OSC_END -> {
                told()
                state = GROUND
                if (c != '\\'.code) { state = ESCAPE; take(c) }
            }
            STRING -> when (c) {
                27 -> state = STRING_END
                24, 26 -> state = GROUND
            }
            STRING_END -> if (c == '\\'.code) state = GROUND else { state = ESCAPE; take(c) }
            else -> when {
                c == 27 -> { state = ESCAPE; mid = 0 }
                c == 24 || c == 26 -> state = GROUND
                c < 32 -> control(c)
                c == 127 -> Unit
                state == GROUND -> type(c)
                state == ESCAPE -> escape(c)
                else -> sequence(c)
            }
        }
    }

    private fun control(c: Int) {
        when (c) {
            8 -> { if (x > 0) x--; late = false }
            9 -> { x = tab(1); late = false }
            10, 11, 12 -> { down(); if (feeds) x = 0; late = false }
            13 -> { x = 0; late = false }
            14 -> set = 1
            15 -> set = 0
        }
    }

    private fun tab(by: Int): Int {
        var at = x
        repeat(if (by < 0) -by else by) {
            val way = if (by < 0) -1 else 1
            do at += way while (at in 1 until cols - 1 && !stops[at])
        }
        return at.coerceIn(0, cols - 1)
    }

    private fun type(typed: Int) {
        val c = if (sets[set] && typed in 0x60..0x7e) DRAWN[typed - 0x60].code else typed
        val size = wide(c)
        if (size == 0) {
            var at = if (late) x else x - 1
            if (at > 0 && screen[y].flags[at] and SPACER != 0) at--
            if (at >= 0 && (screen[y].marks?.get(at)?.length ?: 0) < 32) screen[y].mark(at, buildString { point(c) })
            return
        }
        if (wrap && (late || x + size > cols)) {
            screen[y].wrapped = true
            x = 0
            down()
        } else if (x + size > cols) x = cols - size
        late = false
        val line = screen[y]
        if (insert) line.shift(x, size, back)
        split(line, x)
        split(line, x + size)
        line.put(x, c, fore, back, flags or if (size == 2) WIDE else 0)
        if (size == 2) line.put(x + 1, 0, fore, back, SPACER)
        last = c
        if (x + size >= cols) { x = cols - 1; late = true } else x += size
    }

    private fun split(line: Line, at: Int) {
        if (at !in 1 until cols || line.flags[at] and SPACER == 0) return
        line.put(at - 1, 0, 0, line.back[at - 1], 0)
        line.put(at, 0, 0, line.back[at], 0)
    }

    private fun down() {
        if (y == bottom) up(1) else if (y < rows - 1) y++
    }

    private fun up(by: Int, from: Int = top) {
        repeat(minOf(by, bottom - from + 1)) {
            if (from == 0 && !inside) {
                old.addLast(screen[0])
                if (offset > 0) offset++
                if (old.size > HISTORY) {
                    old.removeFirst()
                    gone++
                    offset = minOf(offset, old.size)
                }
            }
            for (at in from until bottom) screen[at] = screen[at + 1]
            screen[bottom] = fresh()
        }
    }

    private fun push(by: Int, from: Int = top) {
        repeat(minOf(by, bottom - from + 1)) {
            for (at in bottom downTo from + 1) screen[at] = screen[at - 1]
            screen[from] = fresh()
        }
    }

    private fun fresh() = Line(cols).also { if (back != 0) it.back.fill(back) }

    private fun escape(c: Int) {
        if (c in 0x20..0x2f) {
            mid = c
            return
        }
        state = GROUND
        when (mid) {
            '('.code, ')'.code -> { sets[mid - '('.code] = c == '0'.code; return }
            '#'.code -> {
                if (c == '8'.code) screen.forEach { line -> for (at in 0 until cols) line.put(at, 'E'.code, 0, 0, 0) }
                return
            }
            0 -> Unit
            else -> return
        }
        when (c.toChar()) {
            '[' -> { state = CSI; count = 0; nums.fill(-1); subs.fill(false); lead = 0; mid = 0 }
            ']' -> { state = OSC; said.setLength(0) }
            'P', 'X', '^', '_' -> state = STRING
            '7' -> saved = keep()
            '8' -> restore(saved)
            'D' -> { down(); late = false }
            'E' -> { x = 0; down(); late = false }
            'M' -> { if (y == top) push(1) else if (y > 0) y--; late = false }
            'H' -> stops[x] = true
            'Z' -> reply.append("\u001b[?6c")
            'c' -> reset()
            '=' , '>' -> Unit
        }
    }

    private fun keep() = Cursor(x, y, fore, back, flags, origin, sets[0])

    private fun restore(to: Cursor) {
        x = to.x.coerceIn(0, cols - 1)
        y = to.y.coerceIn(0, rows - 1)
        fore = to.fore
        back = to.back
        flags = to.flags
        origin = to.origin
        sets[0] = to.drawn
        late = false
    }

    private fun reset() {
        if (inside) enter(false)
        soft()
        screen = blank(rows)
        old.clear()
        offset = 0
        start = null
        end = null
        x = 0
        y = 0
        mouse = 0
        exactMouse = false
        pasted = false
        flipped = false
        stops = stops(cols)
    }

    private fun soft() {
        fore = 0; back = 0; flags = 0
        top = 0; bottom = rows - 1
        late = false; wrap = true; origin = false; insert = false; feeds = false
        shown = true; keys = false; shape = 0; set = 0
        sets.fill(false)
        saved = Cursor()
    }

    private fun sequence(c: Int) {
        when (c) {
            in 0x30..0x39 -> {
                if (count == 0) count = 1
                if (count <= nums.size) nums[count - 1] = (maxOf(nums[count - 1], 0) * 10 + c - 48).coerceAtMost(99999)
            }
            ';'.code, ':'.code -> {
                count = maxOf(count, 1) + 1
                if (count <= nums.size) subs[count - 1] = c == ':'.code
            }
            in 0x3c..0x3f -> lead = c
            in 0x20..0x2f -> mid = c
            in 0x40..0x7e -> {
                state = GROUND
                count = minOf(count, nums.size)
                run(c.toChar())
            }
        }
    }

    private fun num(at: Int, usual: Int = 0) = if (at < count && nums[at] >= 0) nums[at] else usual
    private fun many(at: Int = 0) = maxOf(num(at, 1), 1)

    private fun run(c: Char) {
        if (lead == '?'.code) {
            when {
                mid == '$'.code && c == 'p' -> reply.append("\u001b[?${num(0)};${asked(num(0))}\$y")
                mid != 0 -> Unit
                c == 'h' || c == 'l' -> for (at in 0 until count) mode(num(at), c == 'h')
                c == 'J' -> erase(num(0))
                c == 'K' -> clear(num(0))
                c == 'n' && num(0) == 6 -> reply.append("\u001b[?${y + 1};${x + 1}R")
            }
            return
        }
        if (lead == '>'.code) {
            if (c == 'c') reply.append("\u001b[>0;1;1c")
            return
        }
        if (lead != 0) return
        if (mid != 0) {
            when {
                mid == ' '.code && c == 'q' -> shape = num(0)
                mid == '!'.code && c == 'p' -> soft()
            }
            return
        }
        when (c) {
            'A' -> move(x, maxOf(y - many(), if (y >= top) top else 0))
            'B', 'e' -> move(x, minOf(y + many(), if (y <= bottom) bottom else rows - 1))
            'C', 'a' -> move(x + many(), y)
            'D' -> move(x - many(), y)
            'E' -> move(0, minOf(y + many(), if (y <= bottom) bottom else rows - 1))
            'F' -> move(0, maxOf(y - many(), if (y >= top) top else 0))
            'G', '`' -> move(many() - 1, y)
            'H', 'f' -> go(many(1) - 1, many() - 1)
            'd' -> go(x, many() - 1)
            'I' -> move(tab(many()), y)
            'Z' -> move(tab(-many()), y)
            'J' -> erase(num(0))
            'K' -> clear(num(0))
            'L' -> if (y in top..bottom) { push(many(), y); x = 0; late = false }
            'M' -> if (y in top..bottom) { cut(many()); x = 0; late = false }
            'P' -> { split(screen[y], x); screen[y].shift(x, -minOf(many(), cols - x), back); late = false }
            '@' -> { split(screen[y], x); screen[y].shift(x, minOf(many(), cols - x), back); late = false }
            'X' -> { split(screen[y], x); screen[y].wipe(x, minOf(cols, x + many()), back); late = false }
            'S' -> up(many())
            'T' -> push(many())
            'b' -> repeat(minOf(many(), cols * rows)) { type(last) }
            'c' -> reply.append("\u001b[?6c")
            'n' -> when (num(0)) {
                5 -> reply.append("\u001b[0n")
                6 -> reply.append("\u001b[${(if (origin) y - top else y) + 1};${x + 1}R")
            }
            'r' -> {
                val from = many() - 1
                val to = minOf(num(1, rows).let { if (it == 0) rows else it }, rows) - 1
                if (from < to) {
                    top = from
                    bottom = to
                    go(0, 0)
                }
            }
            'g' -> when (num(0)) {
                0 -> stops[x] = false
                3 -> stops.fill(false)
            }
            'h', 'l' -> for (at in 0 until count) when (num(at)) {
                4 -> insert = c == 'h'
                20 -> feeds = c == 'h'
            }
            'm' -> style()
            's' -> saved = keep()
            'u' -> restore(saved)
            't' -> if (num(0) == 18) reply.append("\u001b[8;$rows;${cols}t")
        }
    }

    private fun cut(by: Int) {
        repeat(minOf(by, bottom - y + 1)) {
            for (at in y until bottom) screen[at] = screen[at + 1]
            screen[bottom] = fresh()
        }
    }

    private fun move(x: Int, y: Int) {
        this.x = x.coerceIn(0, cols - 1)
        this.y = y.coerceIn(0, rows - 1)
        late = false
    }

    private fun go(x: Int, y: Int) = if (origin) move(x, (y + top).coerceIn(top, bottom)) else move(x, y)

    private fun erase(how: Int) {
        when (how) {
            0 -> { clear(0); for (at in y + 1 until rows) screen[at] = fresh() }
            1 -> { clear(1); for (at in 0 until y) screen[at] = fresh() }
            2 -> for (at in 0 until rows) screen[at] = fresh()
            3 -> if (!inside) {
                gone += old.size
                old.clear()
                offset = 0
            }
        }
        late = false
    }

    private fun clear(how: Int) {
        val line = screen[y]
        when (how) {
            0 -> { split(line, x); line.wipe(x, cols, back); line.wrapped = false }
            1 -> { split(line, x + 1); line.wipe(0, x + 1, back) }
            2 -> { line.wipe(0, cols, back); line.wrapped = false }
        }
        late = false
    }

    private fun asked(mode: Int) = when (mode) {
        1 -> keys
        5 -> flipped
        6 -> origin
        7 -> wrap
        25 -> shown
        9, 1000, 1002, 1003 -> mouse == mode
        1006 -> exactMouse
        1007 -> wheels
        47, 1047, 1049 -> inside
        2004 -> pasted
        2026 -> held
        else -> null
    }.let { if (it == null) 0 else if (it) 1 else 2 }

    private fun mode(mode: Int, on: Boolean) {
        when (mode) {
            1 -> keys = on
            5 -> flipped = on
            6 -> { origin = on; go(0, 0) }
            7 -> wrap = on
            25 -> shown = on
            9, 1000, 1002, 1003 -> mouse = if (on) mode else 0
            1006 -> exactMouse = on
            1007 -> wheels = on
            47, 1047 -> enter(on)
            1048 -> if (on) saved = keep() else restore(saved)
            1049 -> {
                if (on && !inside) savedMain = keep()
                val was = inside
                enter(on)
                if (!on && was) restore(savedMain)
            }
            2004 -> pasted = on
            2026 -> held = on
        }
    }

    private fun enter(on: Boolean) {
        if (on == inside) return
        start = null
        end = null
        offset = 0
        if (on) {
            left = keep()
            other = screen
            screen = blank(rows)
        } else {
            screen = other!!
            other = null
        }
        top = 0
        bottom = rows - 1
        late = false
    }

    private fun style() {
        if (count == 0) count = 1
        var at = 0
        while (at < count) {
            val n = num(at)
            var next = at + 1
            while (next < count && subs[next]) next++
            when (n) {
                0 -> { fore = 0; back = 0; flags = 0 }
                1 -> flags = flags or BOLD
                2 -> flags = flags or DIM
                3 -> flags = flags or ITALIC
                4 -> flags = if (next > at + 1 && num(at + 1) == 0) flags and UNDER.inv() else flags or UNDER
                7 -> flags = flags or INVERSE
                8 -> flags = flags or HIDDEN
                9 -> flags = flags or STRIKE
                21 -> flags = flags or UNDER
                22 -> flags = flags and (BOLD or DIM).inv()
                23 -> flags = flags and ITALIC.inv()
                24 -> flags = flags and UNDER.inv()
                27 -> flags = flags and INVERSE.inv()
                28 -> flags = flags and HIDDEN.inv()
                29 -> flags = flags and STRIKE.inv()
                in 30..37 -> fore = INDEXED or n - 30
                39 -> fore = 0
                in 40..47 -> back = INDEXED or n - 40
                49 -> back = 0
                in 90..97 -> fore = INDEXED or n - 82
                in 100..107 -> back = INDEXED or n - 92
                38, 48, 58 -> {
                    val joined = next > at + 1
                    val kind = num(at + 1)
                    val from = if (joined) next - 3 else at + 2
                    val color = when (kind) {
                        5 -> INDEXED or (num(at + 2) and 255)
                        2 -> EXACT or (num(from) and 255 shl 16) or (num(from + 1) and 255 shl 8) or (num(from + 2) and 255)
                        else -> 0
                    }
                    if (n == 38) fore = color
                    if (n == 48) back = color
                    if (!joined) next = at + if (kind == 5) 3 else if (kind == 2) 5 else 2
                }
            }
            at = next
        }
    }

    private fun told() {
        val text = said.toString()
        fun color(n: Int, c: Int) {
            val part = { shift: Int -> (c shr shift and 255).toString(16).padStart(2, '0').repeat(2) }
            reply.append("\u001b]$n;rgb:${part(16)}/${part(8)}/${part(0)}\u001b\\")
        }
        when (text) {
            "10;?" -> color(10, ink)
            "11;?" -> color(11, page)
        }
    }

    fun resize(toCols: Int, toRows: Int) {
        if (toCols == cols && toRows == rows) return
        val main = other ?: screen
        val here = if (inside) left.x to left.y else x to y
        start = null
        end = null
        val across = toCols != cols
        val lines = ArrayList<Line>(old.size + rows)
        var (cx, cy) = here
        if (across) {
            lines += old
            lines += main
            val flowed = flow(lines, cx, cy + old.size, toCols)
            lines.clear()
            lines += flowed.first
            cx = flowed.second
            cy = flowed.third
            gone += old.size
            old.clear()
            while (lines.size > toRows && lines.lastIndex > cy && lines.last().used == 0) lines.removeAt(lines.lastIndex)
            while (lines.size > toRows) {
                old.addLast(lines.removeAt(0))
                cy--
            }
        } else {
            lines += main
            var under = 0
            while (lines.lastIndex - under > cy && lines[lines.lastIndex - under].used == 0) under++
            if (toRows < rows) {
                repeat(minOf(under, rows - toRows)) { lines.removeAt(lines.lastIndex) }
                while (lines.size > toRows) {
                    old.addLast(lines.removeAt(0))
                    cy--
                }
            } else if (under == 0) while (lines.size < toRows && old.isNotEmpty()) {
                lines.add(0, old.removeLast())
                cy++
            }
        }
        while (old.size > HISTORY) {
            old.removeFirst()
            gone++
        }
        cols = toCols
        rows = toRows
        while (lines.size < rows) lines += Line(cols)
        cy = cy.coerceIn(0, rows - 1)
        cx = cx.coerceIn(0, cols - 1)
        if (inside) {
            other = lines.toTypedArray()
            left = Cursor(cx, cy, left.fore, left.back, left.flags, left.origin, left.drawn)
            savedMain = Cursor(cx, cy, savedMain.fore, savedMain.back, savedMain.flags, savedMain.origin, savedMain.drawn)
            screen = Array(rows) { screen.getOrNull(it)?.sized(cols) ?: Line(cols) }
            x = x.coerceIn(0, cols - 1)
            y = y.coerceIn(0, rows - 1)
        } else {
            screen = lines.toTypedArray()
            x = cx
            y = cy
        }
        offset = minOf(offset, old.size)
        top = 0
        bottom = rows - 1
        late = false
        if (across) stops = stops(cols)
    }

    private fun flow(lines: List<Line>, cx: Int, cy: Int, to: Int): Triple<List<Line>, Int, Int> {
        val out = ArrayList<Line>(lines.size)
        var line = Line(to)
        var at = 0
        var nx = 0
        var ny = 0
        lines.forEachIndexed { i, from ->
            val size = if (from.wrapped) from.cols else maxOf(from.used, if (i == cy) cx else 0)
            for (x in 0 until size) {
                if (from.flags[x] and SPACER == 0 && at + (if (from.flags[x] and WIDE != 0) 2 else 1) > to) {
                    line.wrapped = true
                    out += line
                    line = Line(to)
                    at = 0
                }
                if (i == cy && x == cx) { nx = at; ny = out.size }
                if (at < to) line.copy(at++, from, x)
            }
            if (i == cy && cx >= size) { nx = at + cx - size; ny = out.size }
            if (!from.wrapped) {
                out += line
                line = Line(to)
                at = 0
            }
        }
        if (at > 0) out += line
        return Triple(out, nx, ny)
    }

    fun line(at: Int): Line? = when {
        at < 0 || at >= rows -> null
        at < offset -> old[old.size - offset + at]
        else -> screen[at - offset]
    }

    fun frame() = Frame(
        (0 until rows).map { line(it)!!.shot() }, cols, x, y + offset, shape, shown && y + offset < rows, keys,
        flipped, offset, inside, clicks, first(), start, end,
    )

    private fun first() = gone + old.size - offset

    fun name(at: Int) = first() + at

    private fun named(line: Long): Line? {
        val at = line - gone
        return when {
            at < 0 -> null
            at < old.size -> old[at.toInt()]
            else -> screen.getOrNull((at - old.size).toInt())
        }
    }

    fun scroll(by: Int) {
        if (!inside) offset = (offset + by).coerceIn(0, old.size)
    }

    fun follow() {
        offset = 0
        start = null
        end = null
    }

    fun wheel(by: Int, col: Int, row: Int): String {
        val times = if (by < 0) -by else by
        return when {
            clicks && exactMouse -> "\u001b[<${if (by > 0) 64 else 65};${col + 1};${row + 1}M".repeat(times)
            inside && wheels -> arrow(if (by > 0) 'A' else 'B', keys).repeat(times)
            else -> { scroll(by); "" }
        }
    }

    fun click(col: Int, row: Int): String = when {
        exactMouse -> "\u001b[<0;${col + 1};${row + 1}M" + if (mouse == 9) "" else "\u001b[<0;${col + 1};${row + 1}m"
        col > 93 || row > 93 -> ""
        else -> {
            val at = "${(col + 33).toChar()}${(row + 33).toChar()}"
            "\u001b[M $at" + if (mouse == 9) "" else "\u001b[M#$at"
        }
    }

    fun paste(text: String): String {
        val lines = text.replace("\r\n", "\r").replace('\n', '\r')
        return if (pasted) "\u001b[200~${lines.replace("\u001b", "")}\u001b[201~" else lines
    }

    fun pick(col: Int, row: Int) {
        val line = line(row) ?: return
        val at = col.coerceIn(0, cols - 1)
        val solid = { x: Int -> line.flags[x] and SPACER != 0 || line.chars[x] != 0 && line.chars[x].toChar() !in BREAKS }
        var from = at
        var to = at
        if (solid(at)) {
            while (from > 0 && solid(from - 1)) from--
            while (to < cols - 1 && solid(to + 1)) to++
        }
        start = Spot(name(row), from)
        end = Spot(name(row), to + 1)
    }

    fun stretch(col: Int, row: Int, head: Boolean): Boolean {
        val to = Spot(name(row.coerceIn(0, rows - 1)), col.coerceIn(0, cols))
        val fixed = (if (head) end else start) ?: return head
        val crossed = if (head) to > fixed else to < fixed
        val now = head != crossed
        if (now) { start = to; end = fixed } else { start = fixed; end = to }
        return now
    }

    fun unpick() {
        start = null
        end = null
    }

    fun picked(): String? {
        val from = start ?: return null
        val to = end ?: return null
        val out = StringBuilder()
        for (at in maxOf(from.line, gone)..to.line) {
            val line = named(at) ?: break
            val part = line.text(if (at == from.line) from.col else 0, if (at == to.line) to.col else cols)
            out.append(if (line.wrapped && at != to.line) part else part.trimEnd())
            if (at != to.line && !line.wrapped) out.append('\n')
        }
        return out.toString().takeIf { it.isNotBlank() }
    }

    fun read() = (0 until rows).mapNotNull { line(it)?.text(0, cols)?.trimEnd()?.ifEmpty { null } }.joinToString("\n")

    private companion object {
        const val GROUND = 0
        const val ESCAPE = 1
        const val CSI = 2
        const val OSC = 3
        const val OSC_END = 4
        const val STRING = 5
        const val STRING_END = 6
    }
}

fun arrow(letter: Char, keys: Boolean) = "\u001b${if (keys) 'O' else '['}$letter"
