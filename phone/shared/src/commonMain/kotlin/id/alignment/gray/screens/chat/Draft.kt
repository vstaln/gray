package id.alignment.gray.screens.chat

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.mutableStateListOf

class Draft {
    val input = TextFieldState()
    var text: String
        get() = input.text.toString()
        set(new) = input.setTextAndPlaceCursorAtEnd(new)
    val files = mutableStateListOf<String>()
    val notes = mutableStateListOf<Note>()

    fun add(more: String) {
        text = if (text.isBlank()) more else "${text.trimEnd()}\n\n$more"
    }

    fun token(): Int? {
        val end = input.selection.max
        val start = input.text.subSequence(0, end).indexOfLast { it.isWhitespace() } + 1
        return start.takeIf { it < end && input.text[it] == '@' }
    }
}
