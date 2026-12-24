package id.alignment.gray.screens.chat

data class Note(val path: String, val lines: String, val quote: String, val text: String) {
    val label get() = "${path.substringAfterLast('/')}, $lines"

    fun quoted(): String {
        val fence = fence(quote)
        return "$path, $lines:\n$fence\n${quote.trimEnd('\n')}\n$fence\n$text"
    }
}

fun fence(text: String) = "`".repeat(maxOf(2, Regex("`+").findAll(text).maxOfOrNull { it.value.length } ?: 0) + 1)
