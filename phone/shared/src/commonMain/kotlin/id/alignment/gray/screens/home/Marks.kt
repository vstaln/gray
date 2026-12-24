package id.alignment.gray.screens.home

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type

@Composable
fun MarkIcon(mark: Mark?, modifier: Modifier = Modifier) {
    if (mark == null) return
    val color = when (mark) {
        Mark.Asks -> shade.warn
        Mark.Unread -> shade.add
        else -> shade.mute
    }
    val said = modifier.semantics { contentDescription = if (mark == Mark.Asks) "Waiting for you" else mark.word }
    if (mark == Mark.Works) {
        val turn = rememberInfiniteTransition().animateFloat(0f, 360f, infiniteRepeatable(tween(1100, easing = LinearEasing)))
        Glyph(Icons.Working, said.graphicsLayer { rotationZ = turn.value }, color, 16.dp)
    } else Glyph(Icons.Hexagon, said, color, 14.dp)
}

@Composable
fun Modifier.shimmer(on: Boolean): Modifier {
    if (!on) return this
    val glow = rememberInfiniteTransition().animateFloat(1f, 0.45f, infiniteRepeatable(tween(850), RepeatMode.Reverse))
    return graphicsLayer { alpha = glow.value }
}

@Composable
fun ChatRow(shelf: Shelf, chat: Listed, modifier: Modifier = Modifier, picked: Boolean = false, onHold: (() -> Unit)? = null, onClick: () -> Unit) {
    val mark = shelf.mark(chat.id)
    Row(
        modifier.fillMaxWidth().background(if (picked) shade.pick else Color.Transparent)
            .combinedClickable(onLongClickLabel = "Options", onLongClick = onHold, onClick = onClick)
            .heightIn(min = 58.dp).padding(18.dp, 9.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Words(chat.title, Modifier.shimmer(mark == Mark.Works), lines = 1)
            Words(shelf.under(chat), style = type.small, color = shade.mute, lines = 1)
        }
        MarkIcon(mark)
    }
}

@Composable
fun Heading(text: String, modifier: Modifier = Modifier, color: Color = shade.mute) =
    Words(text, modifier.fillMaxWidth().padding(18.dp, 16.dp, 18.dp, 5.dp).semantics { heading() }, type.small, color, 1)
