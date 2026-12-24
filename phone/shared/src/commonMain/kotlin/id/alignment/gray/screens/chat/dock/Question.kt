package id.alignment.gray.screens.chat.dock

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.alignment.gray.ui.Field
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.text
import id.alignment.gray.wire.yes
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

@Stable
private class Asked(val questions: List<JsonObject>) {
    var at by mutableIntStateOf(0)
    var picked by mutableStateOf(emptySet<String>())
    var typed by mutableStateOf("")
    var cursor by mutableIntStateOf(-1)
    var busy by mutableStateOf(false)
    val answers = LinkedHashMap<String, List<String>>()
    val now get() = questions.getOrNull(at) ?: JsonObject(emptyMap())

    init {
        begin()
    }

    fun begin() {
        cursor = -1
        typed = ""
        picked = if (now.yes("default_all")) now.objects("options").mapNotNull { it.text("label") }.toSet() else emptySet()
    }
}

@Composable
fun Question(seat: Seat, chat: Chat, ask: Item.Ask, modifier: Modifier = Modifier) {
    val state = remember(ask.id) { Asked(ask.row.objects("questions")) }
    val question = state.now
    val options = question.objects("options")
    val multi = question.yes("multi")
    val able = !seat.wire.looking
    val typing = able && (options.isEmpty() || !question.yes("no_other"))
    val plain = options.all { it.text("description").isNullOrEmpty() && it.text("label").orEmpty().length < 60 }

    fun answer(only: String? = null) {
        val said = (if (only != null) listOf(only) else options.mapNotNull { it.text("label") }.filter { it in state.picked }) +
            listOfNotNull(state.typed.trim().ifEmpty { null })
        if (said.isEmpty() || state.busy || !able) return
        state.answers[question.text("id").orEmpty()] = said
        if (state.at < state.questions.lastIndex) {
            state.at++
            state.begin()
            return
        }
        state.busy = true
        seat.act {
            try {
                chat.answer(ask, JsonObject(state.answers.mapValues { (_, said) -> JsonArray(said.map(::JsonPrimitive)) }))
            } catch (why: Trouble) {
                state.at = 0
                state.answers.clear()
                state.begin()
                throw why
            } finally {
                state.busy = false
            }
        }
    }

    fun toggle(label: String) {
        if (!multi) return answer(label)
        state.picked = if (label in state.picked) state.picked - label else state.picked + label
    }

    fun press(key: Key): Boolean {
        val digit = digits.indexOf(key)
        when {
            digit in options.indices -> toggle(options[digit].text("label").orEmpty())
            key == Key.DirectionDown && options.isNotEmpty() -> state.cursor = (state.cursor + 1) % options.size
            key == Key.DirectionUp && options.isNotEmpty() -> state.cursor = if (state.cursor <= 0) options.lastIndex else state.cursor - 1
            key == Key.Spacebar && state.cursor in options.indices -> toggle(options[state.cursor].text("label").orEmpty())
            key == Key.Enter -> if (multi || state.cursor !in options.indices) answer() else answer(options[state.cursor].text("label"))
            else -> return false
        }
        return true
    }

    val focus = remember { FocusRequester() }
    LaunchedEffect(ask.id) { focus.requestFocus() }
    Column(
        modifier.fillMaxWidth().focusRequester(focus).onKeyEvent { able && it.type == KeyEventType.KeyDown && it.hard && press(it.key) }.focusable()
            .heightIn(max = 460.dp).verticalScroll(rememberScrollState()).padding(16.dp, 12.dp, 16.dp, 14.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        if (state.questions.size > 1) Words("Question ${state.at + 1} of ${state.questions.size}", style = type.small, color = shade.mute)
        Words(
            question.text("question").orEmpty(), Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            type.strong.copy(fontSize = 18.sp, lineHeight = 27.sp),
        )
        question.text("detail")?.takeIf { it.isNotBlank() }?.let { detail ->
            SelectionContainer {
                Words(
                    detail,
                    Modifier.fillMaxWidth().heightIn(max = 200.dp).clip(corner).background(shade.frame).verticalScroll(rememberScrollState()).padding(12.dp),
                    type.code,
                )
            }
        }
        val rows: @Composable () -> Unit = {
            options.forEachIndexed { at, option ->
                Option(option, multi, option.text("label") in state.picked, at == state.cursor, able && !state.busy, !plain) { toggle(option.text("label").orEmpty()) }
            }
        }
        if (options.isNotEmpty()) {
            if (plain) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { rows() }
            else Column(verticalArrangement = Arrangement.spacedBy(4.dp)) { rows() }
        }
        val ready = able && !state.busy && (state.picked.isNotEmpty() || state.typed.isNotBlank())
        if (typing) {
            val masked = question.yes("masked")
            Row(Modifier.fillMaxWidth().clip(corner).background(shade.frame), verticalAlignment = Alignment.CenterVertically) {
                Field(
                    state.typed, { state.typed = it }, if (options.isEmpty()) "Your answer" else "Something else", Modifier.weight(1f), single = masked,
                    keyboard = if (masked) KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password, imeAction = ImeAction.Send) else KeyboardOptions.Default,
                    actions = KeyboardActions(onSend = { answer() }),
                    mask = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                )
                IconButton(Icons.ArrowUp, "Answer", enabled = ready) { answer() }
            }
        } else if (multi && able) TextButton("Answer", Modifier.fillMaxWidth(), Tone.Main, ready) { answer() }
        if (!able) Words("This phone can only look. Answer on another device.", style = type.small, color = shade.mute)
    }
}

private val digits = listOf(Key.One, Key.Two, Key.Three, Key.Four, Key.Five, Key.Six, Key.Seven, Key.Eight, Key.Nine)

@Composable
private fun Option(option: JsonObject, multi: Boolean, on: Boolean, here: Boolean, able: Boolean, wide: Boolean, onClick: () -> Unit) = Row(
    (if (wide) Modifier.fillMaxWidth() else Modifier).heightIn(min = 48.dp).clip(corner).background(if (here) shade.pick else shade.frame)
        .then(
            if (multi) Modifier.toggleable(on, able, Role.Checkbox) { onClick() }
            else Modifier.clickable(able, role = Role.Button, onClick = onClick)
        ).padding(14.dp, 10.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    if (multi) Box(Modifier.size(18.dp).background(if (on) shade.text else shade.page), Alignment.Center) {
        if (on) Glyph(Icons.Check, color = shade.page, size = 16.dp)
    }
    Column {
        Words(option.text("label").orEmpty())
        option.text("description")?.takeIf { it.isNotBlank() }?.let { Words(it, style = type.small, color = shade.mute) }
    }
}
