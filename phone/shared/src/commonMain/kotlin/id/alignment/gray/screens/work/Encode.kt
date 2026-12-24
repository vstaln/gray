package id.alignment.gray.screens.work

import id.alignment.gray.Back
import id.alignment.gray.screens.home.Tab
import id.alignment.gray.wire.number
import kotlinx.coroutines.flow.first

fun encode(key: Press, ctrl: Boolean, alt: Boolean, shift: Boolean, app: Boolean): String {
    val code = 1 + (if (shift) 1 else 0) + (if (alt) 2 else 0) + if (ctrl) 4 else 0
    fun letter(c: Char) = when {
        code > 1 -> "\u001b[1;$code$c"
        app -> "\u001bO$c"
        else -> "\u001b[$c"
    }
    fun number(n: Int) = if (code > 1) "\u001b[$n;$code~" else "\u001b[$n~"
    fun first(c: Char) = if (code > 1) "\u001b[1;$code$c" else "\u001bO$c"
    val lead = if (alt) "\u001b" else ""
    return when (key) {
        Press.Enter -> "$lead\r"
        Press.Back -> lead + if (ctrl) "\u0008" else "\u007f"
        Press.Tab -> if (shift) "\u001b[Z" else "$lead\t"
        Press.Escape -> "$lead\u001b"
        Press.Up -> letter('A')
        Press.Down -> letter('B')
        Press.Right -> letter('C')
        Press.Left -> letter('D')
        Press.Home -> letter('H')
        Press.End -> letter('F')
        Press.Insert -> number(2)
        Press.Delete -> number(3)
        Press.PageUp -> number(5)
        Press.PageDown -> number(6)
        Press.F1 -> first('P')
        Press.F2 -> first('Q')
        Press.F3 -> first('R')
        Press.F4 -> first('S')
        Press.F5 -> number(15)
        Press.F6 -> number(17)
        Press.F7 -> number(18)
        Press.F8 -> number(19)
        Press.F9 -> number(20)
        Press.F10 -> number(21)
        Press.F11 -> number(23)
        Press.F12 -> number(24)
    }
}

fun encode(char: Char, ctrl: Boolean, alt: Boolean): String {
    val code = if (!ctrl) char else when (char) {
        in 'a'..'z' -> char - 96
        in 'A'..'Z', '[', '\\', ']' -> char - 64
        ' ', '@', '2' -> '\u0000'
        '/', '-', '_' -> '\u001f'
        '^', '6' -> '\u001e'
        '?' -> '\u007f'
        else -> char
    }
    return if (alt) "\u001b$code" else "$code"
}
