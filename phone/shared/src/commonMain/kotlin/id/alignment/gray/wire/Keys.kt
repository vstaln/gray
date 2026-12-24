package id.alignment.gray.wire

import id.alignment.gray.Vault
import kotlin.io.encoding.Base64

object Keys {
    private val url = Base64.UrlSafe.withPadding(Base64.PaddingOption.ABSENT)

    fun create(alias: String): String = url.encode(Vault.create(alias))

    fun sign(alias: String, text: String): String = url.encode(plain(Vault.sign(alias, text.encodeToByteArray())))

    fun forget(alias: String) = Vault.forget(alias)

    fun code(secret: String, key: String): String {
        val hash = Vault.sha256("gray-remote-code\n$secret\n$key".encodeToByteArray())
        val number = hash.take(4).fold(0L) { all, byte -> all shl 8 or (byte.toLong() and 0xff) } % 1_000_000
        val digits = number.toString().padStart(6, '0')
        return "${digits.take(3)} ${digits.drop(3)}"
    }

    private fun plain(der: ByteArray): ByteArray {
        var at = 2
        fun next(): ByteArray {
            val from = at + 2
            at = from + der[at + 1]
            val number = der.copyOfRange(from, at).dropWhile { it == 0.toByte() }.toByteArray()
            return ByteArray(32 - number.size) + number
        }
        return next() + next()
    }
}
