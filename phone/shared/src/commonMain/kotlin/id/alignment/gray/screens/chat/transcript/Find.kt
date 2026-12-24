package id.alignment.gray.screens.chat.transcript

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import id.alignment.gray.Back
import id.alignment.gray.ui.Field
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Shade
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.text
import id.alignment.gray.wire.yes
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.withContext

class Hit(val row: String, val item: String, val turn: String, val group: String?, val count: Int)

@Immutable
data class Lit(val query: String, val at: Int) {
    fun after(text: String) = if (at < 0) this else matches(text, query).size.let { if (at < it) Lit(query, -1) else Lit(query, at - it) }
}

@Stable
class Find {
    var query by mutableStateOf("")
    var hits by mutableStateOf<List<Hit>>(emptyList())
    var at by mutableIntStateOf(0)
    val total get() = hits.sumOf { it.count }
    val here: Pair<Hit, Int>?
        get() {
            var left = at
            for (hit in hits) {
                if (left < hit.count) return hit to left
                left -= hit.count
            }
            return null
        }

    fun step(by: Int) {
        if (total > 0) at = (at + by).mod(total)
    }

    fun lit(row: String): Lit? {
        if (query.isBlank()) return null
        val (hit, n) = here ?: return Lit(query, -1)
        return Lit(query, if (hit.row == row) n else -1)
    }

    suspend fun search(turns: List<Turn>) {
        val query = query
        val found = withContext(Dispatchers.Default) { if (query.isBlank()) emptyList() else turns.flatMap { seek(it, query) } }
        val fresh = hits.isEmpty()
        hits = found
        if (fresh || at >= total) at = maxOf(0, total - 1)
    }
}

fun matches(text: String, query: String): List<Int> {
    if (query.isBlank()) return emptyList()
    val out = ArrayList<Int>()
    var at = text.indexOf(query, ignoreCase = true)
    while (at >= 0) {
        out += at
        at = text.indexOf(query, at + query.length, ignoreCase = true)
    }
    return out
}

fun lit(text: AnnotatedString, lit: Lit?, shade: Shade): AnnotatedString {
    val found = if (lit == null) emptyList() else matches(text.text, lit.query)
    if (lit == null || found.isEmpty()) return text
    return buildAnnotatedString {
        append(text)
        found.forEachIndexed { n, at ->
            addStyle(SpanStyle(background = shade.warn.copy(alpha = if (n == lit.at) 0.6f else 0.22f)), at, at + lit.query.length)
        }
    }
}

private fun seek(turn: Turn, query: String): List<Hit> {
    val groups = turn.groups().flatMap { group -> group.map { it.key to "g${group[0].key}" } }.toMap()
    fun marked(piece: String) = Parsed.of(piece).sumOf { block -> block.texts().sumOf { matches(it, query).size } }
    return turn.items.flatMap { item ->
        fun hit(count: Int, row: String = item.key) = if (count == 0) null else Hit(row, item.key, turn.key, groups[item.key], count)
        fun spread(text: String) = pieces(text).mapIndexedNotNull { n, piece -> hit(marked(piece), "${item.key}/$n") }
        when (item) {
            is Item.User -> listOfNotNull(hit(matches(item.text, query).size))
            is Item.Text -> spread(item.text)
            is Item.Thinking -> if (item.key in groups) spread(item.text) else emptyList()
            is Item.Note -> if (item.level == "divider") emptyList() else listOfNotNull(hit(matches(item.text, query).size))
            is Item.Fold -> item.row.text("text").orEmpty().let {
                if (item.row.yes("event")) listOfNotNull(hit(matches(it, query).size, "b${item.key}")) else spread(it)
            }
            is Item.Tool -> if (item.key !in groups) emptyList() else turn.faces.getValue(item.key).let { face ->
                val asked = if (face.asks()) matches(face.input, query).size else 0
                listOfNotNull(hit(asked + matches(face.output, query).size, "b${item.key}"))
            }
            else -> emptyList()
        }
    }
}

@Composable
fun FindBar(find: Find, turns: () -> List<Turn>, onClose: () -> Unit) {
    val focus = remember { FocusRequester() }
    Back(true, onClose)
    LaunchedEffect(Unit) { focus.requestFocus() }
    LaunchedEffect(find.query) {
        delay(120)
        snapshotFlow(turns).conflate().collect {
            find.search(it)
            delay(300)
        }
    }
    val total = find.total
    Row(Modifier.fillMaxWidth().background(shade.frame).padding(start = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Field(
            find.query, { find.query = it; find.hits = emptyList() }, "Find", Modifier.weight(1f).focusRequester(focus),
            keyboard = KeyboardOptions(imeAction = ImeAction.Search), actions = KeyboardActions(onSearch = { find.step(-1) }),
        )
        if (find.query.isNotBlank()) Words(
            if (total == 0) "No results" else "${find.at + 1} of $total", Modifier.padding(horizontal = 6.dp), type.small, shade.mute, 1,
        )
        IconButton(Icons.ArrowUp, "Previous", enabled = total > 0) { find.step(-1) }
        IconButton(Icons.ArrowDown, "Next", enabled = total > 0) { find.step(1) }
        IconButton(Icons.Close, "Close", onClick = onClose)
    }
}
