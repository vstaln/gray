package id.alignment.gray.screens.chat.transcript

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import coil3.compose.AsyncImage
import coil3.compose.LocalPlatformContext
import coil3.request.ImageRequest
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Wire
import kotlin.math.abs
import kotlinx.coroutines.launch

class LensScreen(private val wire: Wire, private val paths: List<String>, private val start: Int) : Screen() {
    @Composable
    override fun Show() {
        val nav = nav
        val pager = rememberPagerState(start) { paths.size }
        val scope = rememberCoroutineScope()
        val zoom = remember { Zoom() }
        val path = paths.getOrNull(pager.currentPage) ?: return
        val bytes = Loaded(wire, path)?.getOrNull()
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            HorizontalPager(pager, Modifier.fillMaxSize(), userScrollEnabled = zoom.scale == 1f) { page ->
                Page(wire, paths[page], zoom.takeIf { page == pager.currentPage }) { nav.back() }
            }
            Row(Modifier.fillMaxWidth().background(Color.Black.copy(alpha = 0.5f)).safeDrawingPadding(), verticalAlignment = Alignment.CenterVertically) {
                IconButton(Icons.Close, "Close", color = Color.White) { nav.back() }
                Words(base(path), Modifier.weight(1f).padding(horizontal = 6.dp), type.small, Color.White, 1)
                IconButton(Icons.ExternalLink, "Open in another app", color = Color.White, enabled = bytes != null) {
                    if (bytes != null) openPicture(base(path), bytes)
                }
            }
            if (paths.size > 1) Row(Modifier.align(Alignment.BottomCenter).safeDrawingPadding(), verticalAlignment = Alignment.CenterVertically) {
                val at = pager.currentPage
                fun go(to: Int) {
                    zoom.reset()
                    scope.launch { pager.animateScrollToPage(to) }
                }
                IconButton(Icons.ChevronLeft, "Previous", color = Color.White, enabled = at > 0) { go(at - 1) }
                Words("${at + 1} of ${paths.size}", Modifier.padding(horizontal = 10.dp), type.small, Color.White)
                IconButton(Icons.ChevronRight, "Next", color = Color.White, enabled = at < paths.lastIndex) { go(at + 1) }
            }
        }
    }
}

private class Zoom {
    var scale by mutableFloatStateOf(1f)
    var move by mutableStateOf(Offset.Zero)
    var pull by mutableFloatStateOf(0f)

    fun reset() {
        scale = 1f
        move = Offset.Zero
        pull = 0f
    }

    fun by(times: Float, at: Offset, pan: Offset, room: Offset) {
        val old = scale
        scale = (scale * times).coerceIn(1f, 12f)
        val from = at - room / 2f
        val next = (move - from) * (scale / old) + from + pan
        val edge = room * ((scale - 1) / 2)
        move = Offset(next.x.coerceIn(-edge.x, edge.x), next.y.coerceIn(-edge.y, edge.y))
    }
}

private val PointerInputScope.room get() = size.toSize().let { Offset(it.width, it.height) }

private suspend fun PointerInputScope.handle(zoom: Zoom, close: () -> Unit) = awaitEachGesture {
    awaitFirstDown(false)
    var mode = 0
    var sum = Offset.Zero
    do {
        val event = awaitPointerEvent()
        val pan = event.calculatePan()
        if (event.changes.count { it.pressed } > 1 || mode == 0 && zoom.scale > 1f) mode = 1
        if (mode == 0) {
            sum += pan
            if (sum.getDistance() > viewConfiguration.touchSlop) mode = if (sum.y > abs(sum.x) * 1.2f) 2 else 3
        }
        when (mode) {
            1 -> event.calculateCentroid().let { if (it != Offset.Unspecified) zoom.by(event.calculateZoom(), it, pan, room) }
            2 -> zoom.pull = maxOf(0f, zoom.pull + pan.y)
        }
        if (mode == 1 || mode == 2) event.changes.forEach { if (it.positionChanged()) it.consume() }
    } while (event.changes.any { it.pressed })
    if (zoom.pull > 110.dp.toPx()) close() else zoom.pull = 0f
}

@Composable
private fun Page(wire: Wire, path: String, zoom: Zoom?, close: () -> Unit) {
    var tries by remember { mutableIntStateOf(0) }
    val found = Loaded(wire, path, tries)
    val bytes = found?.getOrNull()
    val hands = if (zoom == null) Modifier else Modifier.pointerInput(zoom) { handle(zoom, close) }.pointerInput(zoom) {
        detectTapGestures(onDoubleTap = { if (zoom.scale > 1f) zoom.reset() else zoom.by(2.5f, it, Offset.Zero, room) })
    }
    Box(Modifier.fillMaxSize().then(hands), Alignment.Center) {
        when {
            bytes != null -> AsyncImage(
                ImageRequest.Builder(LocalPlatformContext.current).data(bytes).memoryCacheKey("${Pictures.key(wire, path)}/large").size(4096).build(),
                base(path),
                Modifier.fillMaxSize().graphicsLayer {
                    if (zoom == null) return@graphicsLayer
                    scaleX = zoom.scale
                    scaleY = zoom.scale
                    translationX = zoom.move.x
                    translationY = zoom.move.y + zoom.pull
                    alpha = 1f - (zoom.pull / size.height).coerceIn(0f, 0.7f)
                },
            )
            found?.isFailure == true -> Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Words("The picture could not be loaded.", color = Color.White)
                Words(found.exceptionOrNull()?.message.orEmpty(), Modifier.padding(20.dp, 8.dp), type.small, Color.White)
                TextButton("Try again") { tries++ }
            }
            else -> Spin(Color.White)
        }
    }
}
