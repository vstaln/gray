package id.alignment.gray

import com.google.firebase.FirebaseApp
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import id.alignment.gray.wire.Local
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

actual object Mailbox {
    actual val relay: String? by lazy {
        val id = context.resources.getIdentifier("push_relay", "string", context.packageName)
        val address = if (id == 0) "" else context.getString(id).trim().trimEnd('/')
        address.takeIf { it.startsWith("https://") && FirebaseApp.getApps(context).isNotEmpty() }
    }

    actual fun open() {
        // The address arrives in `Mail.onRegistered`. A phone without Google Play services never gets one.
        runCatching { FirebaseMessaging.getInstance().register() }
    }

    actual fun allow() = Local.allow()
}

class Mail : FirebaseMessagingService() {
    override fun onRegistered(installationId: String) = Push.reached(installationId)

    override fun onMessageReceived(message: RemoteMessage) {
        val news = Push.hear(message.data, Store("computers")["list"], ::unseal) ?: return
        if (Local.activity == null) Bell.tell(news)
    }
}

internal fun unseal(key: ByteArray, bound: String, sealed: ByteArray): ByteArray? = runCatching {
    Cipher.getInstance("AES/GCM/NoPadding").run {
        init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, sealed, 0, 12))
        updateAAD(bound.encodeToByteArray())
        doFinal(sealed, 12, sealed.size - 12)
    }
}.getOrNull()
