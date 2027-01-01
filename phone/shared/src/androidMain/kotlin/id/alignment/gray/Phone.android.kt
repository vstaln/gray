package id.alignment.gray

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.os.Build
import android.os.PowerManager
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalView
import androidx.core.content.edit
import androidx.core.view.WindowCompat
import io.ktor.client.HttpClient
import io.ktor.client.engine.okhttp.OkHttp
import io.ktor.client.plugins.websocket.WebSockets
import java.math.BigInteger
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.MessageDigest
import java.security.PrivateKey
import java.security.Signature
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.util.concurrent.TimeUnit

@SuppressLint("StaticFieldLeak")
lateinit var context: Context

actual val phone = "${Build.MANUFACTURER} ${Build.MODEL}"

actual val web = HttpClient(OkHttp) {
    engine {
        config {
            connectTimeout(10, TimeUnit.SECONDS)
            readTimeout(0, TimeUnit.SECONDS)
        }
    }
    install(WebSockets)
}

actual class Store actual constructor(name: String) {
    private val saved = context.getSharedPreferences(name, Context.MODE_PRIVATE)

    actual operator fun get(key: String): String? = saved.getString(key, null)
    actual operator fun set(key: String, value: String?) = saved.edit { putString(key, value) }
    actual fun clear(start: String) = saved.edit { saved.all.keys.filter { it.startsWith(start) }.forEach { remove(it) } }
}

actual object Vault {
    private const val STORE = "AndroidKeyStore"
    private val store get() = KeyStore.getInstance(STORE).apply { load(null) }

    actual fun create(alias: String): ByteArray {
        val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_SIGN)
            .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
            .setDigests(KeyProperties.DIGEST_SHA256)
            .build()
        val maker = KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, STORE)
        maker.initialize(spec)
        val point = (maker.generateKeyPair().public as ECPublicKey).w
        return byteArrayOf(4) + wide(point.affineX) + wide(point.affineY)
    }

    actual fun sign(alias: String, bytes: ByteArray): ByteArray = Signature.getInstance("SHA256withECDSA").run {
        initSign(store.getKey(alias, null) as PrivateKey)
        update(bytes)
        sign()
    }

    actual fun forget(alias: String) = store.deleteEntry(alias)

    actual fun sha256(bytes: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(bytes)

    private fun wide(number: BigInteger): ByteArray {
        val bytes = number.toByteArray().dropWhile { it == 0.toByte() }.toByteArray()
        return ByteArray(32 - bytes.size) + bytes
    }
}

@Composable
actual fun Bars(dark: Boolean) {
    val view = LocalView.current
    SideEffect {
        (view.context as? Activity)?.window?.let {
            WindowCompat.getInsetsController(it, view).apply {
                isAppearanceLightStatusBars = !dark
                isAppearanceLightNavigationBars = !dark
            }
        }
    }
}

@Composable
actual fun Back(on: Boolean, act: () -> Unit) = BackHandler(on, act)

actual class Pixels actual constructor(private val wide: Int, private val tall: Int) {
    private val pages = Array(2) { Bitmap.createBitmap(wide, tall, Bitmap.Config.ARGB_8888) }
    private val shown = pages.map { it.asImageBitmap() }
    private var at = 0

    actual fun show(colors: IntArray): ImageBitmap {
        at = 1 - at
        pages[at].setPixels(colors, 0, wide, 0, 0, wide, tall)
        return shown[at]
    }
}

actual fun calm() = !ValueAnimator.areAnimatorsEnabled() || context.getSystemService(PowerManager::class.java).isPowerSaveMode
