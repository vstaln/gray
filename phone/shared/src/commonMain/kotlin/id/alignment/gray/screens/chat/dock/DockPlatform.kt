package id.alignment.gray.screens.chat.dock

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.KeyEvent
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.asFlow
import kotlinx.coroutines.flow.map

class Picked(val name: String, val size: Long?, val parts: () -> Flow<ByteArray>)

enum class Source { Photos, Camera, Files }

const val PART = 384 * 1024

fun split(bytes: ByteArray) = (0 until bytes.size step PART).asFlow().map { bytes.copyOfRange(it, minOf(it + PART, bytes.size)) }

@Composable
expect fun picker(wrong: (String) -> Unit, found: (List<Picked>) -> Unit): (Source) -> Unit

@Composable
expect fun Modifier.pasted(found: (List<Picked>) -> Unit): Modifier

expect fun copied(): Boolean

expect fun paste(): List<Picked>

expect val KeyEvent.hard: Boolean
