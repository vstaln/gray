package id.alignment.gray.screens.chat.dock

import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import id.alignment.gray.ui.Field
import id.alignment.gray.ui.Icons
import id.alignment.gray.ui.TextButton
import id.alignment.gray.ui.Tone
import id.alignment.gray.ui.Words
import id.alignment.gray.ui.corner
import id.alignment.gray.ui.nav
import id.alignment.gray.ui.shade
import id.alignment.gray.ui.type
import id.alignment.gray.wire.Trouble
import id.alignment.gray.wire.here
import id.alignment.gray.wire.objects
import id.alignment.gray.wire.row
import id.alignment.gray.wire.text
import id.alignment.gray.wire.textRow
import id.alignment.gray.wire.texts
import id.alignment.gray.wire.yes
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.put

@Composable
fun ModelChip(seat: Seat, modifier: Modifier = Modifier) {
    val stock = seat.stock
    LaunchedEffect(seat.wire.ready) { if (seat.wire.ready && stock.catalog == null) stock.models(seat.cwd) }
    val provider = stock.origin(seat.provider, seat.model)
    val model = stock.found(provider, seat.model) ?: if (seat.model == null) stock.current() else null
    val home = provider ?: stock.providers.find { it.yes("active") }
    val name = when {
        model != null && home != null -> label(model, home)
        seat.model != null -> seat.status?.text("model_label") ?: seat.model.orEmpty().substringAfterLast('/')
        stock.catalog == null -> "Model"
        else -> "Connect a model"
    }
    Chip(name, modifier.semantics { contentDescription = "Model, $name" }) {
        if (!seat.refused("Change the model")) seat.page = if (stock.catalog != null && stock.providers.isEmpty()) Page.Join else Page.Models
    }
}

fun Stock.current(): JsonObject? = providers.find { it.yes("active") }?.objects("models")?.find { it.yes("current") }

fun levels(seat: Seat): List<String> {
    val stock = seat.stock
    val model = if (seat.model == null) stock.current() else stock.found(stock.origin(seat.provider, seat.model), seat.model)
    return model?.texts("efforts").orEmpty()
}

@Composable
fun EffortChip(seat: Seat) {
    val now = seat.effort ?: return
    if (levels(seat).isEmpty()) return
    Chip(level(now), Modifier.semantics { contentDescription = "Effort, ${level(now)}" }) {
        if (!seat.refused("Change the effort")) seat.page = Page.Effort
    }
}

@Composable
fun EffortSheet(seat: Seat) = Column(Modifier.padding(bottom = 24.dp)) {
    Heading("Effort")
    val levels = levels(seat)
    when {
        seat.stock.catalog == null -> {
            LaunchedEffect(Unit) { seat.stock.models(seat.cwd) }
            Words(seat.stock.wrong ?: "Models are still loading.", Modifier.padding(18.dp, 12.dp), color = shade.mute)
        }
        levels.isEmpty() -> Words("This model has no effort setting.", Modifier.padding(18.dp, 12.dp), color = shade.mute)
        else -> {
            val now = levels.indexOf(seat.effort).coerceAtLeast(0)
            var at by remember(now) { mutableIntStateOf(now) }
            Column(Modifier.padding(horizontal = 18.dp)) {
                Words(level(levels[at]), style = type.large)
                Slider(
                    at.toFloat(), { at = it.roundToInt().coerceIn(levels.indices) },
                    Modifier.fillMaxWidth().semantics {
                        contentDescription = "Effort"
                        stateDescription = level(levels[at])
                    },
                    enabled = levels.size > 1,
                    onValueChangeFinished = {
                        if (levels[at] != seat.effort) seat.change(textRow("set_model", "effort" to levels[at]))
                    },
                    valueRange = 0f..maxOf(1, levels.lastIndex).toFloat(),
                    steps = maxOf(0, levels.size - 2),
                    colors = SliderDefaults.colors(shade.text, shade.text, shade.page, shade.line, shade.mute),
                )
                Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                    Words(level(levels.first()), style = type.small, color = shade.mute)
                    Words(level(levels.last()), style = type.small, color = shade.mute)
                }
            }
        }
    }
}

private const val RECENT = "Recent"
private const val OFFERS = "Not connected"

@Composable
fun ColumnScope.ModelSheet(seat: Seat, onClose: () -> Unit) {
    val stock = seat.stock
    val scope = rememberCoroutineScope()
    var joining by remember { mutableStateOf<Joining?>(null) }
    var leaving by remember { mutableStateOf<JsonObject?>(null) }
    var search by remember { mutableStateOf("") }
    LaunchedEffect(Unit) {
        if (stock.catalog == null) stock.models(seat.cwd)
        stock.models(seat.cwd, true)
    }
    joining?.let { form ->
        Connect(seat, form, { joining = null }) { provider ->
            joining = null
            seat.lane = provider
            scope.launch { stock.models(seat.cwd, true) }
        }
        return
    }
    leaving?.let { provider ->
        Heading("Disconnect ${lane(provider)}?")
        Row(Modifier.padding(18.dp, 8.dp, 18.dp, 24.dp), Arrangement.spacedBy(10.dp)) {
            TextButton("Cancel") { leaving = null }
            TextButton("Disconnect", tone = Tone.Danger) {
                leaving = null
                seat.act {
                    val said = seat.wire.query(seat.cwd, false, textRow("disconnect", "provider" to provider.text("id"))).firstOrNull()
                    if (said?.yes("ok") != true) throw Trouble(said?.text("error") ?: "Gray did not answer")
                    stock.models(seat.cwd, true)
                }
            }
        }
        return
    }
    val providers = stock.providers
    val origin = stock.origin(seat.provider, seat.model)
    val lane = seat.lane ?: if (stock.recent.isNotEmpty()) RECENT else origin?.text("id") ?: providers.firstOrNull()?.text("id") ?: OFFERS
    fun pick(provider: JsonObject, model: JsonObject): Pick {
        val from = provider.text("id").orEmpty()
        val id = model.text("id").orEmpty()
        val title = label(model, provider)
        return Pick(
            title, lane(provider), on = provider == origin && stock.found(provider, seat.model) == model,
            key = "$from\t$id", find = "$title ${lane(provider)}",
        ) {
            onClose()
            val old = origin?.text("id")?.let { was -> seat.model?.let { was to it } }
            stock.used(from, id, old)
            seat.change(textRow("set_model", "provider" to from, "model" to id))
        }
    }
    val catalog = stock.catalog
    val rows = remember(catalog, lane, search.isBlank(), stock.recent, seat.model, seat.provider) {
        if (catalog == null) return@remember null
        val offers = stock.joins { joining = it }
        val all = { providers.flatMap { provider -> provider.objects("models").map { pick(provider, it) } } }
        when {
            search.isNotBlank() -> all() + offers
            lane == OFFERS -> offers
            lane == RECENT -> stock.recent.mapNotNull { line ->
                val (from, id) = line.split('\t').takeIf { it.size == 2 } ?: return@mapNotNull null
                val provider = providers.find { it.text("id") == from }
                stock.found(provider, id)?.let { pick(provider!!, it) }
            }.distinctBy { it.key }
            else -> providers.find { it.text("id") == lane }?.let { from -> from.objects("models").map { pick(from, it) } }.orEmpty()
        }.distinctBy { it.key }
    }
    if (catalog == null && stock.wrong != null) {
        Words(stock.wrong.orEmpty(), Modifier.padding(18.dp, 12.dp), color = shade.del)
        TextButton("Try again", Modifier.padding(18.dp, 4.dp, 18.dp, 24.dp)) { scope.launch { stock.models(seat.cwd) } }
        return
    }
    val none = if (providers.isEmpty()) "No model is connected. Open the model menu to connect one." else "Nothing matches"
    Picks("Search models", rows, "Loading models", none, onSearch = { search = it }) {
        if (catalog != null && search.isBlank() && (providers.isNotEmpty() || stock.recent.isNotEmpty())) LazyRow(Modifier.fillMaxWidth(), contentPadding = PaddingValues(horizontal = 8.dp)) {
            if (stock.recent.isNotEmpty()) item(RECENT) { Chip(RECENT, on = lane == RECENT) { seat.lane = RECENT } }
            items(providers, { it.text("id").orEmpty() }) { provider ->
                val id = provider.text("id")
                HoldChip(lane(provider), lane == id, if (provider.yes("removable")) ({ leaving = provider }) else null) { seat.lane = id }
            }
            item(OFFERS) { Chip(OFFERS, on = lane == OFFERS) { seat.lane = OFFERS } }
        }
    }
}

private fun Stock.joins(open: (Joining) -> Unit) = offers.sortedBy { it.text("needs") != "sign_in" }.map { offer ->
    val (id, name, needs) = listOf("id", "name", "needs").map { offer.text(it).orEmpty() }
    val under = when (needs) {
        "sign_in" -> "Sign in"
        "key" -> "API key"
        else -> "No key needed"
    }
    Pick(name, under, Icons.Plus, key = "offer $id") {
        open(Joining(id, name, offer.text("key_url"), if (needs == "key") Need.Key else Need.Nothing))
    }
} + Pick("Custom server", "Address, with or without a key", Icons.Plus, key = "offer") { open(Joining("", "server", null, Need.Address)) }

@Composable
fun ColumnScope.JoinSheet(seat: Seat, onClose: () -> Unit) {
    val stock = seat.stock
    val scope = rememberCoroutineScope()
    var joining by remember { mutableStateOf<Joining?>(null) }
    joining?.let { form ->
        Connect(seat, form, { joining = null }) { provider ->
            joining = null
            seat.lane = provider
            scope.launch {
                stock.models(seat.cwd, true)
                if (stock.current() == null) seat.page = Page.Models else onClose()
            }
        }
        return
    }
    Heading("Connect a model")
    Words(
        "Gray needs a model to answer. Sign in or paste an API key. Your message stays in the box.",
        Modifier.padding(18.dp, 0.dp, 18.dp, 10.dp), color = shade.mute,
    )
    Picks("Search providers", remember(stock.catalog) { stock.joins { joining = it } }, "Loading providers")
}

@Composable
private fun HoldChip(label: String, on: Boolean, onHold: (() -> Unit)?, onClick: () -> Unit) = Box(
    Modifier.heightIn(min = 48.dp).clip(corner).background(if (on) shade.pick else Color.Transparent)
        .combinedClickable(role = Role.Button, onLongClickLabel = onHold?.let { "Disconnect" }, onLongClick = onHold, onClick = onClick)
        .padding(horizontal = 10.dp),
    Alignment.Center,
) { Words(label, style = type.small, color = if (on) shade.text else shade.mute, lines = 1) }

private enum class Need { Key, Address, Nothing }

@Stable
private class Joining(val id: String, val name: String, val link: String?, need: Need) {
    var need by mutableStateOf(need)
    var base by mutableStateOf<String?>(null)
    var busy by mutableStateOf(false)
    var wrong by mutableStateOf<String?>(null)
    var run by mutableStateOf<String?>(null)

    suspend fun join(seat: Seat, typed: String): String? {
        busy = true
        wrong = null
        if (need == Need.Address) base = typed
        val ask = row {
            put("type", "connect")
            if (base != null) put("base_url", base) else put("provider", id)
            if (need == Need.Key) put("key", typed)
        }
        try {
            val free = seat.talk?.held == null && seat.talk?.subagent != true
            val said = if (free) seat.start().request(ask) else {
                seat.wire.query(seat.cwd, false, ask).firstOrNull() ?: throw Trouble("Gray did not answer")
            }
            if (!said.yes("ok")) throw Trouble(said.text("error") ?: "Gray did not answer")
            val words = said.texts("run")
            when {
                words.isNotEmpty() -> run = words.joinToString(" ", transform = ::quoted)
                said.text("needs") == "key" -> {
                    said.text("base_url")?.let { base = it }
                    need = Need.Key
                }
                else -> return said.text("provider").orEmpty()
            }
        } catch (why: Trouble) {
            wrong = why.message
        } finally {
            busy = false
        }
        return null
    }
}

fun quoted(word: String) = if (word.isNotEmpty() && word.all { it.isLetterOrDigit() || it in "-_./:=@%+," }) word else "'${word.replace("'", "'\\''")}'"

@Composable
private fun Connect(seat: Seat, form: Joining, onBack: () -> Unit, onDone: (String) -> Unit) {
    val nav = nav
    val scope = rememberCoroutineScope()
    val links = LocalUriHandler.current
    val clip = LocalClipboardManager.current
    var typed by remember(form.need) { mutableStateOf("") }
    val join: () -> Unit = {
        if (!form.busy) scope.launch { form.join(seat, typed.trim())?.let(onDone) }
    }
    LaunchedEffect(form) { if (form.need == Need.Nothing) join() }
    Heading("Connect ${form.name}")
    Column(Modifier.verticalScroll(rememberScrollState()).padding(18.dp, 0.dp, 18.dp, 24.dp), Arrangement.spacedBy(12.dp)) {
        val run = form.run
        if (run != null) {
            Words(if (seat.wire.here) "Sign in with this command in the terminal, then connect again." else "Sign in with this command on your computer, then connect again.")
            Words(run, Modifier.fillMaxWidth().clip(corner).background(shade.code).padding(12.dp), type.code)
            val typedIn = Doors.typed
            if (typedIn != null) TextButton("Open the terminal", Modifier.fillMaxWidth()) { nav.push(typedIn(seat.wire, seat.cwd, "$run\r")) }
            else TextButton("Copy the command", Modifier.fillMaxWidth()) { clip.setText(AnnotatedString(run)) }
        } else if (form.need != Need.Nothing) {
            val key = form.need == Need.Key
            Field(
                typed, { typed = it }, if (key) "${form.name} API key" else "https://address/v1", Modifier.fillMaxWidth(), back = shade.page,
                keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = if (key) KeyboardType.Password else KeyboardType.Uri, imeAction = ImeAction.Go),
                actions = KeyboardActions(onGo = { if (typed.isNotBlank()) join() }),
                mask = if (key) PasswordVisualTransformation() else VisualTransformation.None,
            )
            if (key && form.link != null) TextButton("Get a key", Modifier.fillMaxWidth()) { runCatching { links.openUri(form.link) } }
        }
        form.wrong?.let { Words(it, color = shade.del) }
        if (form.busy) Busy(if (form.need == Need.Nothing) "Connecting to ${form.name}. Approve it in your browser if it asks." else "Connecting to ${form.name}")
        else TextButton("Connect ${form.name}", Modifier.fillMaxWidth(), Tone.Main, form.need == Need.Nothing || typed.isNotBlank(), join)
        TextButton("Back", Modifier.fillMaxWidth(), Tone.Quiet, onClick = onBack)
    }
}
