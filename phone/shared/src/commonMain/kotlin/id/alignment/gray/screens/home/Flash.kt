package id.alignment.gray.screens.home

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Trouble
import kotlinx.coroutines.delay

object Flash {
    private data class Said(val text: String, val bad: Boolean, val n: Int)

    private var said by mutableStateOf<Said?>(null)
    private var count = 0

    fun show(text: String) {
        said = Said(text, false, ++count)
    }

    fun fail(text: String?) {
        said = Said(text?.ifBlank { null } ?: "That did not work.", true, ++count)
    }

    @Composable
    fun Show() {
        val now = said ?: return
        LaunchedEffect(now) {
            delay(if (now.bad) 6000 else 1500)
            if (said === now) said = null
        }
        Box(Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing).padding(14.dp, 58.dp), Alignment.TopCenter) {
            Row(
                Modifier.clip(corner).background(shade.frame).border(1.dp, if (now.bad) shade.del else shade.line, corner)
                    .clickable(onClickLabel = "Dismiss") { said = null }.padding(12.dp, 9.dp)
                    .semantics { liveRegion = LiveRegionMode.Polite },
                Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
            ) {
                Glyph(if (now.bad) Icons.Warning else Icons.Check, color = if (now.bad) shade.del else shade.text, size = 16.dp)
                Words(now.text, color = if (now.bad) shade.del else shade.text, style = type.small, lines = 6)
            }
        }
    }
}

suspend fun trying(act: suspend () -> Unit) = try {
    act()
} catch (why: Trouble) {
    Flash.fail(why.message)
}
