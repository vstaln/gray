package id.alignment.gray.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

val corner = RoundedCornerShape(4.dp)

@Composable
fun Words(
    text: String, modifier: Modifier = Modifier, style: TextStyle = type.body, color: Color = shade.text,
    lines: Int = Int.MAX_VALUE,
) = BasicText(text, modifier, style.copy(color = color), maxLines = lines, overflow = TextOverflow.Ellipsis)

@Composable
fun Glyph(icon: ImageVector, modifier: Modifier = Modifier, color: Color = shade.text, size: Dp = 20.dp) =
    Icon(icon, null, modifier.size(size), color)

@Composable
fun IconButton(
    icon: ImageVector, label: String, modifier: Modifier = Modifier, color: Color = shade.text, enabled: Boolean = true,
    onClick: () -> Unit,
) = Box(
    modifier.size(48.dp).clip(corner).clickable(enabled, label, Role.Button, onClick = onClick)
        .semantics { contentDescription = label }.alpha(if (enabled) 1f else 0.4f),
    Alignment.Center,
) { Glyph(icon, color = color) }

enum class Tone { Main, Plain, Quiet, Danger }

@Composable
fun TextButton(
    label: String, modifier: Modifier = Modifier, tone: Tone = Tone.Plain, enabled: Boolean = true, onClick: () -> Unit,
) {
    val s = shade
    val (back, ink) = when (tone) {
        Tone.Main -> s.text to s.page
        Tone.Plain -> s.frame to s.text
        Tone.Quiet -> Color.Transparent to s.text
        Tone.Danger -> s.frame to s.del
    }
    Box(
        modifier.defaultMinSize(minHeight = 48.dp).alpha(if (enabled) 1f else 0.4f).clip(corner).background(back)
            .clickable(enabled, role = Role.Button, onClick = onClick).padding(horizontal = 18.dp, vertical = 10.dp),
        Alignment.Center,
    ) { Words(label, style = type.strong, color = ink, lines = 1) }
}

@Composable
fun Bar(title: String, back: (() -> Unit)? = null, under: String? = null, actions: @Composable RowScope.() -> Unit = {}) = Row(
    Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
        .heightIn(min = 56.dp).padding(horizontal = 4.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    if (back != null) IconButton(Icons.ChevronLeft, "Back", onClick = back) else Spacer(Modifier.width(14.dp))
    Column(Modifier.weight(1f).padding(end = 8.dp)) {
        Words(title, style = type.title, lines = 1)
        if (!under.isNullOrEmpty()) Words(under, style = type.small, color = shade.mute, lines = 1)
    }
    actions()
}

@Composable
fun ListRow(
    title: String, modifier: Modifier = Modifier, under: String? = null, icon: ImageVector? = null,
    tint: Color = shade.mute, picked: Boolean = false, onHold: (() -> Unit)? = null,
    end: @Composable RowScope.() -> Unit = {}, onClick: () -> Unit,
) = Row(
    modifier.fillMaxWidth().background(if (picked) shade.pick else Color.Transparent)
        .combinedClickable(onLongClick = onHold, onClick = onClick).heightIn(min = 52.dp)
        .padding(horizontal = 18.dp, vertical = 9.dp),
    Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
) {
    icon?.let { Glyph(it, color = tint) }
    Column(Modifier.weight(1f)) {
        Words(title, lines = 1)
        if (!under.isNullOrEmpty()) Words(under, style = type.small, color = shade.mute, lines = 1)
    }
    end()
}

@Composable
fun Field(
    value: String, onChange: (String) -> Unit, hint: String, modifier: Modifier = Modifier, single: Boolean = true,
    style: TextStyle = type.body, back: Color = shade.frame, padding: PaddingValues = PaddingValues(14.dp, 12.dp),
    keyboard: KeyboardOptions = KeyboardOptions.Default, actions: KeyboardActions = KeyboardActions.Default,
    mask: VisualTransformation = VisualTransformation.None,
) = BasicTextField(
    value, onChange, modifier.semantics { contentDescription = hint }, singleLine = single,
    textStyle = style.copy(color = shade.text), cursorBrush = SolidColor(shade.accent), keyboardOptions = keyboard,
    keyboardActions = actions, visualTransformation = mask,
    decorationBox = { inner ->
        Box(Modifier.clip(corner).background(back).padding(padding), Alignment.CenterStart) {
            if (value.isEmpty()) Words(hint, style = style, color = shade.mute, lines = 1)
            inner()
        }
    },
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Sheet(onClose: () -> Unit, full: Boolean = false, content: @Composable ColumnScope.() -> Unit) = ModalBottomSheet(
    onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = full),
    shape = RoundedCornerShape(topStart = 10.dp, topEnd = 10.dp), containerColor = shade.frame, contentColor = shade.text,
    content = content,
)

@Composable
fun Empty(title: String, under: String? = null, modifier: Modifier = Modifier, more: @Composable ColumnScope.() -> Unit = {}) = Column(
    modifier.fillMaxWidth().padding(32.dp), Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally,
) {
    Words(title, style = type.title)
    under?.let { Words(it, style = type.body.copy(textAlign = androidx.compose.ui.text.style.TextAlign.Center), color = shade.mute) }
    more()
}
