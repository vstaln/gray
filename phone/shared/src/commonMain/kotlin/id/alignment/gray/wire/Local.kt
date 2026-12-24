package id.alignment.gray.wire


const val HERE = "here"
const val NOWHERE = "nowhere"

expect object Local {
    val why: String?
    val lacks: String
    val folder: String?
    fun computer(): Computer
    suspend fun wake()
    fun stop()
    fun busy(on: Boolean, asking: Boolean)
}

val Wire.here get() = computer.id == HERE
val Wire.nowhere get() = computer.id == NOWHERE
val Wire.whom get() = if (here) "Gray on this phone" else "your computer"
val Wire.origin get() = if (here) Local.folder else home
