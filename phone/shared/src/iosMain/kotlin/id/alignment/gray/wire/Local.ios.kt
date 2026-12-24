package id.alignment.gray.wire

actual object Local {
    actual val why: String? = "An iPhone does not let an app start other programs, so Gray runs on your computer and this app shows it."
    actual val lacks = ""
    actual val folder: String? = null
    actual fun computer() = Computer(HERE, "", "", "This phone")
    actual suspend fun wake() {}
    actual fun stop() {}
    actual fun busy(on: Boolean, asking: Boolean) {}
}
