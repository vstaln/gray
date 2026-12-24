package id.alignment.gray.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.ImageShader
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntSize
import id.alignment.gray.Pixels
import id.alignment.gray.calm
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

private const val SPEED = 0.1f
private const val TILT = -0.12f

private fun ramp(vararg colors: Int) = FloatArray(18) { (colors[it / 3] shr (16 - it % 3 * 8) and 255) / 255f }

private val darkInks = listOf(
    ramp(0x000000, 0x7a1030, 0xe0400a, 0xff8a1e, 0xffc27a, 0xfff0dc),
    ramp(0x000000, 0x2a0a78, 0x5a1ee0, 0x8b46ff, 0xc09cff, 0xf0e4ff),
    ramp(0x000000, 0x003c6e, 0x0090d0, 0x10e0ff, 0x98f6ff, 0xffffff),
)
private val lightInks = listOf(
    ramp(0xffffff, 0xffe2c4, 0xffb87a, 0xff7f2e, 0xe0440c, 0x8f1c1c),
    ramp(0xffffff, 0xe6dcff, 0xc4a8ff, 0x9560ff, 0x5e22e0, 0x33108f),
    ramp(0xffffff, 0xc8f1ff, 0x86deff, 0x2cbcf2, 0x0a84c8, 0x044a80),
)

private class Cut(val x: Float, val y: Float, val z: Float, val d: Float)

private val cuts = buildList {
    fun add(x: Float, y: Float, z: Float, d: Float) = sqrt(x * x + y * y + z * z).let { add(Cut(x / it, y / it, z / it, d / it)) }
    add(0f, 1f, 0f, 0.40f)
    repeat(8) {
        val t = (2 * PI * it / 8).toFloat()
        val u = t + (PI / 8).toFloat()
        add(cos(t) * 0.62f, 0.78f, sin(t) * 0.62f, 0.74f)
        add(cos(t) * 0.72f, -0.69f, sin(t) * 0.72f, 0.66f)
        add(cos(u) * 0.42f, 0.91f, sin(u) * 0.42f, 0.60f)
        add(cos(u) * 0.60f, -0.80f, sin(u) * 0.60f, 0.66f)
        add(cos(u), 0f, sin(u), 0.985f)
    }
}

private fun unit(x: Float, y: Float, z: Float) = sqrt(x * x + y * y + z * z).let { floatArrayOf(x / it, y / it, z / it) }
private val lamp = unit(-0.45f, 0.75f, 0.5f)
private val warm = unit(0.8f, -0.1f, 0.55f)
private val cool = floatArrayOf(-0.35f, 0.55f, 0.76f)

private class Light(width: Int, height: Int, private val dark: Boolean, page: Color) {
    private val size = min(width * 0.398f, height * 0.3f)
    val texel = max(1, (size * 4.5f / 430f).roundToInt())
    val pitch = max(1, (texel * 1.7320508f).roundToInt())
    private val cols = width / (texel * 2) + 2
    private val rows = height / pitch + 1
    val wide = cols * 2 + 1
    val tall = rows
    private val middle = height * 0.44f
    private val rank = FloatArray(cols * rows)
    private val base = IntArray(cols * rows)
    private val colors = inks(page)
    private val out = IntArray(wide * tall) { colors[0] }
    private val pixels = Pixels(wide, tall)

    private fun x(row: Int, col: Int) = ((2 * col + 1 + (row and 1)) * texel - (cols - 1) * texel) / size
    private fun y(row: Int) = (middle - (row + 0.5f) * pitch) / size

    init {
        for (row in 0 until rows) {
            val y = y(row)
            val from = (row + 0.5f) * pitch / height
            val fade = min(1f, from / 0.08f) * ((1f - from) / 0.22f).coerceIn(0f, 1f)
            for (col in 0 until cols) {
                val x = x(row, col)
                val at = row * cols + col
                rank[at] = rank(col - row.floorDiv(2), row)
                val far = hypot(x, y * 0.92f) - 0.55f
                val beam = if (y > 0.6f) exp(-(x / 0.018f).pow(2)) * 0.9f + exp(-(x / 0.11f).pow(2)) * 0.25f else 0f
                val below = -y - 0.8f
                fun ray(slope: Float, much: Float) = if (below <= 0) 0f else
                    exp(-((x - slope * below * 1.4f) / (0.03f + 0.1f * below)).pow(2)) * much * exp(-below * 0.9f)
                val violet = ray(-0.62f, 0.55f)
                val cyan = ray(-0.2f, 0.45f)
                val orange = ray(0.25f, 0.6f) + ray(0.7f, 0.35f)
                val glow = if (dark) (0.27f - 0.30f * far).coerceIn(0f, 0.3f) else (0.16f - 0.24f * far).coerceIn(0f, 0.18f)
                val much = if (dark) 1f else 1.15f
                base[at] = ink(at, (orange * much + if (dark) beam * 0.15f else 0f) * fade, (glow + violet * much) * fade, (beam + cyan * much) * fade)
                dot(row, col, base[at])
            }
        }
    }

    private fun rank(col: Int, row: Int): Float {
        var a = col
        var b = row
        var weight = 1f
        var sum = 0f
        repeat(5) {
            val c = (a - b).mod(3)
            weight /= 3
            sum += c * weight
            a -= c
            val next = (b - a).floorDiv(3)
            a += next
            b = next
        }
        return sum + weight / 2
    }

    private fun inks(page: Color): IntArray {
        val inks = if (dark) darkInks else lightInks
        val under = floatArrayOf(page.red, page.green, page.blue)
        return IntArray(216) { at ->
            val steps = intArrayOf(at / 36, at / 6 % 6, at % 6)
            (0..2).fold(0xff) { all, k ->
                var left = if (dark) 1 - under[k] else under[k]
                for (n in 0..2) inks[n][steps[n] * 3 + k].let { left *= if (dark) 1 - it else it }
                all shl 8 or ((if (dark) 1 - left else left) * 255).roundToInt()
            }
        }
    }

    private fun step(much: Float, rank: Float) = min((much.coerceIn(0f, 1f) * 5 + rank * 0.999f).toInt(), 5)

    private fun ink(at: Int, orange: Float, violet: Float, cyan: Float): Int {
        val rank = rank[at]
        return colors[step(orange, rank) * 36 + step(violet, rank) * 6 + step(cyan, rank)]
    }

    private fun dot(row: Int, col: Int, color: Int) {
        val at = row * wide + col * 2 + (row and 1)
        out[at] = color
        out[at + 1] = color
    }

    fun paint(turn: Float): ImageBitmap {
        val (c, s) = cos(turn) to sin(turn)
        val (ct, st) = cos(TILT) to sin(TILT)
        val n = cuts.size
        val lean = FloatArray(n)
        val fall = FloatArray(n)
        val rise = FloatArray(n)
        val front = BooleanArray(n)
        val lit = FloatArray(n)
        val high = FloatArray(n)
        val rim = FloatArray(n)
        val back = FloatArray(n)
        val fire = FloatArray(n)
        val cold = FloatArray(n)
        cuts.forEachIndexed { i, cut ->
            val x = cut.x * c + cut.z * s
            val z0 = -cut.x * s + cut.z * c
            val y = cut.y * ct - z0 * st
            val z = (cut.y * st + z0 * ct).let { if (abs(it) < 1e-5f) 1e-5f else it }
            fun on(way: FloatArray) = x * way[0] + y * way[1] + z * way[2]
            lean[i] = -x / z
            fall[i] = -y / z
            rise[i] = cut.d / z
            front[i] = z > 0
            val face = on(lamp).coerceIn(0f, 1f)
            lit[i] = face.pow(1.5f)
            high[i] = face
            rim[i] = 0.4f * on(warm).coerceIn(0f, 1f).pow(4)
            back[i] = abs(on(lamp))
            fire[i] = (-on(warm) * 1.25f - 0.3f).coerceIn(0f, 1f)
            cold[i] = abs(on(cool)).coerceIn(0f, 1f).pow(9) * 0.75f
        }
        val top = ((middle - 0.95f * size) / pitch).toInt().coerceIn(0, rows)
        val end = ((middle + 0.9f * size) / pitch).toInt().coerceIn(top, rows)
        val half = (1.1f * size / (texel * 2)).toInt()
        val left = (cols / 2 - half).coerceAtLeast(0)
        val right = (cols / 2 + half).coerceAtMost(cols)
        for (row in top until end) {
            val y = y(row)
            for (col in left until right) {
                val x = x(row, col)
                var far = 9f
                var next = 9f
                var near = -9f
                var last = -9f
                var f = 0
                var b = 0
                for (i in 0 until n) {
                    val z = rise[i] + lean[i] * x + fall[i] * y
                    if (front[i]) {
                        if (z < far) {
                            next = far
                            far = z
                            f = i
                        } else if (z < next) next = z
                    } else if (z > near) {
                        last = near
                        near = z
                        b = i
                    } else if (z > last) last = z
                }
                val at = row * cols + col
                if (far <= near) {
                    dot(row, col, base[at])
                    continue
                }
                val deep = min((far - near) / 1.7f, 1f)
                val edge = max(0f, 1 - (next - far) / 0.045f)
                val inner = max(0f, 1 - (near - last) / 0.05f)
                val violet = 0.10f + 0.34f * lit[f] + 0.38f * back[b] * deep + 0.35f * edge + 0.18f * inner
                val orange = fire[b] * deep + rim[f]
                val cyan = cold[b] + 0.55f * high[f].pow(22) + 0.22f * edge * high[f]
                dot(row, col, ink(at, orange, if (dark) violet else 0.62f * violet + 0.34f * edge, cyan))
            }
        }
        return pixels.show(out)
    }
}

private fun mesh(texel: Int, pitch: Int, page: Color): ShaderBrush {
    val tile = ImageBitmap(texel * 2, pitch * 2)
    val wide = texel * 2f
    Canvas(tile).apply {
        drawRect(Rect(0f, 0f, wide, pitch * 2f), Paint().apply { color = page.copy(alpha = 0.5f) })
        val hole = Paint().apply { blendMode = BlendMode.Clear }
        listOf(Offset(texel.toFloat(), pitch * 0.5f), Offset(0f, pitch * 1.5f), Offset(wide, pitch * 1.5f)).forEach { drawCircle(it, wide * 0.47f, hole) }
    }
    return ShaderBrush(ImageShader(tile, TileMode.Repeated, TileMode.Repeated))
}

@Composable
fun Gem(modifier: Modifier = Modifier) = BoxWithConstraints(modifier.clipToBounds()) {
    val density = LocalDensity.current
    val ime = WindowInsets.ime
    val typing by remember(ime, density) { derivedStateOf { ime.getBottom(density) > 0 } }
    val wide = constraints.maxWidth
    val most = remember(wide) { intArrayOf(0) }
    most[0] = max(most[0], constraints.maxHeight)
    val tall = most[0]
    val (dark, page) = shade.dark to shade.page
    var light by remember { mutableStateOf<Light?>(null) }
    var frame by remember { mutableStateOf<ImageBitmap?>(null) }
    val turn = remember { floatArrayOf(0.55f) }
    LaunchedEffect(wide, tall, dark, page) {
        if (wide == 0 || tall == 0) return@LaunchedEffect
        val (new, first) = withContext(Dispatchers.Default) { Light(wide, tall, dark, page).let { it to it.paint(turn[0]) } }
        light = new
        frame = first
    }
    val now = light
    LaunchedEffect(now, typing) {
        if (now == null || typing) return@LaunchedEffect
        var last = 0L
        var asked = 0L
        while (true) {
            delay(24)
            val at = withFrameNanos { it }
            if (at - asked > 1_000_000_000) {
                asked = at
                while (calm()) {
                    last = 0
                    delay(2000)
                }
            }
            if (last != 0L) turn[0] = (turn[0] + SPEED * min(at - last, 100_000_000) / 1e9f).mod((2 * PI).toFloat())
            last = at
            frame = withContext(Dispatchers.Default) { now.paint(turn[0]) }
        }
    }
    val holes = remember(now) { now?.let { mesh(it.texel, it.pitch, page) } }
    Canvas(Modifier.fillMaxSize()) {
        val image = frame ?: return@Canvas
        if (now == null || holes == null) return@Canvas
        translate((size.width - (now.wide - 3) * now.texel) / 2, (size.height - tall) * 0.44f) {
            val whole = IntSize(now.wide * now.texel, now.tall * now.pitch)
            drawImage(image, dstSize = whole, filterQuality = FilterQuality.None)
            drawRect(holes, size = Size(whole.width.toFloat(), whole.height.toFloat()))
        }
    }
}
