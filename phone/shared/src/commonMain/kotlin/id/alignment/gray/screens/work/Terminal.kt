package id.alignment.gray.screens.work

import androidx.compose.animation.core.AnimationState
import androidx.compose.animation.core.animateDecay
import androidx.compose.animation.splineBasedDecay
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import id.alignment.gray.Back
import id.alignment.gray.screens.chat.Draft
import id.alignment.gray.screens.chat.fence
import id.alignment.gray.screens.connection
import id.alignment.gray.screens.home.Flash
import id.alignment.gray.screens.home.Tab
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.whom
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.row
import id.alignment.gray.wire.with
import kotlin.math.floor
import kotlin.math.roundToInt
import kotlin.time.TimeSource
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.add

private val PAD = 12.dp

private class Hands(private val term: Term, private val clip: () -> String?, private val copy: () -> Unit) : Keys {
    var ctrl by mutableStateOf(false)
    var alt by mutableStateOf(false)
    var typing by mutableStateOf("")

    fun paste() {
        clip()?.takeIf { it.isNotEmpty() }?.let(term::paste)
    }

    private fun loose() {
        ctrl = false
        alt = false
    }

    override fun type(text: String) {
        if (text.isEmpty()) return
        if (text.length == 1 && (ctrl || alt)) return chord(text[0], false, false, false)
        loose()
        term.type(text.replace("\r\n", "\r").replace('\n', '\r'))
    }

    override fun compose(text: String) {
        typing = text
    }

    override fun erase(count: Int) = repeat(count.coerceIn(0, 200)) { press(Press.Back, false, false, false) }

    override fun press(key: Press, ctrl: Boolean, alt: Boolean, shift: Boolean) {
        val page = (term.frame?.rows?.size ?: 2) - 1
        when {
            shift && key == Press.PageUp -> term.scroll(page)
            shift && key == Press.PageDown -> term.scroll(-page)
            shift && key == Press.Home -> term.scroll(1 shl 20)
            shift && key == Press.End -> term.scroll(-(1 shl 20))
            shift && key == Press.Insert -> paste()
            else -> term.press(key, ctrl || this.ctrl, alt || this.alt, shift)
        }
        loose()
    }

    override fun chord(char: Char, ctrl: Boolean, alt: Boolean, shift: Boolean) {
        val held = ctrl || this.ctrl
        when {
            held && shift && char.lowercaseChar() == 'c' -> copy()
            held && shift && char.lowercaseChar() == 'v' -> paste()
            else -> term.type(encode(char, held, alt || this.alt))
        }
        loose()
    }
}

class TerminalScreen(private val wire: Wire, private val cwd: String, private val draft: Draft?, private val typed: String? = null) : Screen() {
    private val term by lazy { Shells.of(wire, cwd, draft, typed) }

    override fun gone() {
        if (!wire.looking) term.rest()
    }

    @Composable
    override fun Show() = Column(Modifier.fillMaxSize().background(shade.page)) {
        if (wire.looking) {
            val nav = nav
            Bar("Terminal", nav::back)
            Empty("This phone can only look at chats")
        } else Live()
    }

    @Composable
    private fun ColumnScope.Live() {
        val nav = nav
        val shade = shade
        val clip = LocalClipboardManager.current
        val scope = rememberCoroutineScope()
        val board = remember { Board() }
        fun copy() {
            scope.launch {
                val text = term.picked() ?: return@launch
                clip.setText(AnnotatedString(text))
                term.unpick()
                Flash.show("Copied")
            }
        }
        val hands = remember { Hands(term, { clip.getText()?.text }, ::copy) }
        val picked by remember { derivedStateOf { term.frame?.start != null } }
        val inks = shade.text.toArgb() and 0xffffff to (shade.page.toArgb() and 0xffffff)
        LaunchedEffect(inks) { term.colors(inks.first, inks.second) }
        LaunchedEffect(wire.ready) { if (wire.ready) term.join() }
        LaunchedEffect(term.over) { if (term.over) nav.drop(this@TerminalScreen) }
        DisposableEffect(Unit) { onDispose { board.hide() } }
        Back(picked) { term.unpick() }

        Bar("Terminal", nav::back, connection(wire) ?: cwd.trimEnd('/').substringAfterLast('/')) {
            IconButton(Icons.Close, "Close the terminal", enabled = wire.ready) { term.close() }
        }
        Column(Modifier.weight(1f).imePadding().navigationBarsPadding()) {
            Box(Modifier.weight(1f).fillMaxWidth()) {
                Typing(board, hands, Modifier.size(1.dp).align(Alignment.BottomStart))
                Glass(board, hands)
                val why = term.trouble
                when {
                    why != null -> Empty(why, modifier = Modifier.background(shade.page)) { TextButton("Try again") { term.join() } }
                    !term.live -> Empty(if (wire.ready) "Starting the shell" else "Connecting to ${wire.whom}")
                }
            }
            if (picked) Row(Modifier.fillMaxWidth().background(shade.frame), verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
                    TextButton("Copy", tone = Tone.Quiet) { copy() }
                    TextButton("Paste", tone = Tone.Quiet) { term.unpick(); hands.paste() }
                    if (draft != null) TextButton("Add to message", tone = Tone.Quiet) {
                        scope.launch {
                            val text = term.picked() ?: return@launch
                            val fence = fence(text)
                            draft.add("$fence\n$text\n$fence")
                            term.unpick()
                            Flash.show("Added to your message")
                        }
                    }
                }
                IconButton(Icons.Close, "Clear the selection") { term.unpick() }
            }
            KeyRow(hands)
        }
    }

    @Composable
    private fun Glass(board: Board, hands: Hands) {
        val shade = shade
        val style = type.code.copy(lineHeight = TextUnit.Unspecified, fontFeatureSettings = "liga 0, calt 0")
        val measure = rememberTextMeasurer(0)
        val density = LocalDensity.current
        val scope = rememberCoroutineScope()
        val touch = LocalHapticFeedback.current
        val paper = remember(style, shade, density) { Paper(measure, style, shade, with(density) { style.fontSize.toPx() }) }
        val pad = with(density) { PAD.toPx() }
        var room by remember { mutableStateOf(IntSize.Zero) }
        var spoken by remember { mutableStateOf("") }
        val focused = WindowInsets.ime.getBottom(density) > 0
        LaunchedEffect(room, paper) {
            if (room == IntSize.Zero) return@LaunchedEffect
            delay(80)
            term.size(((room.width - pad * 2) / paper.wide).toInt(), ((room.height - pad * 2) / paper.high).toInt())
        }
        LaunchedEffect(Unit) { snapshotFlow { term.frame }.collectLatest { delay(500); spoken = term.read() } }
        Canvas(
            Modifier.fillMaxSize().clipToBounds().onSizeChanged { room = it }
                .semantics {
                    contentDescription = "Terminal. $spoken"
                    onClick("Type") { board.show(); true }
                }
                .pointerInput(paper) {
                    fun col(at: Offset) = ((at.x - pad) / paper.wide).toInt().coerceIn(0, maxOf(0, (term.frame?.cols ?: 1) - 1))
                    fun row(at: Offset) = floor((at.y - pad) / paper.high).toInt().coerceIn(0, maxOf(0, (term.frame?.rows?.size ?: 1) - 1))
                    fun edge(at: Offset) = ((at.x - pad) / paper.wide).roundToInt()
                    var coast: Job? = null
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        val moving = coast?.isActive == true
                        coast?.cancel()
                        val head = held(term.frame, down.position, paper, pad, 26.dp.toPx())
                        if (head != null) {
                            term.hold(head)
                            return@awaitEachGesture drag(down.id, Offset(0f, -paper.high / 2), size.height) { at, by -> term.stretch(edge(at), row(at), by) }
                        }
                        var last = down.position
                        var moved = false
                        val up = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                            while (true) {
                                val change = awaitPointerEvent().changes.find { it.id == down.id } ?: return@withTimeoutOrNull true
                                last = change.position
                                if (!change.pressed) return@withTimeoutOrNull true
                                if ((last - down.position).getDistance() > viewConfiguration.touchSlop) {
                                    moved = true
                                    return@withTimeoutOrNull false
                                }
                            }
                            true
                        }
                        when {
                            moved -> {
                                val speed = VelocityTracker()
                                var rest = last.y - down.position.y
                                fun step(by: Float, at: Offset) {
                                    rest += by
                                    val lines = (rest / paper.high).toInt()
                                    if (lines == 0) return
                                    rest -= lines * paper.high
                                    term.wheel(lines, col(at), row(at))
                                }
                                while (true) {
                                    val change = awaitPointerEvent().changes.find { it.id == down.id } ?: break
                                    speed.addPosition(change.uptimeMillis, change.position)
                                    step(change.position.y - last.y, change.position)
                                    last = change.position
                                    change.consume()
                                    if (!change.pressed) break
                                }
                                val pace = speed.calculateVelocity().y
                                if (term.frame?.inside == false) coast = scope.launch {
                                    var was = 0f
                                    AnimationState(0f, pace).animateDecay(splineBasedDecay(this@pointerInput)) {
                                        step(value - was, last)
                                        was = value
                                    }
                                }
                            }
                            up == null -> {
                                touch.performHapticFeedback(HapticFeedbackType.LongPress)
                                term.pick(col(last), row(last))
                                val from = last
                                drag(down.id, Offset.Zero, size.height) { at, by ->
                                    if (by != 0 || (at - from).getDistance() > viewConfiguration.touchSlop) term.stretch(edge(at), row(at), by)
                                }
                            }
                            !moving -> {
                                if (term.frame?.start != null) term.unpick()
                                else {
                                    if (term.frame?.clicks == true) term.click(col(last), row(last))
                                    board.show()
                                }
                            }
                        }
                    }
                },
        ) {
            val frame = term.frame ?: return@Canvas
            with(paper) { paint(frame, focused, hands.typing, pad) }
            ends(frame, paper, pad).forEach { (_, at) ->
                drawLine(shade.accent, at.copy(y = at.y - paper.high), at, 2.dp.toPx())
                drawCircle(shade.accent, 6.dp.toPx(), at.copy(y = at.y + 5.dp.toPx()))
            }
        }
    }
}

private fun ends(frame: Frame, paper: Paper, pad: Float): List<Pair<Boolean, Offset>> =
    listOf(true to frame.start, false to frame.end).mapNotNull { (head, spot) ->
        val row = (spot ?: return@mapNotNull null).line - frame.first
        if (row !in frame.rows.indices) null else head to Offset(pad + spot.col * paper.wide, pad + (row + 1) * paper.high)
    }

private fun held(frame: Frame?, at: Offset, paper: Paper, pad: Float, near: Float) =
    frame?.let { ends(it, paper, pad) }.orEmpty().map { it.first to (it.second - at).getDistance() }.filter { it.second < near }.minByOrNull { it.second }?.first

private suspend fun AwaitPointerEventScope.drag(id: PointerId, shift: Offset, high: Int, act: (Offset, Int) -> Unit) {
    var last: Offset? = null
    while (true) {
        val event = withTimeoutOrNull(60) { awaitPointerEvent() }
        if (event != null) {
            val change = event.changes.find { it.id == id } ?: return
            change.consume()
            if (!change.pressed) return
            last = change.position
        }
        val at = last ?: continue
        val by = if (event != null) 0 else if (at.y < 0) 1 else if (at.y > high) -1 else 0
        if (event != null || by != 0) act(at + shift, by)
    }
}

@Composable
private fun KeyRow(hands: Hands) = Row(Modifier.fillMaxWidth().background(shade.frame).horizontalScroll(rememberScrollState())) {
    KeyCap("Esc", "Escape") { hands.press(Press.Escape, false, false, false) }
    KeyCap("Tab", "Tab") { hands.press(Press.Tab, false, false, false) }
    KeyCap("Ctrl", "Control", on = hands.ctrl) { hands.ctrl = !hands.ctrl }
    KeyCap("Alt", "Alt", on = hands.alt) { hands.alt = !hands.alt }
    KeyCap("←", "Left", true) { hands.press(Press.Left, false, false, false) }
    KeyCap("↑", "Up", true) { hands.press(Press.Up, false, false, false) }
    KeyCap("↓", "Down", true) { hands.press(Press.Down, false, false, false) }
    KeyCap("→", "Right", true) { hands.press(Press.Right, false, false, false) }
    KeyCap("Home", "Home") { hands.press(Press.Home, false, false, false) }
    KeyCap("End", "End") { hands.press(Press.End, false, false, false) }
    KeyCap("PgUp", "Page up", true) { hands.press(Press.PageUp, false, false, false) }
    KeyCap("PgDn", "Page down", true) { hands.press(Press.PageDown, false, false, false) }
    KeyCap("Paste", "Paste") { hands.paste() }
}

@Composable
private fun KeyCap(text: String, label: String, repeats: Boolean = false, on: Boolean? = null, act: () -> Unit) {
    val now by rememberUpdatedState(act)
    val scope = rememberCoroutineScope()
    Box(
        Modifier.background(if (on == true) shade.pick else Color.Transparent).pointerInput(repeats) {
            detectTapGestures(onPress = {
                val job = if (repeats) scope.launch { delay(400); while (true) { now(); delay(60) } } else null
                val began = TimeSource.Monotonic.markNow()
                val up = tryAwaitRelease()
                job?.cancel()
                if (up && (!repeats || began.elapsedNow().inWholeMilliseconds < 400)) now()
            })
        }.semantics(true) {
            contentDescription = label
            role = Role.Button
            on?.let { stateDescription = if (it) "On" else "Off" }
            onClick { now(); true }
        }.defaultMinSize(48.dp, 48.dp).padding(horizontal = 12.dp),
        Alignment.Center,
    ) { Words(text, Modifier.clearAndSetSemantics {}, type.small, if (on == true) shade.accentText else shade.text, 1) }
}
