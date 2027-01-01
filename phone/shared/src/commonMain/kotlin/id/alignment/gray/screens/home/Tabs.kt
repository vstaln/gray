package id.alignment.gray.screens.home

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import id.alignment.gray.App
import id.alignment.gray.Store
import id.alignment.gray.screens.ChatScreen
import id.alignment.gray.screens.chat.dock.FolderScreen
import id.alignment.gray.screens.work.Shells
import id.alignment.gray.ui.Nav
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.nav
import id.alignment.gray.wire.Item
import id.alignment.gray.wire.Wire
import id.alignment.gray.wire.json
import id.alignment.gray.wire.origin
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.add
import kotlinx.serialization.json.put

@Serializable
private data class Saved(val session: String, val cwd: String?, val title: String)

class Tab(private val first: String?, val cwd: String?, val named: String) {
    val key = ++made
    var screen by mutableStateOf<ChatScreen?>(null)
    var used = 0
    val session get() = screen?.chat?.session ?: first
    val blank get() = first == null && screen?.chat?.items?.isEmpty() != false
    val empty get() = screen?.draft?.let { it.text.isBlank() && it.files.isEmpty() && it.notes.isEmpty() } != false
    val folder get() = screen?.seat?.cwd ?: cwd

    fun title(shelf: Shelf) = shelf.chats?.find { it.id == session }?.title?.takeIf { it != "Untitled" }
        ?: screen?.chat?.items?.firstNotNullOfOrNull { (it as? Item.User)?.text?.lineSequence()?.firstOrNull() }
        ?: named.takeIf { !blank && it != "Untitled" } ?: "New session"

    private companion object {
        var made = 0
    }
}

class Tabs private constructor(val wire: Wire) {
    private val store = Store("tabs-${wire.computer.id}")
    private val shelf = Shelf.of(wire)
    val all = mutableStateListOf<Tab>()
    var current by mutableStateOf<Tab?>(null)
        private set
    private val closed = mutableStateListOf<Saved>()
    private val trail = mutableStateListOf<Saved>()
    private var at by mutableIntStateOf(-1)
    private var count = 0
    val reopens get() = closed.isNotEmpty()
    val earlier get() = at > 0
    val later get() = at < trail.lastIndex

    init {
        store["list"]?.let { runCatching { json.decodeFromString<List<Saved>>(it) }.getOrNull() }
            ?.forEach { all += Tab(it.session, it.cwd, it.title) }
        App.scope.launch {
            snapshotFlow { all.filter { !it.blank }.mapNotNull { saved(it) }.takeLast(20) }.distinctUntilChanged()
                .collect { if (!wire.forgotten) store["list"] = json.encodeToString(it) }
        }
    }

    private fun saved(tab: Tab) = tab.session?.let { Saved(it, tab.folder, tab.title(shelf)) }

    fun holds(screen: Screen): Boolean {
        val tab = all.find { it.screen === screen } ?: return false
        if (!tab.blank || !tab.empty) return true
        all -= tab
        if (current === tab) current = null
        return false
    }

    fun open(nav: Nav, id: String, cwd: String?, title: String, fresh: Boolean = false) {
        val tab = all.find { it.session == id } ?: Tab(id, cwd, title).also { put(it, fresh) }
        show(nav, tab)
    }

    fun open(nav: Nav, chat: Listed, fresh: Boolean = false) = open(nav, chat.id, chat.cwd, chat.title, fresh)

    fun fresh(nav: Nav, cwd: String? = null, text: String? = null): Tab {
        val folder = cwd ?: wire.origin
        val tab = all.find { it.blank && it.folder == folder } ?: Tab(null, folder, "New session").also { put(it, true) }
        show(nav, tab)
        text?.let { tab.screen?.draft?.add(it) }
        return tab
    }

    private fun put(tab: Tab, fresh: Boolean) {
        val was = current
        val at = all.indexOf(was)
        if (!fresh && was != null && at >= 0 && was.empty && was.screen?.chat?.running != true) {
            all[at] = tab
            let(was)
        } else all.add(at + 1, tab)
    }

    private fun let(tab: Tab) {
        Shells.close(wire, tab.screen?.draft)
        tab.screen?.takeIf { it !in App.nav }?.gone()
    }

    fun show(nav: Nav, tab: Tab, walk: Boolean = false) {
        current = tab
        tab.used = ++count
        val screen = tab.screen ?: ChatScreen(wire, tab.session, tab.cwd, tab.named).also { tab.screen = it }
        if (nav.top is SearchScreen || nav.top is ActivityScreen || nav.top is FolderScreen) nav.swap(screen) else nav.push(screen)
        tab.session?.let(shelf::seen)
        if (!walk) saved(tab)?.let {
            if (trail.getOrNull(at)?.session == it.session) return@let
            while (trail.lastIndex > at) trail.removeAt(trail.lastIndex)
            trail += it
            at = trail.lastIndex
        }
        trim(nav)
    }

    fun walk(nav: Nav, by: Int) {
        val to = trail.getOrNull(at + by) ?: return
        at += by
        val tab = all.find { it.session == to.session } ?: Tab(to.session, to.cwd, to.title).also { put(it, false) }
        show(nav, tab, true)
    }

    private fun trim(nav: Nav) {
        val live = all.filter { it.screen != null }.sortedBy { it.used }
        val spare = live.filter { it !== current && it.screen!! !in nav && it.empty && !it.blank && it.screen?.chat?.running != true }
        spare.take(maxOf(0, live.size - 4)).forEach {
            it.screen?.gone()
            it.screen = null
        }
    }

    fun close(nav: Nav, tab: Tab) {
        val at = all.indexOf(tab)
        if (at < 0) return
        if (!tab.blank) saved(tab)?.let { closed += it }
        all.removeAt(at)
        val next = all.getOrNull(at) ?: all.getOrNull(at - 1)
        if (current === tab) current = next
        val screen = tab.screen
        val top = screen != null && nav.top === screen
        Shells.close(wire, screen?.draft)
        if (top) when {
            next != null -> show(nav, next)
            !wire.looking -> fresh(nav)
        }
        if (screen != null) if (screen in nav) nav.drop(screen) else screen.gone()
    }

    fun reopen(nav: Nav) {
        val last = closed.removeLastOrNull() ?: return
        open(nav, last.session, last.cwd, last.title, true)
    }

    fun move(from: Int, to: Int) {
        if (from in all.indices && to in all.indices) all.add(to, all.removeAt(from))
    }

    companion object {
        private val made = HashMap<String, Tabs>()

        fun of(wire: Wire): Tabs {
            App.nav.keep = { it is ChatScreen && of(it.wire).holds(it) }
            return made[wire.computer.id]?.takeIf { it.wire === wire } ?: Tabs(wire).also { made[wire.computer.id] = it }
        }
    }
}
