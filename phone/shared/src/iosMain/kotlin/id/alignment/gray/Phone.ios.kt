@file:OptIn(ExperimentalForeignApi::class, BetaInteropApi::class)

package id.alignment.gray

import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.backhandler.BackHandler
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asComposeImageBitmap
import androidx.compose.ui.window.ComposeUIViewController
import io.ktor.client.HttpClient
import io.ktor.client.engine.darwin.Darwin
import io.ktor.client.plugins.websocket.WebSockets
import kotlinx.cinterop.BetaInteropApi
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.alloc
import kotlinx.cinterop.allocArrayOf
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
import kotlinx.cinterop.usePinned
import kotlinx.cinterop.value
import org.jetbrains.skia.Bitmap
import org.jetbrains.skia.ColorAlphaType
import org.jetbrains.skia.ColorType
import org.jetbrains.skia.ImageInfo
import platform.CoreCrypto.CC_SHA256
import platform.CoreFoundation.CFDictionaryCreateMutable
import platform.CoreFoundation.CFDictionaryRef
import platform.CoreFoundation.CFDictionarySetValue
import platform.CoreFoundation.CFRelease
import platform.CoreFoundation.CFStringRef
import platform.CoreFoundation.CFTypeRef
import platform.CoreFoundation.CFTypeRefVar
import platform.CoreFoundation.kCFTypeDictionaryKeyCallBacks
import platform.CoreFoundation.kCFTypeDictionaryValueCallBacks
import platform.Foundation.CFBridgingRelease
import platform.Foundation.CFBridgingRetain
import platform.Foundation.NSData
import platform.Foundation.NSNumber
import platform.Foundation.NSProcessInfo
import platform.Foundation.NSUserDefaults
import platform.Foundation.create
import platform.Foundation.isLowPowerModeEnabled
import platform.Foundation.numberWithBool
import platform.Foundation.numberWithInt
import platform.Security.SecAccessControlCreateWithFlags
import platform.Security.SecItemCopyMatching
import platform.Security.SecItemDelete
import platform.Security.SecKeyCopyExternalRepresentation
import platform.Security.SecKeyCopyPublicKey
import platform.Security.SecKeyCreateRandomKey
import platform.Security.SecKeyCreateSignature
import platform.Security.SecKeyRef
import platform.Security.errSecSuccess
import platform.Security.kSecAccessControlPrivateKeyUsage
import platform.Security.kSecAttrAccessControl
import platform.Security.kSecAttrAccessible
import platform.Security.kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
import platform.Security.kSecAttrApplicationTag
import platform.Security.kSecAttrIsPermanent
import platform.Security.kSecAttrKeySizeInBits
import platform.Security.kSecAttrKeyType
import platform.Security.kSecAttrKeyTypeECSECPrimeRandom
import platform.Security.kSecAttrTokenID
import platform.Security.kSecAttrTokenIDSecureEnclave
import platform.Security.kSecClass
import platform.Security.kSecClassKey
import platform.Security.kSecKeyAlgorithmECDSASignatureMessageX962SHA256
import platform.Security.kSecPrivateKeyAttrs
import platform.Security.kSecReturnRef
import platform.UIKit.UIAccessibilityIsReduceMotionEnabled
import platform.UIKit.UIApplication
import platform.UIKit.UIDevice
import platform.UIKit.UIUserInterfaceStyle
import platform.UIKit.UIViewController
import platform.UIKit.UIWindow
import platform.posix.memcpy

actual val phone: String = UIDevice.currentDevice.name

actual val web = HttpClient(Darwin) {
    engine {
        configureSession {
            timeoutIntervalForRequest = 600.0
        }
    }
    install(WebSockets) { maxFrameSize = 64L * 1024 * 1024 }
}

actual class Store actual constructor(private val name: String) {
    private val saved = NSUserDefaults.standardUserDefaults

    actual operator fun get(key: String): String? = saved.stringForKey("$name.$key")
    actual operator fun set(key: String, value: String?) = saved.setObject(value, "$name.$key")
    actual fun clear(start: String) = saved.dictionaryRepresentation().keys.filterIsInstance<String>()
        .filter { it.startsWith("$name.$start") }.forEach { saved.removeObjectForKey(it) }
}

actual object Vault {
    actual fun create(alias: String): ByteArray {
        val key = make(alias, true) ?: make(alias, false) ?: error("no key")
        val public = SecKeyCopyPublicKey(key)
        val bytes = CFBridgingRelease(SecKeyCopyExternalRepresentation(public, null)) as NSData
        CFRelease(public)
        CFRelease(key)
        return bytes.array()
    }

    actual fun sign(alias: String, bytes: ByteArray): ByteArray = memScoped {
        val found = alloc<CFTypeRefVar>()
        val query = query(alias)
        CFDictionarySetValue(query, kSecReturnRef, CFBridgingRetain(NSNumber.numberWithBool(true)))
        check(SecItemCopyMatching(query, found.ptr) == errSecSuccess) { "no key" }
        @Suppress("UNCHECKED_CAST")
        val key = found.value as SecKeyRef
        val data = CFBridgingRetain(bytes.data())
        @Suppress("UNCHECKED_CAST")
        val signed = SecKeyCreateSignature(key, kSecKeyAlgorithmECDSASignatureMessageX962SHA256, data as platform.CoreFoundation.CFDataRef, null)
        CFRelease(data)
        CFRelease(key)
        CFRelease(query)
        (CFBridgingRelease(signed ?: error("not signed")) as NSData).array()
    }

    actual fun forget(alias: String) {
        val query = query(alias)
        SecItemDelete(query)
        CFRelease(query)
    }

    actual fun sha256(bytes: ByteArray): ByteArray {
        val out = UByteArray(32)
        bytes.usePinned { from -> out.usePinned { to -> CC_SHA256(from.addressOf(0), bytes.size.toUInt(), to.addressOf(0)) } }
        return out.toByteArray()
    }

    private fun dictionary(vararg pairs: Pair<CFStringRef?, CFTypeRef?>): CFDictionaryRef? {
        val made = CFDictionaryCreateMutable(null, 0, kCFTypeDictionaryKeyCallBacks.ptr, kCFTypeDictionaryValueCallBacks.ptr)
        pairs.forEach { (key, value) -> CFDictionarySetValue(made, key, value) }
        return made
    }

    private fun query(alias: String) = dictionary(
        kSecClass to kSecClassKey,
        kSecAttrKeyType to kSecAttrKeyTypeECSECPrimeRandom,
        kSecAttrApplicationTag to CFBridgingRetain(alias.encodeToByteArray().data()),
    )

    private fun make(alias: String, enclave: Boolean): SecKeyRef? {
        val guard = if (enclave) SecAccessControlCreateWithFlags(
            null, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, kSecAccessControlPrivateKeyUsage, null,
        ) else null
        val private = dictionary(
            kSecAttrIsPermanent to CFBridgingRetain(NSNumber.numberWithBool(true)),
            kSecAttrApplicationTag to CFBridgingRetain(alias.encodeToByteArray().data()),
            if (guard != null) kSecAttrAccessControl to guard
            else kSecAttrAccessible to kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        )
        val wanted = dictionary(
            kSecAttrKeyType to kSecAttrKeyTypeECSECPrimeRandom,
            kSecAttrKeySizeInBits to CFBridgingRetain(NSNumber.numberWithInt(256)),
            kSecPrivateKeyAttrs to private,
        )
        if (enclave) CFDictionarySetValue(wanted, kSecAttrTokenID, kSecAttrTokenIDSecureEnclave)
        return SecKeyCreateRandomKey(wanted, null)
    }

    private fun ByteArray.data(): NSData = memScoped { NSData.create(bytes = allocArrayOf(this@data), length = size.toULong()) }

    private fun NSData.array(): ByteArray {
        val from = bytes
        return ByteArray(length.toInt()).also { out -> if (out.isNotEmpty()) out.usePinned { memcpy(it.addressOf(0), from, length) } }
    }
}

@Composable
actual fun Bars(dark: Boolean) = SideEffect {
    val style = if (dark) UIUserInterfaceStyle.UIUserInterfaceStyleDark else UIUserInterfaceStyle.UIUserInterfaceStyleLight
    UIApplication.sharedApplication.windows.filterIsInstance<UIWindow>().forEach { it.rootViewController?.overrideUserInterfaceStyle = style }
}

@OptIn(ExperimentalComposeUiApi::class)
@Composable
actual fun Back(on: Boolean, act: () -> Unit) = BackHandler(on, act)

fun screen(): UIViewController = ComposeUIViewController { Gray() }

actual class Pixels actual constructor(private val wide: Int, private val tall: Int) {
    private val kind = ImageInfo(wide, tall, ColorType.BGRA_8888, ColorAlphaType.OPAQUE)
    private val bytes = ByteArray(wide * tall * 4)

    actual fun show(colors: IntArray): ImageBitmap {
        colors.forEachIndexed { at, color -> for (k in 0..3) bytes[at * 4 + k] = (color shr (8 * k)).toByte() }
        return Bitmap().apply { installPixels(kind, bytes.copyOf(), wide * 4) }.asComposeImageBitmap()
    }
}

actual fun calm() = UIAccessibilityIsReduceMotionEnabled() || NSProcessInfo.processInfo.isLowPowerModeEnabled()
