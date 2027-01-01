package id.alignment.gray

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import io.ktor.client.HttpClient

expect val phone: String

expect val web: HttpClient

expect class Store(name: String) {
    operator fun get(key: String): String?
    operator fun set(key: String, value: String?)
    fun clear(start: String = "")
}

expect object Vault {
    fun create(alias: String): ByteArray
    fun sign(alias: String, bytes: ByteArray): ByteArray
    fun forget(alias: String)
    fun sha256(bytes: ByteArray): ByteArray
}

@Composable
expect fun Bars(dark: Boolean)

@Composable
expect fun Back(on: Boolean, act: () -> Unit)

@Composable
expect fun Scanner(modifier: Modifier, denied: () -> Unit, found: (String) -> Unit)

expect class Pixels(wide: Int, tall: Int) {
    fun show(colors: IntArray): ImageBitmap
}

expect fun calm(): Boolean
