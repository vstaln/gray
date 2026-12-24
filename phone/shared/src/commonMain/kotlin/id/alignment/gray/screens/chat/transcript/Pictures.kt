package id.alignment.gray.screens.chat.transcript

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.compose.LocalPlatformContext
import coil3.request.ImageRequest
import id.alignment.gray.ui.LocalNav
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.text
import id.alignment.gray.wire.yes
import kotlin.io.encoding.Base64
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.put

private val IMAGES = setOf("png", "jpg", "jpeg", "gif", "webp")

fun pictured(path: String) = path.substringAfterLast('.', "").lowercase() in IMAGES

object Pictures {
    private const val ROOM = 24_000_000
    private const val LARGEST = 40_000_000
    private val kept = LinkedHashMap<String, ByteArray>()
    val shapes = mutableStateMapOf<String, Pair<Float, Float>>()

    fun key(wire: Wire, path: String) = "${wire.computer.id}:$path"

    fun known(wire: Wire, path: String) = kept[key(wire, path)]

    suspend fun load(wire: Wire, path: String): ByteArray {
        val key = key(wire, path)
        kept.remove(key)?.let { bytes -> return bytes.also { kept[key] = it } }
        val parts = ArrayList<ByteArray>()
        var at = 0
        do {
            val said = wire.ask("fetch") { put("path", path); put("at", at) }
            val part = withContext(Dispatchers.Default) { Base64.decode(said.text("data").orEmpty()) }
            parts += part
            at += part.size
            if (at > LARGEST) throw Trouble("This picture is too large to show.")
        } while (said.yes("more") && part.isNotEmpty())
        val whole = withContext(Dispatchers.Default) {
            var from = 0
            ByteArray(at).also { all ->
                for (part in parts) {
                    part.copyInto(all, from)
                    from += part.size
                }
            }
        }
        kept[key] = whole
        while (kept.size > 1 && kept.values.sumOf { it.size } > ROOM) kept.remove(kept.keys.first())
        return whole
    }
}

@Composable
fun Loaded(wire: Wire, path: String, tries: Int = 0): Result<ByteArray>? {
    var found by remember(wire, path) { mutableStateOf(Pictures.known(wire, path)?.let { Result.success(it) }) }
    LaunchedEffect(wire, path, tries, wire.ready) {
        if (found?.isSuccess == true || !wire.ready) return@LaunchedEffect
        found = null
        found = try {
            Result.success(Pictures.load(wire, path))
        } catch (why: Trouble) {
            Result.failure(why)
        }
    }
    return found
}

@Composable
private fun Picture(wire: Wire, path: String, wide: Int, tall: Int, label: String, onClick: () -> Unit) {
    val key = Pictures.key(wire, path)
    val (width, height) = Pictures.shapes[key] ?: (wide.toFloat() to tall.toFloat())
    val scale = minOf(1f, wide / width, tall / height)
    var tries by remember { mutableIntStateOf(0) }
    val found = Loaded(wire, path, tries)
    val failed = found?.isFailure == true
    Box(
        Modifier.widthIn(max = maxOf(48f, width * scale).dp).fillMaxWidth().aspectRatio((width / height).coerceIn(0.1f, 12f)).clip(corner)
            .background(shade.code).clickable(onClickLabel = if (failed) "Try again" else "Open picture") { if (failed) tries++ else onClick() },
        Alignment.Center,
    ) {
        val bytes = found?.getOrNull()
        if (failed) Words(
            "The picture could not be loaded. ${found.exceptionOrNull()?.message.orEmpty()}", Modifier.padding(10.dp), type.small, shade.mute, 3,
        ) else if (bytes != null) AsyncImage(
            ImageRequest.Builder(LocalPlatformContext.current).data(bytes).memoryCacheKey(key).build(), label, Modifier.fillMaxSize(),
            onSuccess = { done -> done.result.image.let { if (key !in Pictures.shapes && it.width > 0 && it.height > 0) Pictures.shapes[key] = shape(it.width, it.height, wide, tall) } },
            contentScale = ContentScale.Fit,
        ) else Spin()
    }
}

private fun shape(width: Int, height: Int, wide: Int, tall: Int): Pair<Float, Float> {
    val scale = minOf(1f, wide * 2f / width, tall * 2f / height)
    return width * scale to height * scale
}

@Composable
fun Strip(wire: Wire, paths: List<String>, sent: Boolean, modifier: Modifier = Modifier) {
    val shown = remember(paths) { paths.filter(::pictured) }
    if (shown.isEmpty()) return
    val nav = LocalNav.current
    val (wide, tall) = if (shown.size == 1) (440 to if (sent) 320 else 280) else if (sent) 260 to 200 else 210 to 150
    FlowRow(modifier, Arrangement.spacedBy(8.dp, if (sent) Alignment.End else Alignment.Start), Arrangement.spacedBy(8.dp)) {
        shown.forEachIndexed { n, path ->
            Picture(wire, path, wide, tall, base(path)) { nav.push(LensScreen(wire, shown, n)) }
        }
    }
}
