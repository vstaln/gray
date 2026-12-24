@file:OptIn(ExperimentalForeignApi::class)

package id.alignment.gray.screens.work

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.UIKitView
import kotlinx.cinterop.ExperimentalForeignApi
import platform.CoreGraphics.CGRectMake
import platform.UIKit.UIKey
import platform.UIKit.UIKeyInputProtocol
import platform.UIKit.UIKeyModifierAlternate
import platform.UIKit.UIKeyModifierControl
import platform.UIKit.UIKeyModifierShift
import platform.UIKit.UIKeyboardHIDUsageKeyboardDeleteForward
import platform.UIKit.UIKeyboardHIDUsageKeyboardDownArrow
import platform.UIKit.UIKeyboardHIDUsageKeyboardEnd
import platform.UIKit.UIKeyboardHIDUsageKeyboardEscape
import platform.UIKit.UIKeyboardHIDUsageKeyboardF1
import platform.UIKit.UIKeyboardHIDUsageKeyboardHome
import platform.UIKit.UIKeyboardHIDUsageKeyboardInsert
import platform.UIKit.UIKeyboardHIDUsageKeyboardLeftArrow
import platform.UIKit.UIKeyboardHIDUsageKeyboardPageDown
import platform.UIKit.UIKeyboardHIDUsageKeyboardPageUp
import platform.UIKit.UIKeyboardHIDUsageKeyboardRightArrow
import platform.UIKit.UIKeyboardHIDUsageKeyboardTab
import platform.UIKit.UIKeyboardHIDUsageKeyboardUpArrow
import platform.UIKit.UIPress
import platform.UIKit.UIPressesEvent
import platform.UIKit.UITextAutocapitalizationType
import platform.UIKit.UITextAutocorrectionType
import platform.UIKit.UIView

private val PRESSES = mapOf(
    UIKeyboardHIDUsageKeyboardEscape to Press.Escape, UIKeyboardHIDUsageKeyboardTab to Press.Tab,
    UIKeyboardHIDUsageKeyboardUpArrow to Press.Up, UIKeyboardHIDUsageKeyboardDownArrow to Press.Down,
    UIKeyboardHIDUsageKeyboardLeftArrow to Press.Left, UIKeyboardHIDUsageKeyboardRightArrow to Press.Right,
    UIKeyboardHIDUsageKeyboardHome to Press.Home, UIKeyboardHIDUsageKeyboardEnd to Press.End,
    UIKeyboardHIDUsageKeyboardPageUp to Press.PageUp, UIKeyboardHIDUsageKeyboardPageDown to Press.PageDown,
    UIKeyboardHIDUsageKeyboardInsert to Press.Insert, UIKeyboardHIDUsageKeyboardDeleteForward to Press.Delete,
) + (0..11).associate { UIKeyboardHIDUsageKeyboardF1 + it to Press.entries[Press.F1.ordinal + it] }

private class TypingView(private val keys: Keys) : UIView(CGRectMake(0.0, 0.0, 1.0, 1.0)), UIKeyInputProtocol {
    override fun canBecomeFirstResponder() = true
    override fun hasText() = true

    override fun insertText(text: String) {
        if (text == "\n") keys.press(Press.Enter, false, false, false) else keys.type(text)
    }

    override fun deleteBackward() = keys.press(Press.Back, false, false, false)

    override fun autocorrectionType() = UITextAutocorrectionType.UITextAutocorrectionTypeNo
    override fun autocapitalizationType() = UITextAutocapitalizationType.UITextAutocapitalizationTypeNone

    override fun pressesBegan(presses: Set<*>, withEvent: UIPressesEvent?) {
        val left = presses.filterNot { (it as? UIPress)?.key?.let(::took) == true }.toSet()
        if (left.isNotEmpty()) super.pressesBegan(left, withEvent)
    }

    private fun took(key: UIKey): Boolean {
        fun on(flag: Long) = key.modifierFlags and flag != 0L
        val ctrl = on(UIKeyModifierControl)
        val alt = on(UIKeyModifierAlternate)
        val shift = on(UIKeyModifierShift)
        val press = PRESSES[key.keyCode]
        if (press != null) {
            keys.press(press, ctrl, alt, shift)
            return true
        }
        val char = key.charactersIgnoringModifiers.singleOrNull()
        if (char == null || !ctrl && !alt) return false
        keys.chord(char, ctrl, alt, shift)
        return true
    }
}

@Composable
actual fun Typing(board: Board, keys: Keys, modifier: Modifier) = UIKitView({
    TypingView(keys).also {
        board.show = { it.becomeFirstResponder() }
        board.hide = { it.resignFirstResponder() }
    }
}, modifier)
