package id.alignment.gray.wire

import java.io.InputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import kotlin.concurrent.thread

class Tunnel {
    private val door = ServerSocket(0, 50, InetAddress.getLoopbackAddress())
    private val word = ByteArray(24).also(SecureRandom()::nextBytes).let { Base64.getUrlEncoder().withoutPadding().encodeToString(it) }
    private val pass = "Basic ${Base64.getEncoder().encodeToString("gray:$word".toByteArray())}".toByteArray()
    val url = "http://gray:$word@127.0.0.1:${door.localPort}"

    init {
        thread(isDaemon = true, name = "tunnel") {
            while (true) {
                val near = door.accept()
                thread(isDaemon = true, name = "tunnel") { runCatching { near.use(::serve) } }
            }
        }
    }

    private fun serve(near: Socket) {
        near.soTimeout = 10_000
        val head = head(near.getInputStream()).split("\r\n")
        val asked = head.first().split(' ')
        fun refuse(why: String) = near.getOutputStream().write("HTTP/1.1 $why\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".toByteArray())
        val said = head.firstOrNull { it.startsWith("proxy-authorization:", true) }?.substringAfter(':')?.trim().orEmpty()
        if (!MessageDigest.isEqual(said.toByteArray(), pass)) return refuse("407 Proxy Authentication Required")
        if (asked.size != 3 || asked[0] != "CONNECT") return refuse("405 Method Not Allowed")
        val port = asked[1].substringAfterLast(':').toIntOrNull()?.takeIf { it in 1..65535 } ?: return refuse("400 Bad Request")
        val far = reach(asked[1].substringBeforeLast(':').trim('[', ']'), port) ?: return refuse("502 Bad Gateway")
        far.use {
            near.soTimeout = 0
            near.tcpNoDelay = true
            near.getOutputStream().write("HTTP/1.1 200 OK\r\n\r\n".toByteArray())
            val up = thread(isDaemon = true, name = "tunnel") { pour(near, far) }
            pour(far, near)
            up.join()
        }
    }

    private fun head(from: InputStream): String {
        val text = StringBuilder()
        while (!text.endsWith("\r\n\r\n")) {
            val byte = from.read()
            check(byte >= 0 && text.length < 8192)
            text.append(byte.toChar())
        }
        return text.toString()
    }

    private fun reach(host: String, port: Int): Socket? = runCatching { InetAddress.getAllByName(host) }.getOrNull()?.firstNotNullOfOrNull { place ->
        val far = Socket()
        runCatching {
            far.tcpNoDelay = true
            far.connect(InetSocketAddress(place, port), 8_000)
            far
        }.onFailure { far.close() }.getOrNull()
    }

    private fun pour(from: Socket, to: Socket) {
        runCatching { from.getInputStream().copyTo(to.getOutputStream(), 32 * 1024) }
            .onSuccess { runCatching { to.shutdownOutput() } }
            .onFailure { runCatching { from.close() }; runCatching { to.close() } }
    }
}
