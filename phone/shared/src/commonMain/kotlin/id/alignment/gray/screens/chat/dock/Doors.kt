package id.alignment.gray.screens.chat.dock

import androidx.compose.ui.graphics.vector.ImageVector
import id.alignment.gray.ui.Screen
import id.alignment.gray.wire.Chat
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.textRow

interface Talk {
    val held: String?
    val subagent: Boolean
    val waiting: List<Waiting>
    fun stop()
    fun defer(key: String)
    fun jump(key: String)
    fun recall(key: String, edit: Boolean)
}

data class Waiting(val key: String, val text: String, val files: List<String>, val state: String) {
    val plain get() = files.isEmpty() && !slash.matches(text)
    val gone get() = state == "Sending" || state == "Queued"
}

class More(val label: String, val icon: ImageVector, val act: () -> Unit)

object Doors {
    var changes: ((Seat) -> Screen)? = null
    var files: ((Seat) -> Screen)? = null
    var terminal: ((Seat) -> Screen)? = null
    var jobs: ((Chat) -> Screen)? = null
    var talk: ((Chat) -> Talk)? = null
    var more: ((Seat) -> List<More>)? = null
    var page: ((String, Wire) -> Screen?)? = null
    var typed: ((Wire, String, String) -> Screen)? = null
    var share: ((String, ByteArray) -> Unit)? = null
}

class Alone(private val chat: Chat) : Talk {
    override val held = null
    override val subagent = false
    override val waiting = emptyList<Waiting>()
    override fun stop() = chat.send(textRow("interrupt"))
    override fun defer(key: String) = Unit
    override fun jump(key: String) = Unit
    override fun recall(key: String, edit: Boolean) = Unit
}
