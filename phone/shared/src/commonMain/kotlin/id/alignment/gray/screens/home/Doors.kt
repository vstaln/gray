package id.alignment.gray.screens.home

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.AnnotatedString
import id.alignment.gray.screens.ChatScreen
import id.alignment.gray.ui.Nav
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.Shade
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.Wire

class Door(val name: String, val icon: ImageVector, val badge: Long? = null, val open: (Nav) -> Unit)

object HomeDoors {
    var settings: (() -> Screen)? by mutableStateOf(null)
    var plugins: (() -> Screen)? by mutableStateOf(null)
    var folders: ((Wire) -> Screen)? by mutableStateOf(null)
    var highlight: ((code: String, language: String, shade: Shade) -> AnnotatedString)? by mutableStateOf(null)
    var question: (@Composable (chat: Chat, ask: Item.Ask) -> Unit)? by mutableStateOf(null)
    var pages: (@Composable (Wire) -> List<Door>)? by mutableStateOf(null)
    var commands: (@Composable (ChatScreen?) -> List<Door>)? by mutableStateOf(null)

    fun slash(line: String, wire: Wire, nav: Nav, cwd: String? = null): Boolean {
        when (line.trim().removePrefix("/").substringBefore(' ')) {
            "new", "clear", "reset" -> if (wire.looking) return false else Tabs.of(wire).fresh(nav, cwd)
            "resume", "sessions" -> nav.push(SearchScreen(wire, null))
            "settings" -> nav.push(settings?.invoke() ?: return false)
            "plugins" -> nav.push(plugins?.invoke() ?: return false)
            else -> return false
        }
        return true
    }
}
