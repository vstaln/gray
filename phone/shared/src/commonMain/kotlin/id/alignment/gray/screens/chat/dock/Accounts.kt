package id.alignment.gray.screens.chat.dock

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import id.alignment.gray.ui.Bar
import id.alignment.gray.ui.Empty
import id.alignment.gray.ui.Glyph
import id.alignment.gray.ui.IconButton
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.ListRow
import id.alignment.gray.ui.Screen
import id.alignment.gray.ui.Sheet
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.long
import id.alignment.gray.wire.number
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.text
import id.alignment.gray.wire.yes
import kotlin.math.roundToInt
import kotlin.time.Clock
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject

fun named(provider: JsonObject) = provider.text("name").orEmpty().substringBefore(" (").removeSuffix(" subscription")

private fun left(window: JsonObject) = 100 - (window.number("used_percent") ?: 0.0).coerceIn(0.0, 100.0)

private fun tightest(account: JsonObject) = account.objects("windows").minByOrNull(::left)

private fun until(at: Long?): String? {
    val left = (at ?: return null) - Clock.System.now().epochSeconds
    return when {
        left <= 0 -> null
        left < 3600 -> "${maxOf(1, left / 60)}m"
        left < 86_400 -> "${left / 3600}h ${left % 3600 / 60}m"
        else -> "${left / 86_400}d ${left % 86_400 / 3600}h"
    }
}

private fun standing(account: JsonObject): Pair<String, Boolean>? = when {
    account.yes("signed_out") -> "Signed out" to true
    account.yes("cooling") || (account["cooling_until"] ?: JsonNull) != JsonNull ->
        (until(account.long("cooling_until"))?.let { "Back in $it" } ?: "Out of quota") to true
    account.yes("serving") -> "In use" to false
    else -> null
}

private fun metering(seat: Seat): JsonObject? {
    val id = seat.provider ?: seat.stock.origin(null, seat.model)?.text("id") ?: return null
    return seat.stock.accounts?.find { row ->
        val known = row.text("provider")
        known == id || ':' in id && (id.substringBefore(':') == row.text("id") || id.substringAfter(':') == known)
    }
}

@Composable
fun LimitsChip(seat: Seat) {
    LaunchedEffect(seat.wire.ready, seat.running) { if (seat.wire.ready) seat.stock.account(seat.cwd) }
    val accounts = metering(seat)?.objects("accounts").orEmpty()
    val window = (accounts.find { it.yes("serving") } ?: accounts.firstOrNull())?.let(::tightest) ?: return
    val share = left(window).roundToInt()
    Box(
        Modifier.heightIn(min = 48.dp).clip(corner).clickable(role = Role.Button) { seat.page = Page.Limits }
            .semantics { contentDescription = "Subscription usage, $share% left" }.padding(horizontal = 10.dp),
        Alignment.Center,
    ) { Words("$share% left", style = type.small, color = if (share <= 10) shade.warn else shade.mute, lines = 1) }
}

@Composable
private fun Meters(account: JsonObject) = account.objects("windows").forEach { window ->
    val left = left(window)
    val low = left <= 10
    val ink = if (low) shade.warn else shade.text
    val rest = shade.pick
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp), Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp)) {
            Words(window.text("label").orEmpty(), Modifier.weight(1f), type.small, shade.mute)
            Words("${left.roundToInt()}% left", style = type.small, color = ink)
        }
        Canvas(Modifier.fillMaxWidth().height(6.dp)) {
            drawRect(rest)
            drawRect(ink, size = Size(size.width * (left / 100).toFloat(), size.height))
        }
        until(window.long("resets_at"))?.let { Words("resets in $it", style = type.small, color = shade.mute) }
    }
}

@Composable
private fun Head(title: String, who: String, account: JsonObject) = Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
    Column(Modifier.weight(1f)) {
        Words(title, style = type.strong)
        if (who.isNotEmpty()) Words(who, style = type.small, color = shade.mute)
    }
    standing(account)?.let { (said, bad) -> Words(said, style = type.small, color = if (bad) shade.warn else shade.text) }
}

private fun who(account: JsonObject, first: String) = listOfNotNull(account.text(first), account.text("plan")).filter { it.isNotBlank() }.joinToString(" · ")

@Composable
fun LimitsSheet(seat: Seat, onClose: () -> Unit) {
    val nav = nav
    val stock = seat.stock
    LaunchedEffect(Unit) { stock.account(seat.cwd, true) }
    val own = metering(seat)?.text("id")
    val shown = stock.accounts.orEmpty().sortedBy { it.text("id") != own }.flatMap { provider ->
        provider.objects("accounts").sortedBy { !it.yes("serving") }
            .filter { !it.yes("signed_out") && tightest(it) != null }.map { provider to it }
    }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(18.dp, 4.dp, 18.dp, 24.dp), Arrangement.spacedBy(14.dp)) {
        shown.forEach { (provider, account) ->
            Column {
                Head(named(provider), who(account, "label"), account)
                Meters(account)
            }
        }
        if (stock.checking) Row(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) { Busy("Checking") }
        else if (stock.trouble != null) Words(stock.trouble.orEmpty(), color = shade.warn)
        else if (shown.isEmpty()) Words("No accounts yet. Install a subscription plugin to add one.", color = shade.mute)
        TextButton("Manage accounts", Modifier.fillMaxWidth(), Tone.Quiet) {
            onClose()
            nav.push(AccountsScreen(seat))
        }
    }
}

@Composable
fun ColumnScope.AccountSheet(seat: Seat, onClose: () -> Unit) {
    val stock = seat.stock
    LaunchedEffect(Unit) { stock.account(seat.cwd) }
    val rows = remember(stock.accounts) {
        stock.accounts?.filter { it.objects("accounts").size > 1 }?.flatMap { provider ->
            val id = provider.text("id").orEmpty()
            fun use(action: String, value: String?): () -> Unit = {
                onClose()
                seat.act { stock.manage(seat.cwd, id, action, value)?.let { seat.tell(it, true) } }
            }
            provider.objects("accounts").map { account ->
                val used = account.objects("windows").mapNotNull { it.number("used_percent") }.maxOrNull()
                val label = account.text("label").orEmpty()
                Pick("${named(provider)}: $label", used?.let { "${it.roundToInt()}% used" }, Icons.Bot, account.yes("serving"), "$id $label", act = use("use", label))
            } + Pick("${named(provider)}: Automatic", icon = Icons.Bot, key = "$id ", act = use("auto", null))
        }
    }
    val trouble = stock.trouble
    if (rows == null && trouble != null) Words(trouble, Modifier.padding(18.dp, 12.dp, 18.dp, 24.dp), color = shade.warn)
    else Picks("Account", rows, "Loading accounts", "Every provider has one account")
}

class AccountsScreen(private val seat: Seat) : Screen() {
    private var options by mutableStateOf<String?>(null)
    private var leaving by mutableStateOf<Pair<String, String>?>(null)
    private var wrong by mutableStateOf<String?>(null)

    @Composable
    override fun Show() {
        val nav = nav
        val stock = seat.stock
        val scope = rememberCoroutineScope()
        val clip = LocalClipboardManager.current
        LaunchedEffect(seat.wire.ready) { if (seat.wire.ready) stock.account(seat.cwd, true) }
        val able = !seat.wire.looking
        fun manage(id: String, action: String, value: String? = null) {
            options = null
            leaving = null
            scope.launch { wrong = stock.manage(seat.cwd, id, action, value) }
        }
        fun terminal(line: String) {
            options = null
            val typed = Doors.typed
            if (typed != null) nav.push(typed(seat.wire, seat.cwd, line)) else {
                clip.setText(AnnotatedString(line.trim()))
                wrong = "Copied. Run it on your computer: ${line.trim()}"
            }
        }
        Column(Modifier.fillMaxSize().background(shade.page)) {
            Bar("Accounts", nav::back, seat.wire.computer.name) {
                IconButton(Icons.Refresh, "Refresh", enabled = !stock.checking) { scope.launch { stock.account(seat.cwd, true) } }
            }
            val list = stock.accounts
            LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = 24.dp)) {
                wrong?.let { item { Words(it, Modifier.padding(18.dp, 8.dp), color = shade.del) } }
                val trouble = stock.trouble
                when {
                    trouble != null -> item { Words(trouble, Modifier.padding(18.dp, 12.dp), color = shade.warn) }
                    list == null -> item { Busy(if (seat.wire.ready) "Loading accounts" else "Connecting") }
                    list.isEmpty() -> item { Empty("No accounts yet. Install a subscription plugin to add one.") }
                }
                list.orEmpty().forEach { provider ->
                    val id = provider.text("id").orEmpty()
                    item("head $id") {
                        Row(Modifier.fillMaxWidth().padding(18.dp, 10.dp, 4.dp, 0.dp), verticalAlignment = Alignment.CenterVertically) {
                            Words(named(provider), Modifier.weight(1f).semantics { heading() }, type.title)
                            if (stock.changing == id) CircularProgressIndicator(Modifier.size(16.dp), shade.mute, 1.7.dp)
                            if (able) IconButton(Icons.More, "${named(provider)} options", color = shade.mute) { options = id }
                        }
                        provider.text("error")?.takeIf { said -> said.isNotBlank() && provider.objects("accounts").none { it.yes("signed_out") } }
                            ?.let { Words(it, Modifier.padding(18.dp, 4.dp), color = shade.warn) }
                    }
                    items(provider.objects("accounts"), { "$id ${it.text("label")}" }) { account ->
                        Account(id, account, able, stock.changing != null, ::manage, ::terminal)
                    }
                }
            }
        }
        val provider = stock.accounts?.find { it.text("id") == options }
        if (provider != null) Sheet({ options = null }) {
            val id = provider.text("id").orEmpty()
            val order = provider.text("strategy").orEmpty()
            Column(Modifier.padding(bottom = 24.dp)) {
                Option("Switch automatically", !provider.yes("pinned")) { manage(id, "auto") }
                if (order.isNotEmpty()) {
                    Option("Use in order", order == "fill_first") { manage(id, "strategy", "fill_first") }
                    Option("Use least used first", order == "least_used") { manage(id, "strategy", "least_used") }
                }
                if (provider.yes("add")) Option("Add account", false) { terminal("gray $id account add ") }
            }
        }
    }

    @Composable
    private fun Option(title: String, on: Boolean, act: () -> Unit) =
        ListRow(title, Modifier.semantics { selected = on }, end = { if (on) Glyph(Icons.Check) }, onClick = act)

    @Composable
    private fun Account(id: String, account: JsonObject, able: Boolean, busy: Boolean, manage: (String, String, String?) -> Unit, terminal: (String) -> Unit) {
        val label = account.text("label").orEmpty()
        val out = account.yes("signed_out")
        Column(Modifier.padding(14.dp, 6.dp).fillMaxWidth().clip(corner).background(shade.frame).padding(14.dp), Arrangement.spacedBy(8.dp)) {
            Head(label, who(account, "email"), account)
            Column { Meters(account) }
            if (!out) account.text("error")?.takeIf { it.isNotBlank() }?.let { Words(it, style = type.small, color = shade.warn) }
            if (able && leaving == id to label) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
                TextButton("Cancel", Modifier.weight(1f)) { leaving = null }
                TextButton("Remove", Modifier.weight(1f), Tone.Danger, !busy) { manage(id, "remove", label) }
            } else if (able) {
                if (out) TextButton("Sign in", Modifier.fillMaxWidth(), Tone.Main, !busy) { terminal("gray $id account login ${quoted(label)}\r") }
                else if (!account.yes("serving")) TextButton("Use", Modifier.fillMaxWidth(), Tone.Main, !busy) { manage(id, "use", label) }
                TextButton("Remove", Modifier.fillMaxWidth(), Tone.Quiet, !busy) { leaving = id to label }
            }
        }
    }
}
