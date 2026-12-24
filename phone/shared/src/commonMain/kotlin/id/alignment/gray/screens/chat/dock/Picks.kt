package id.alignment.gray.screens.chat.dock

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import id.alignment.gray.ui.Field
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class Pick(
    val title: String, val under: String? = null, val icon: ImageVector? = null, val on: Boolean = false,
    val key: String = "$title $under", val find: String = title, val hold: (() -> Unit)? = null, val act: () -> Unit,
)

fun score(text: String, words: List<String>): Int? {
    val low = text.lowercase()
    val tail = low.lastIndexOf('/') + 1
    var total = 0
    for (word in words) {
        val at = low.indexOf(word, tail).takeIf { it >= 0 } ?: low.indexOf(word)
        if (at < 0) {
            var from = 0
            for (c in word) {
                from = low.indexOf(c, from) + 1
                if (from == 0) return null
            }
            total += 400
            continue
        }
        total += minOf(at, 60)
        if (at > 0 && low[at - 1].isLetterOrDigit()) total += 80
        if (at < tail) total += 20
    }
    return total * 1000 + minOf(text.length, 999)
}

fun <T> ranked(rows: List<T>, query: String, most: Int = 200, text: (T) -> String): List<T> {
    val words = query.lowercase().split(' ', '\t', '\n').filter { it.isNotEmpty() }
    if (words.isEmpty()) return rows.take(most)
    val found = rows.mapNotNull { row -> score(text(row), words)?.let { row to it } }.sortedBy { it.second }
    val close = found.filter { it.second < 400_000 }
    return close.ifEmpty { found }.take(most).map { it.first }
}

@Composable
fun ColumnScope.Picks(
    hint: String, rows: List<Pick>?, loading: String, none: String = "Nothing matches", search: String = "",
    onSearch: ((String) -> Unit)? = null, most: Int = 200, head: @Composable () -> Unit = {},
) {
    var typed by remember { mutableStateOf(search) }
    var shown by remember { mutableStateOf<List<Pick>?>(null) }
    LaunchedEffect(typed, rows) {
        shown = rows?.let { all -> withContext(Dispatchers.Default) { ranked(all, typed, if (typed.isBlank()) 1000 else most) { it.find } } }
    }
    Field(typed, { typed = it; onSearch?.invoke(it) }, hint, Modifier.fillMaxWidth().padding(14.dp, 4.dp, 14.dp, 8.dp), back = shade.page)
    head()
    val list = shown
    when {
        rows == null || list == null -> Busy(loading)
        list.isEmpty() -> Words(if (rows.isEmpty()) none else "Nothing matches", Modifier.padding(18.dp, 16.dp), color = shade.mute)
        else -> LazyColumn(Modifier.weight(1f, false)) {
            items(list, { it.key }) { row ->
                ListRow(
                    row.title, Modifier.semantics { selected = row.on }, row.under, row.icon, onHold = row.hold,
                    end = { if (row.on) Glyph(Icons.Check) }, onClick = row.act,
                )
            }
        }
    }
}

@Composable
fun Busy(text: String, modifier: Modifier = Modifier) = Row(
    modifier.fillMaxWidth().padding(18.dp, 16.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    CircularProgressIndicator(Modifier.size(16.dp), shade.mute, 1.7.dp, Color.Transparent)
    Words(text, color = shade.mute)
}

@Composable
fun Heading(text: String) = Words(text, Modifier.padding(18.dp, 4.dp, 18.dp, 10.dp).semantics { heading() }, type.title)

@Composable
fun Chip(label: String, modifier: Modifier = Modifier, icon: ImageVector? = null, on: Boolean = false, onClick: () -> Unit) = Row(
    modifier.heightIn(min = 48.dp).clip(corner).background(if (on) shade.pick else Color.Transparent)
        .clickable(role = Role.Button, onClick = onClick).padding(horizontal = 10.dp),
    Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
) {
    icon?.let { Glyph(it, color = shade.mute, size = 16.dp) }
    Words(label, Modifier.weight(1f, false), type.small, if (on) shade.text else shade.mute, 1)
}
