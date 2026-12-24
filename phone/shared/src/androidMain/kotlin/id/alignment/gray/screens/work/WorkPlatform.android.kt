package id.alignment.gray.screens.work

import android.content.Context
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView

private val PRESSES = mapOf(
    KeyEvent.KEYCODE_ENTER to Press.Enter, KeyEvent.KEYCODE_NUMPAD_ENTER to Press.Enter, KeyEvent.KEYCODE_DEL to Press.Back,
    KeyEvent.KEYCODE_TAB to Press.Tab, KeyEvent.KEYCODE_ESCAPE to Press.Escape,
    KeyEvent.KEYCODE_DPAD_UP to Press.Up, KeyEvent.KEYCODE_DPAD_DOWN to Press.Down,
    KeyEvent.KEYCODE_DPAD_LEFT to Press.Left, KeyEvent.KEYCODE_DPAD_RIGHT to Press.Right,
    KeyEvent.KEYCODE_MOVE_HOME to Press.Home, KeyEvent.KEYCODE_MOVE_END to Press.End,
    KeyEvent.KEYCODE_PAGE_UP to Press.PageUp, KeyEvent.KEYCODE_PAGE_DOWN to Press.PageDown,
    KeyEvent.KEYCODE_INSERT to Press.Insert, KeyEvent.KEYCODE_FORWARD_DEL to Press.Delete,
) + (0..11).associate { KeyEvent.KEYCODE_F1 + it to Press.entries[Press.F1.ordinal + it] }

private class TypingView(context: Context, private val keys: Keys) : View(context) {
    init {
        isFocusable = true
        isFocusableInTouchMode = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        defaultFocusHighlightEnabled = false
    }

    private val manager get() = context.getSystemService(InputMethodManager::class.java)

    fun open() {
        requestFocus()
        post { manager.showSoftInput(this, 0) }
    }

    fun shut() {
        manager.hideSoftInputFromWindow(windowToken, 0)
    }

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(out: EditorInfo): InputConnection {
        out.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        out.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_ACTION_NONE
        out.initialSelStart = 0
        out.initialSelEnd = 0
        return Link()
    }

    private inner class Link : BaseInputConnection(this, false) {
        private var half = ""

        private fun hold(text: String) {
            half = text
            keys.compose(text)
        }

        override fun setComposingText(text: CharSequence, at: Int): Boolean {
            hold(text.toString())
            return true
        }

        override fun commitText(text: CharSequence, at: Int): Boolean {
            hold("")
            keys.type(text.toString())
            return true
        }

        override fun finishComposingText(): Boolean {
            val text = half
            hold("")
            keys.type(text)
            return true
        }

        override fun deleteSurroundingText(before: Int, after: Int): Boolean {
            keys.erase(before)
            return true
        }

        override fun deleteSurroundingTextInCodePoints(before: Int, after: Int) = deleteSurroundingText(before, after)

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            if (event.action == KeyEvent.ACTION_DOWN) down(event)
            return true
        }

        override fun performEditorAction(action: Int): Boolean {
            keys.press(Press.Enter, false, false, false)
            return true
        }

        override fun closeConnection() {
            finishComposingText()
            super.closeConnection()
        }
    }

    private fun down(event: KeyEvent): Boolean {
        val ctrl = event.isCtrlPressed
        val alt = event.metaState and KeyEvent.META_ALT_LEFT_ON != 0
        val press = PRESSES[event.keyCode]
        if (press != null) {
            keys.press(press, ctrl, alt, event.isShiftPressed)
            return true
        }
        val mask = KeyEvent.META_CTRL_MASK or if (alt) KeyEvent.META_ALT_LEFT_ON or KeyEvent.META_ALT_ON else 0
        val code = event.getUnicodeChar(event.metaState and mask.inv())
        if (code <= 0) return false
        val text = String(Character.toChars(code))
        if ((ctrl || alt) && text.length == 1) keys.chord(text[0], ctrl, alt, event.isShiftPressed) else keys.type(text)
        return true
    }

    override fun onKeyDown(code: Int, event: KeyEvent) = down(event) || super.onKeyDown(code, event)
}

@Composable
actual fun Typing(board: Board, keys: Keys, modifier: Modifier) = AndroidView({ context ->
    TypingView(context, keys).also {
        board.show = it::open
        board.hide = it::shut
    }
}, modifier)
