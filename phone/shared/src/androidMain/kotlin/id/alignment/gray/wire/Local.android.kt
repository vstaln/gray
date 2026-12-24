package id.alignment.gray.wire

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.FileObserver
import android.os.Process.killProcess
import android.system.Os
import id.alignment.gray.App
import id.alignment.gray.Keep
import id.alignment.gray.Store
import id.alignment.gray.context
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import kotlin.concurrent.thread
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.put

private const val KEY = "gray-here"
private const val RULES = """This Gray runs on an Android phone, inside the app's own private folder.
- The shell is Android's sh with toybox tools. There is no bash, git, node, python or compiler, and no package manager.
- Android refuses to run any program from this folder, so a downloaded or built program cannot be started. Shell scripts run with `sh file`.
- Say so plainly when a task needs one of these, and suggest running it on a computer instead.
"""

actual object Local {
    private val libs get() = File(context.applicationInfo.nativeLibraryDir)
    private val home by lazy { File(context.noBackupFilesDir, "home") }
    private val gray get() = File(home, ".gray")
    private val opened get() = File(home, ".open")
    private val store by lazy { Store("here") }
    private val port by lazy { ServerSocket(0, 1, InetAddress.getLoopbackAddress()).use { it.localPort } }
    private val tunnel by lazy { Tunnel() }
    private val turns = Mutex()
    private var child: Process? = null
    private var links: FileObserver? = null
    private var ending: Job? = null

    @Volatile
    private var said = ""
    var activity: Activity? = null

    actual val why: String? by lazy {
        if (listOf("libgray.so", "libremote.so").all { File(libs, it).canExecute() }) null
        else if ("arm64-v8a" in Build.SUPPORTED_ABIS) "This build of the app does not include Gray itself, so it runs on your computer and this app shows it."
        else "Gray cannot run on this phone's processor, so it runs on your computer and this app shows it."
    }
    actual val lacks = "It has sh, but no git, node or python"
    actual val folder: String? get() = File(home, "projects").path

    actual fun computer() = Computer(HERE, "http://127.0.0.1:$port", KEY, "This phone", home.path)

    actual suspend fun wake() = turns.withLock {
        withContext(Dispatchers.IO) {
            if (child?.isAlive == true) return@withContext
            sweep()
            prepare()
            said = ""
            val now = ProcessBuilder(File(libs, "libremote.so").path, "run", "--gray", File(libs, "libgray.so").path)
                .directory(home).redirectErrorStream(true).apply { environment() += surroundings() }.start()
            child = now
            now.outputStream.close()
            thread(isDaemon = true, name = "gray") { runCatching { now.inputStream.bufferedReader().forEachLine { said = it.take(300) } } }
            repeat(100) {
                if (!now.isAlive) throw Trouble("Gray did not start on this phone. ${said.ifEmpty { "It ended with ${now.exitValue()}." }}")
                if (runCatching { Socket(InetAddress.getLoopbackAddress(), port).close() }.isSuccess) return@withContext
                delay(100)
            }
            now.destroy()
            throw Trouble("Gray took too long to start on this phone.")
        }
    }

    actual fun stop() {
        child?.destroy()
        child = null
        sweep()
    }

    private fun sweep() = File("/proc").listFiles().orEmpty().forEach { entry ->
        val id = entry.name.toIntOrNull() ?: return@forEach
        val name = runCatching { File(entry, "cmdline").readText().substringBefore('\u0000') }.getOrNull().orEmpty()
        if (name.endsWith("/libgray.so") || name.endsWith("/libremote.so")) killProcess(id)
    }

    private fun surroundings() = mapOf(
        "HOME" to home.path,
        "GRAY_HOME" to gray.path,
        "GRAY_REMOTE_PORT" to "$port",
        "GRAY_NO_UPDATE_CHECK" to "1",
        "GRAY_AUTO_UPDATE" to "0",
        "GRAY_OPENED" to opened.path,
        "TMPDIR" to File(home, ".tmp").path,
        "SHELL" to "/system/bin/sh",
        "PATH" to "${File(home, ".bin").path}:/system/bin:/system/xbin",
        "HTTPS_PROXY" to tunnel.url,
        "https_proxy" to tunnel.url,
        "NO_PROXY" to "127.0.0.1,localhost",
        "no_proxy" to "127.0.0.1,localhost",
        "LANG" to "C.UTF-8",
    )

    private fun prepare() {
        val tmp = File(home, ".tmp")
        tmp.deleteRecursively()
        val bin = File(home, ".bin")
        bin.deleteRecursively()
        listOf(bin, tmp, opened, File(home, "projects"), File(gray, "remote"), File(gray, "plugins")).forEach { it.mkdirs() }
        listOf(home, gray).forEach { Os.chmod(it.path, 448) }
        listOf("gray" to "libgray.so", "gray-chatgpt" to "libchatgpt.so", "xdg-open" to "libopen.so").forEach { (name, lib) ->
            if (File(libs, lib).exists()) Os.symlink(File(libs, lib).path, File(bin, name).path)
        }
        File(home, "AGENTS.md").let { if (!it.exists()) it.writeText(RULES) }
        enrol()
        signIn(File(bin, "gray-chatgpt"))
        if (links == null) links = watcher().also { it.startWatching() }
    }

    private fun enrol() {
        val key = store["key"] ?: Keys.create(KEY).also { store["key"] = it }
        val device = row {
            put("id", HERE)
            put("name", "This phone")
            put("key", key)
            put("role", "full")
            put("added", clock() / 1000)
        }
        write(File(gray, "remote/devices.json"), JsonArray(listOf(device)).toString())
    }

    private fun signIn(program: File) {
        val lock = File(gray, "plugins/lock.json")
        if (!program.exists() || lock.exists()) return
        write(File(gray, "plugins/chatgpt-manifest.json"), CHATGPT)
        write(lock, """{"schema":1,"plugins":{"chatgpt":{"ecosystem":"binary","version":"0.1.2","argv":["${program.path}"],"enabled":true,"granted_capabilities":["provider.credentials"]}}}""")
    }

    private fun write(file: File, text: String) {
        file.writeText(text)
        Os.chmod(file.path, 384)
    }

    @Suppress("DEPRECATION")
    private fun watcher() = object : FileObserver(opened.path, CLOSE_WRITE) {
        override fun onEvent(event: Int, path: String?) {
            val file = File(opened, path ?: return)
            val link = Uri.parse(runCatching { file.readText().trim() }.getOrDefault(""))
            file.delete()
            if (link.scheme == "https") App.scope.launch {
                activity?.let { runCatching { it.startActivity(Intent(Intent.ACTION_VIEW, link)) } }
            }
        }
    }

    actual fun busy(on: Boolean, asking: Boolean) {
        ending?.cancel()
        if (on) {
            allow()
            runCatching { Keep.show(context, asking) }
        } else ending = App.scope.launch {
            delay(3000)
            Keep.hide(context)
        }
    }

    private fun allow() {
        val on = activity ?: return
        val may = Manifest.permission.POST_NOTIFICATIONS
        if (Build.VERSION.SDK_INT < 33 || store["asked"] != null || on.checkSelfPermission(may) == PackageManager.PERMISSION_GRANTED) return
        store["asked"] = "yes"
        on.requestPermissions(arrayOf(may), 7)
    }
}

private const val CHATGPT = """{"name":"chatgpt","version":"0.1.2","tools":[],"protocol":"1.2","capabilities":["provider.credentials"],"providers":[{"id":"chatgpt","name":"ChatGPT plan","transport":{"kind":"openai-responses","base_url":"https://api.openai.com/v1","authorization":{"kind":"bearer","secret_name":"access_token"},"request":{"prompt_cache_key":true,"warm_replay":false,"store":false,"include_reasoning_encrypted":true,"previous_response_id":false},"headers":[]},"auth_methods":[{"id":"chatgpt-plan","name":"Sign in with ChatGPT","kind":"oauth","operations":["login","refresh","revoke","models"]}]}]}"""
