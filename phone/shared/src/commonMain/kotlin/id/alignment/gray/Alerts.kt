package id.alignment.gray

import androidx.compose.runtime.snapshotFlow
import id.alignment.gray.screens.home.Shelf
import id.alignment.gray.wire.Computers
import id.alignment.gray.wire.Wire
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

expect object Bell {
    fun watch(on: Boolean)
    fun ring(computer: String, chat: String, title: String, text: String, asks: Boolean)
    fun hush(computer: String, chat: String)
    fun clear()
}

// How long a lost connection is waited for before the phone may sleep: enough for a change of network, not for a
// computer that has gone to sleep itself.
private const val PATIENCE = 3 * 60_000L

data class Spot(val wire: Wire, val chat: String)

class Alerts(private val computers: Computers, private val scope: CoroutineScope) {
    private var asking = emptySet<Spot>()
    private var busy = emptySet<Spot>()
    private var shown = false

    init {
        scope.launch {
            snapshotFlow { spots { it.asking } to spots { it.working } }.collect { (asks, works) -> hear(asks, works) }
        }
        scope.launch {
            snapshotFlow { held().let { all -> all.isNotEmpty() && all.none { it.ready } } }.collectLatest { lost ->
                if (!lost) return@collectLatest watch()
                delay(PATIENCE)
                Bell.watch(false)
            }
        }
    }

    private fun spots(of: (Wire) -> Set<String>) = computers.all.flatMap { wire -> of(wire).map { Spot(wire, it) } }.toSet()

    private fun hear(asks: Set<Spot>, works: Set<Spot>) {
        val asked = asks - asking
        val answered = asking - asks
        val ended = (busy + asking) - works - asks
        asking = asks
        busy = works
        watch()
        answered.forEach { Bell.hush(it.wire.computer.id, it.chat) }
        asked.forEach { ring(it, "Needs an answer", true) }
        ended.forEach { spot ->
            scope.launch {
                delay(3000)
                if (spot !in busy && spot !in asking) ring(spot, "Finished", false)
            }
        }
    }

    // A computer that drops off keeps its last word, so its chats still count as working here.
    private fun held() = computers.wires.filter { (it.working + it.asking).isNotEmpty() }

    private fun watch() {
        val held = held()
        if (held.isEmpty()) Bell.watch(false) else if (held.any { it.ready }) Bell.watch(true)
    }

    private fun ring(spot: Spot, text: String, asks: Boolean) {
        val (wire, id) = spot
        if (shown || wire !in computers.all) return
        scope.launch {
            val shelf = Shelf.of(wire)
            fun title() = shelf.chats?.find { it.id == id }?.title
            if (title() == null) shelf.load().join()
            if (shown || asks && spot !in asking) return@launch
            Bell.ring(wire.computer.id, id, title() ?: "Untitled", text, asks)
        }
    }

    fun seen(on: Boolean) {
        shown = on
        if (!on) return
        Bell.clear()
        watch()
    }
}
