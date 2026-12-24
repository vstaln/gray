package id.alignment.gray.screens.work

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.BasicText
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import id.alignment.gray.screens.chat.Draft
import id.alignment.gray.screens.connection
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.whom
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.long
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.text
import id.alignment.gray.wire.yes
import kotlinx.coroutines.launch
import kotlinx.serialization.json.add
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

@Immutable
private data class Leaf(val path: String, val name: String, val depth: Int, val folder: Boolean)

class FilesScreen(private val wire: Wire, private val cwd: String, private val draft: Draft?) : Screen() {
    private var leaves by mutableStateOf<List<Leaf>?>(null)
    private var open by mutableStateOf(emptySet<String>())
    private var trouble by mutableStateOf<String?>(null)
    private val list = LazyListState()

    private suspend fun load() = try {
        val said = wire.serve("files") { put("cwd", cwd); putJsonArray("open") { open.forEach { add(it) } } }
        leaves = said.objects("files").map { Leaf(it.text("path").orEmpty(), it.text("name").orEmpty(), it.long("depth")?.toInt() ?: 0, it.yes("folder")) }
        trouble = null
    } catch (why: Trouble) {
        trouble = why.message
    }

    @OptIn(ExperimentalMaterial3Api::class)
    @Composable
    override fun Show() {
        val nav = nav
        val scope = rememberCoroutineScope()
        var pulled by remember { mutableStateOf(false) }
        LaunchedEffect(open, wire.ready) { if (wire.ready && !wire.looking) load() }
        val folder = cwd.trimEnd('/').substringAfterLast('/').ifEmpty { "/" }
        Column(Modifier.fillMaxSize().background(shade.page)) {
            Bar("Files in $folder", nav::back, connection(wire))
            val now = leaves
            val why = trouble
            when {
                wire.looking -> Empty("This phone can only look at chats")
                now == null && why != null && wire.ready -> Empty("The files could not be read", why) { TextButton("Try again") { scope.launch { load() } } }
                now == null -> Empty(if (wire.ready) "Loading files" else "Connecting to ${wire.whom}")
                else -> PullToRefreshBox(pulled, { pulled = true; scope.launch { load(); pulled = false } }) {
                    LazyColumn(Modifier.fillMaxSize(), list, WindowInsets.navigationBars.asPaddingValues()) {
                        if (now.isEmpty()) item { Empty("This folder is empty") }
                        items(now, { it.path }) { leaf ->
                            val on = leaf.path in open
                            Row(
                                Modifier.animateItem().fillMaxWidth().clickable {
                                    if (!leaf.folder) nav.push(FileScreen(wire, cwd, leaf.path, null, draft))
                                    else {
                                        if (on) leaves = now.filter { !it.path.startsWith("${leaf.path}/") }
                                        open = if (on) open - leaf.path else open + leaf.path
                                    }
                                }.heightIn(min = 48.dp).padding(start = 18.dp + 14.dp * minOf(leaf.depth, 12), end = 18.dp)
                                    .semantics { if (leaf.folder) stateDescription = if (on) "Open" else "Folded" },
                                Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                            ) {
                                Glyph(if (!leaf.folder) Icons.File else if (on) Icons.FolderOpen else Icons.Folder, color = shade.mute)
                                BasicText(
                                    leaf.name, Modifier.weight(1f), type.body.copy(color = shade.text),
                                    overflow = TextOverflow.MiddleEllipsis, maxLines = 1, softWrap = false,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}
