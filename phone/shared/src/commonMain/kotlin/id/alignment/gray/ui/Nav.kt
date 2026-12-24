package id.alignment.gray.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import id.alignment.gray.Back
import id.alignment.gray.screens.home.Flash

abstract class Screen {
    val id = ++made

    @Composable
    abstract fun Show()

    open fun gone() {}

    private companion object {
        var made = 0
    }
}

class Nav(first: Screen) {
    private val stack = mutableStateListOf(first)
    var forward = true
        private set
    var keep: (Screen) -> Boolean = { false }
    val top get() = stack.last()
    val deep get() = stack.size > 1

    fun push(screen: Screen) {
        forward = true
        if (top === screen) return
        stack -= screen
        stack += screen
    }

    fun swap(screen: Screen) {
        val old = top
        push(screen)
        if (old === screen || stack.size < 3) return
        stack -= old
        shut(old)
    }

    fun back() {
        if (!deep) return
        forward = false
        shut(stack.removeAt(stack.lastIndex))
    }

    fun reset(vararg screens: Screen) {
        val old = stack.toList()
        forward = screens.size > 1
        stack.clear()
        stack += screens
        old.asReversed().filter { it !in screens }.forEach(::shut)
    }

    fun drop(screen: Screen) {
        if (screen !in stack || stack.size < 2) return
        forward = false
        stack -= screen
        shut(screen)
    }

    fun any(test: (Screen) -> Boolean) = stack.any(test)

    operator fun contains(screen: Screen) = screen in stack

    private fun shut(screen: Screen) {
        if (!keep(screen)) screen.gone()
    }
}

val LocalNav = staticCompositionLocalOf<Nav> { error("no nav") }
val nav: Nav @Composable get() = LocalNav.current

@Composable
fun Stage(nav: Nav) {
    val held = rememberSaveableStateHolder()
    Back(nav.deep) { nav.back() }
    Box(Modifier.fillMaxSize()) {
        AnimatedContent(nav.top, label = "screen", transitionSpec = {
            val way = if (nav.forward) 1 else -1
            (slideInHorizontally(tween(220)) { way * it / 6 } + fadeIn(tween(160)))
                .togetherWith(slideOutHorizontally(tween(220)) { -way * it / 10 } + fadeOut(tween(110)))
        }) { screen -> held.SaveableStateProvider(screen.id) { screen.Show() } }
        Flash.Show()
    }
}
