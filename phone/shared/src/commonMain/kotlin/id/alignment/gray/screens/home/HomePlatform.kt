package id.alignment.gray.screens.home

expect fun offset(at: Long): Long

expect fun share(name: String, bytes: ByteArray)

expect fun openIn(name: String, bytes: ByteArray)
