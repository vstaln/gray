package id.alignment.gray.ui

import androidx.compose.ui.graphics.Color
import kotlin.math.cbrt
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt

data class Seed(
    val page: Int, val text: Int, val accent: Int, val del: Int, val add: Int, val warn: Int,
    val key: Int, val str: Int, val func: Int, val kind: Int, val num: Int,
) {
    companion object {
        fun of(dark: Boolean, c: IntArray) =
            Seed(c[0], c[1], c[2], c[3], c[4], if (dark) 0xe3b25c else 0xb7791f, c[5], c[6], c[7], c[8], c[9])
    }
}

data class Shade(
    val dark: Boolean,
    val page: Color, val text: Color, val mute: Color, val frame: Color, val code: Color, val hover: Color,
    val pick: Color, val line: Color, val tick: Color, val accent: Color, val accentText: Color,
    val onAccent: Color, val add: Color, val del: Color, val warn: Color, val key: Color, val str: Color,
    val func: Color, val kind: Color, val num: Color, val side: Color, val addTint: Color, val delTint: Color,
)

object Mix {
    private fun curve(c: Float) = if (c <= 0.04045f) c / 12.92f else ((c + 0.055f) / 1.055f).pow(2.4f)

    fun lab(color: Int): FloatArray {
        val (r, g, b) = listOf(16, 8, 0).map { curve((color shr it and 255) / 255f) }
        val l = cbrt(0.41222147f * r + 0.53633254f * g + 0.051445995f * b)
        val m = cbrt(0.2119035f * r + 0.6806995f * g + 0.10739696f * b)
        val s = cbrt(0.08830246f * r + 0.28171884f * g + 0.6299787f * b)
        return floatArrayOf(
            0.21045426f * l + 0.7936178f * m - 0.004072047f * s,
            1.9779985f * l - 2.4285922f * m + 0.4505937f * s,
            0.025904037f * l + 0.78277177f * m - 0.80867577f * s,
        )
    }

    fun unlab(lab: FloatArray): Int {
        val (l, a, b) = lab
        val x = (l + 0.39633778f * a + 0.21580376f * b).pow(3)
        val y = (l - 0.105561346f * a - 0.06385417f * b).pow(3)
        val z = (l - 0.08948418f * a - 1.2914855f * b).pow(3)
        return listOf(
            4.0767417f * x - 3.3077116f * y + 0.23096994f * z,
            -1.268438f * x + 2.6097574f * y - 0.3413194f * z,
            -0.0041960863f * x - 0.7034186f * y + 1.7076147f * z,
        ).fold(0) { out, c ->
            val v = if (c <= 0.0031308f) c * 12.92f else 1.055f * c.pow(1 / 2.4f) - 0.055f
            out shl 8 or (v.coerceIn(0f, 1f) * 255).roundToInt()
        }
    }

    fun mix(a: Int, b: Int, much: Float): Int {
        val (x, y) = lab(a) to lab(b)
        return unlab(FloatArray(3) { x[it] + (y[it] - x[it]) * much })
    }

    fun luminance(color: Int) = 0.2126f * curve((color shr 16 and 255) / 255f) +
        0.7152f * curve((color shr 8 and 255) / 255f) + 0.0722f * curve((color and 255) / 255f)

    fun contrast(a: Int, b: Int): Float {
        val (x, y) = luminance(a) + 0.05f to luminance(b) + 0.05f
        return max(x, y) / min(x, y)
    }

    fun reach(color: Int, on: List<Int>, text: Int, least: Float): Int {
        val lab = lab(color)
        val step = if (luminance(text) > luminance(on[0])) 0.01f else -0.01f
        var out = color
        while (on.any { contrast(out, it) < least } && lab[0] > 0 && lab[0] < 1) {
            lab[0] += step
            out = unlab(lab)
        }
        return out
    }

    fun derive(seed: Seed, dark: Boolean): Shade {
        val page = seed.page
        val end = if (contrast(0xffffff, page) > contrast(0, page)) 0xffffff else 0
        val text = (0..20).map { mix(seed.text, end, it / 20f) }.find { contrast(it, page) >= 7 } ?: end
        fun grey(much: Float) = mix(page, text, much)
        val (code, frame, pick) = listOf(grey(0.045f), grey(0.09f), grey(0.12f))
        val accent = reach(seed.accent, listOf(page, pick), text, 3f)
        var onAccent = if (contrast(page, accent) > contrast(text, accent)) page else text
        if (contrast(onAccent, accent) < 4.5f) {
            onAccent = if (contrast(0xffffff, accent) > contrast(0, accent)) 0xffffff else 0
        }
        fun state(color: Int) = reach(color, listOf(pick), text, 4.6f)
        val (add, del) = state(seed.add) to state(seed.del)
        val (addTint, delTint) = mix(page, add, 0.14f) to mix(page, del, 0.14f)
        fun word(color: Int) = reach(color, listOf(page, code, addTint, delTint), text, 4.6f)
        fun c(color: Int) = Color(0xff000000.toInt() or color)
        val bright = max(page shr 16 and 255, max(page shr 8 and 255, page and 255)) +
            min(page shr 16 and 255, min(page shr 8 and 255, page and 255))
        return Shade(
            dark, c(page), c(text), c(reach(grey(0.62f), listOf(pick, addTint, delTint), text, 4.6f)),
            c(frame), c(code), c(grey(0.07f)), c(pick), c(grey(0.13f)),
            c(reach(grey(0.36f), listOf(frame), text, 3f)), c(accent),
            c(reach(seed.accent, listOf(frame), text, 4.6f)), c(onAccent), c(add), c(del), c(state(seed.warn)),
            c(word(seed.key)), c(word(seed.str)), c(word(seed.func)), c(word(seed.kind)), c(word(seed.num)),
            c(if (bright < 255) mix(page, 0, 0.4f) else mix(page, text, 0.05f)), c(addTint), c(delTint),
        )
    }

    fun built(name: String, dark: Boolean): Shade {
        val found = builtIn.find { it.name.equals(name, ignoreCase = true) } ?: builtIn[0]
        return derive(Seed.of(dark, if (dark) found.dark else found.light), dark)
    }
}
