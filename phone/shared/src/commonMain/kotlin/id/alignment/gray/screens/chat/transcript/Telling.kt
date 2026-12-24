package id.alignment.gray.screens.chat.transcript

import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.Clipboard
import id.alignment.gray.screens.home.Flash

class Telling(private val real: Clipboard) : Clipboard by real {
    override suspend fun setClipEntry(clipEntry: ClipEntry?) {
        real.setClipEntry(clipEntry)
        if (clipEntry != null) Flash.show("Copied")
    }
}
