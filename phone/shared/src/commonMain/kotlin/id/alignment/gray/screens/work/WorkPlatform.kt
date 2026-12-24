package id.alignment.gray.screens.work

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import id.alignment.gray.Back
import id.alignment.gray.screens.home.Tab
import id.alignment.gray.ui.type

enum class Press { Enter, Back, Tab, Escape, Up, Down, Left, Right, Home, End, PageUp, PageDown, Insert, Delete, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12 }

interface Keys {
    fun type(text: String)
    fun compose(text: String)
    fun erase(count: Int)
    fun press(key: Press, ctrl: Boolean, alt: Boolean, shift: Boolean)
    fun chord(char: Char, ctrl: Boolean, alt: Boolean, shift: Boolean)
}

class Board {
    var show: () -> Unit = {}
    var hide: () -> Unit = {}
}

@Composable
expect fun Typing(board: Board, keys: Keys, modifier: Modifier)
