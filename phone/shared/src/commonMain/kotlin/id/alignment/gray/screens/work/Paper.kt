package id.alignment.gray.screens.work

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import id.alignment.gray.ui.Shade
import id.alignment.gray.ui.shade
import id.alignment.gray.wire.row
import kotlin.math.ceil

private const val BOXES = "050a50a000000000000000004448848841428182141824281112212254586494a46898a851526191a16292a24546494a8586898a1516191a2526292a5556595a6595a5666996996a9aa6a9aa000000000ff04cc4cc43c1c31c343c1331335cf4fc53f1f34fc5cf1f353f5ff5ff00000000000000011004400220088009900660"

private val DARK = intArrayOf(
    0x3b3f46, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xc8ccd4,
    0x6b7280, 0xff8a92, 0xb5e890, 0xffd68a, 0x82c7ff, 0xe09cf5, 0x7fd9e4, 0xffffff,
)
private val LIGHT = intArrayOf(
    0x24292f, 0xc0262d, 0x1a7f37, 0x8a5a00, 0x0550ae, 0x8250df, 0x1b7c83, 0x6e7781,
    0x57606a, 0xa40e26, 0x116329, 0x633c01, 0x0a69da, 0xa475f9, 0x3192aa, 0x424a53,
)

private class Piece(val x: Int, val cells: Int, val char: Int, val text: TextLayoutResult?)

class Paper(private val measure: TextMeasurer, private val base: TextStyle, private val shade: Shade, size: Float) {
    val wide = measure.measure("M".repeat(100), base).getHorizontalPosition(100, true) / 100
    val high = ceil(size * 1.5f)
    private val held = HashMap<Shot, List<Piece>>()
    private val palette = if (shade.dark) DARK else LIGHT

    private fun color(c: Int): Color {
        val n = c and 255
        val rgb = when {
            c and EXACT != 0 -> c and 0xffffff
            n < 16 -> palette[n]
            n < 232 -> listOf(36, 6, 1).fold(0) { out, by -> val v = (n - 16) / by % 6; out shl 8 or if (v == 0) 0 else 55 + 40 * v }
            else -> (8 + 10 * (n - 232)) * 0x10101
        }
        return Color(0xff000000.toInt() or rgb)
    }

    private fun inks(shot: Shot, x: Int, flipped: Boolean): Pair<Color, Color?> {
        val flags = shot.flags[x]
        val fore = if (shot.fore[x] == 0) shade.text else color(shot.fore[x])
        val back = if (shot.back[x] == 0) null else color(shot.back[x])
        val turned = (flags and INVERSE != 0) != flipped
        val ink = if (turned) back ?: shade.page else fore
        return (if (flags and DIM != 0) ink.copy(alpha = 0.65f) else ink) to if (turned) fore else back
    }

    private fun lay(text: String, flags: Int) = measure.measure(
        AnnotatedString(text),
        if (flags and (BOLD or ITALIC) == 0) base else base.copy(
            fontWeight = if (flags and BOLD != 0) FontWeight.Bold else base.fontWeight,
            fontStyle = if (flags and ITALIC != 0) FontStyle.Italic else base.fontStyle,
        ),
        softWrap = false, maxLines = 1,
    )

    private fun pieces(shot: Shot) = held.getOrPut(shot) {
        val out = ArrayList<Piece>()
        var x = 0
        fun plain(x: Int) = shot.chars[x] in 32..0x24f && shot.marks?.containsKey(x) != true
        while (x < shot.cols) {
            val char = shot.chars[x]
            val flags = shot.flags[x]
            if (char == 0 || char == 32 || flags and (SPACER or HIDDEN) != 0) {
                x++
                continue
            }
            if (char in 0x2500..0x259f && (char >= 0x2580 || arms(char) != 0)) {
                out += Piece(x++, 1, char, null)
                continue
            }
            val from = x++
            if (plain(from)) while (x < shot.cols && plain(x) && shot.fore[x] == shot.fore[from] && shot.back[x] == shot.back[from] && shot.flags[x] == flags) x++
            val text = buildString {
                for (at in from until x) {
                    point(shot.chars[at])
                    shot.marks?.get(at)?.let(::append)
                }
            }.trimEnd()
            out += Piece(from, if (flags and WIDE != 0) 2 else x - from, char, lay(text, flags))
        }
        out
    }

    fun DrawScope.paint(frame: Frame, focused: Boolean, typing: String, pad: Float) {
        if (held.size > frame.rows.size * 4) held.keys.retainAll(frame.rows.toSet())
        if (frame.flipped) drawRect(shade.text)
        frame.rows.forEachIndexed { y, shot -> row(frame, shot, y, pad) }
        cursor(frame, focused, typing, pad)
    }

    private fun DrawScope.row(frame: Frame, shot: Shot, y: Int, pad: Float) {
        val top = pad + y * high
        var x = 0
        while (x < shot.cols) {
            if (shot.back[x] == 0 && shot.flags[x] and INVERSE == 0 && !frame.flipped) {
                x++
                continue
            }
            val back = inks(shot, x, frame.flipped).second
            val from = x++
            while (x < shot.cols && inks(shot, x, frame.flipped).second == back) x++
            if (back != null) drawRect(back, Offset(pad + from * wide, top), Size((x - from) * wide + 0.5f, high))
        }
        val start = frame.start
        val end = frame.end
        val line = frame.first + y
        if (start != null && end != null && line in start.line..end.line) {
            val from = if (line == start.line) start.col else 0
            val to = if (line == end.line) end.col else shot.cols
            drawRect(shade.accent.copy(alpha = 0.35f), Offset(pad + from * wide, top), Size((to - from) * wide, high))
        }
        for (piece in pieces(shot)) glyph(piece, shot, top, pad, inks(shot, piece.x, frame.flipped).first)
        for (x in 0 until shot.cols) {
            val flags = shot.flags[x]
            if (flags and (UNDER or STRIKE) == 0) continue
            val ink = inks(shot, x, frame.flipped).first
            val left = pad + x * wide
            if (flags and UNDER != 0) drawRect(ink, Offset(left, top + high * 0.86f), Size(wide + 0.5f, 1.dp.toPx()))
            if (flags and STRIKE != 0) drawRect(ink, Offset(left, top + high * 0.52f), Size(wide + 0.5f, 1.dp.toPx()))
        }
    }

    private fun DrawScope.glyph(piece: Piece, shot: Shot, top: Float, pad: Float, ink: Color) {
        val left = pad + piece.x * wide
        val text = piece.text ?: return drawn(piece.char, left, top, ink)
        val room = piece.cells * wide
        val alone = shot.chars[piece.x] > 0x24f
        val shift = if (alone) (room - text.size.width) / 2 else 0f
        drawText(text, ink, Offset(left + shift, top + (high - text.size.height) / 2))
    }

    private fun DrawScope.cursor(frame: Frame, focused: Boolean, typing: String, pad: Float) {
        if (!frame.shown) return
        val shot = frame.rows.getOrNull(frame.y) ?: return
        val x = frame.x.coerceAtMost(shot.cols - 1)
        val left = pad + x * wide
        val top = pad + frame.y * high
        val broad = if (shot.flags[x] and WIDE != 0) wide * 2 else wide
        val thin = 2.dp.toPx()
        val ink = if (frame.flipped) shade.page else shade.text
        val back = if (frame.flipped) shade.text else shade.page
        if (typing.isNotEmpty()) {
            val text = lay(typing, 0)
            val at = left.coerceAtMost(maxOf(pad, size.width - pad - text.size.width))
            drawRect(shade.frame, Offset(at, top), Size(text.size.width.toFloat(), high))
            drawText(text, shade.text, Offset(at, top + (high - text.size.height) / 2))
            drawRect(shade.text, Offset(at, top + high - thin), Size(text.size.width.toFloat(), thin))
            return
        }
        when {
            !focused -> drawRect(ink, Offset(left, top), Size(broad, high), style = Stroke(1.dp.toPx()))
            frame.shape in 3..4 -> drawRect(ink, Offset(left, top + high - thin), Size(broad, thin))
            frame.shape >= 5 -> drawRect(ink, Offset(left, top), Size(thin, high))
            else -> {
                drawRect(ink, Offset(left, top), Size(broad, high))
                pieces(shot).find { x in it.x until it.x + it.cells }?.let { piece ->
                    clipRect(left, top, left + broad, top + high) { glyph(piece, shot, top, pad, back) }
                }
            }
        }
    }

    private fun arms(char: Int) = if (char in 0x2500..0x257f) BOXES.substring((char - 0x2500) * 2, (char - 0x2500) * 2 + 2).toInt(16) else 0

    private fun DrawScope.drawn(char: Int, x: Float, y: Float, ink: Color) {
        if (char >= 0x2580) return block(char, x, y, ink)
        val arms = arms(char)
        val (left, right, up, down) = List(4) { arms shr it * 2 and 3 }
        val thin = maxOf(1f, 1.dp.toPx())
        val gap = maxOf(2f, 2.dp.toPx())
        val cx = x + wide / 2
        val cy = y + high / 2
        fun from(line: Float, low: Int, highArm: Int, own: Int) = when {
            own != 3 -> if (low == 3 && highArm == 3) gap else if (highArm == 3 || low == 3) -gap else -thin / 2
            line < 0 -> if (low == 3) gap else if (highArm == 3) -gap else -thin / 2
            else -> if (highArm == 3) gap else if (low == 3) -gap else -thin / 2
        }
        fun lines(arm: Int) = if (arm == 3) listOf(-gap, gap) else if (arm > 0) listOf(0f) else emptyList()
        fun flat(arm: Int, way: Int) = lines(arm).forEach { at ->
            val thick = if (arm == 2) thin * 2.5f else thin
            val near = from(at, up, down, arm)
            val a = if (way > 0) cx + near else x
            val b = if (way > 0) x + wide + 0.5f else cx - near
            drawRect(ink, Offset(a, cy + at - thick / 2), Size(b - a, thick))
        }
        fun tall(arm: Int, way: Int) = lines(arm).forEach { at ->
            val thick = if (arm == 2) thin * 2.5f else thin
            val near = from(at, left, right, arm)
            val a = if (way > 0) cy + near else y
            val b = if (way > 0) y + high + 0.5f else cy - near
            drawRect(ink, Offset(cx + at - thick / 2, a), Size(thick, b - a))
        }
        flat(left, -1)
        flat(right, 1)
        tall(up, -1)
        tall(down, 1)
    }

    private fun DrawScope.block(char: Int, x: Float, y: Float, ink: Color) {
        fun part(left: Float, top: Float, right: Float, bottom: Float, alpha: Float = 1f) = drawRect(
            ink, Offset(x + left * wide, y + top * high), Size((right - left) * wide + 0.5f, (bottom - top) * high + 0.5f), alpha,
        )
        when (char) {
            0x2580 -> part(0f, 0f, 1f, 0.5f)
            in 0x2581..0x2588 -> part(0f, 1 - (char - 0x2580) / 8f, 1f, 1f)
            in 0x2589..0x258f -> part(0f, 0f, (0x2590 - char) / 8f, 1f)
            0x2590 -> part(0.5f, 0f, 1f, 1f)
            in 0x2591..0x2593 -> part(0f, 0f, 1f, 1f, (char - 0x2590) / 4f)
            0x2594 -> part(0f, 0f, 1f, 0.125f)
            0x2595 -> part(0.875f, 0f, 1f, 1f)
            else -> {
                val set = intArrayOf(4, 8, 1, 13, 9, 7, 11, 2, 6, 14)[char - 0x2596]
                if (set and 1 != 0) part(0f, 0f, 0.5f, 0.5f)
                if (set and 2 != 0) part(0.5f, 0f, 1f, 0.5f)
                if (set and 4 != 0) part(0f, 0.5f, 0.5f, 1f)
                if (set and 8 != 0) part(0.5f, 0.5f, 1f, 1f)
            }
        }
    }
}
