package id.alignment.gray.screens.work

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import id.alignment.gray.App
import id.alignment.gray.screens.home.Flash
import id.alignment.gray.screens.home.Mark
import id.alignment.gray.screens.home.Shelf
import id.alignment.gray.screens.home.match
import id.alignment.gray.screens.home.trying
import id.alignment.gray.ui.Field
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Sheet
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.shade
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.Wire
import kotlinx.coroutines.launch

@Immutable
private data class Twig(val name: String, val place: String?)

private fun cured(err: String) = err.trim().removePrefix("error: ").removePrefix("fatal: ").ifEmpty { "Git could not do this" }

@Composable
fun BranchSheet(wire: Wire, cwd: String, branch: String?, onFolder: (String) -> Unit, onSwitched: () -> Unit, onClose: () -> Unit) = Sheet(onClose, true) {
    var all by remember { mutableStateOf<List<Twig>?>(null) }
    var top by remember { mutableStateOf<String?>(null) }
    var trouble by remember { mutableStateOf<String?>(null) }
    var text by remember { mutableStateOf("") }
    val shelf = Shelf.of(wire)
    LaunchedEffect(wire.ready) {
        if (!wire.ready) return@LaunchedEffect
        try {
            val ran = wire.run(null, "git", "-C", cwd, "for-each-ref", "--sort=-committerdate", "--format=%(refname:short)%09%(worktreepath)", "refs/heads")
            if (!ran.ok) throw Trouble(cured(ran.err))
            top = wire.run(null, "git", "-C", cwd, "rev-parse", "--show-toplevel").out.trim()
            all = ran.out.lineSequence().filter { it.isNotBlank() }.map { Twig(it.substringBefore('\t'), it.substringAfter('\t', "").ifEmpty { null }) }
                .sortedByDescending { it.name == branch }.toList()
        } catch (why: Trouble) {
            trouble = why.message
        }
    }
    fun pick(name: String, create: Boolean) {
        val busy = shelf.chats.orEmpty().any { it.cwd?.trimEnd('/') == cwd.trimEnd('/') && shelf.mark(it.id).let { m -> m == Mark.Works || m == Mark.Asks } }
        onClose()
        if (busy) return Flash.fail("A chat is working in this folder. Switch when it is done.")
        App.scope.launch {
            trying {
                val argv = listOfNotNull("git", "-C", cwd, "switch", "--no-guess", "--create".takeIf { create }, name)
                val ran = wire.run(null, *argv.toTypedArray())
                if (!ran.ok) throw Trouble(cured(ran.err))
                onSwitched()
            }
        }
    }
    val typed = text.trim().split(Regex("\\s+")).joinToString("-")
    Column(Modifier.navigationBarsPadding().imePadding()) {
        Field(text, { text = it }, "Branch", Modifier.fillMaxWidth().padding(14.dp, 0.dp, 14.dp, 8.dp), back = shade.page, keyboard = KeyboardOptions(autoCorrectEnabled = false))
        val now = all
        val shown = match(now.orEmpty(), text, { it.name })
        LazyColumn {
            if (now == null) item { Words(trouble ?: "Loading branches", Modifier.padding(18.dp, 14.dp), color = if (trouble == null) shade.mute else shade.del) }
            items(shown, { it.name }) { twig ->
                val away = twig.place?.takeIf { it != top }
                ListRow(twig.name, Modifier.semantics { selected = twig.name == branch }, under = away, icon = Icons.Branch, end = {
                    if (twig.name == branch) Glyph(Icons.Check)
                }) {
                    when {
                        twig.name == branch -> onClose()
                        away != null -> { onClose(); onFolder(away) }
                        else -> pick(twig.name, false)
                    }
                }
            }
            if (typed.isNotEmpty() && now != null && now.none { it.name == typed }) item {
                ListRow("Create $typed", icon = Icons.Plus) { pick(typed, true) }
            }
        }
    }
}
