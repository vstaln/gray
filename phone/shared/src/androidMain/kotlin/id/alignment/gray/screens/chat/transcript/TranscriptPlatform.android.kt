package id.alignment.gray.screens.chat.transcript

import android.content.ClipData
import android.content.Intent
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import id.alignment.gray.context
import java.io.File

actual fun openPicture(name: String, bytes: ByteArray) {
    val folder = File(context.cacheDir, "shared/out").apply { deleteRecursively(); mkdirs() }
    val file = File(folder, File(name).name.ifEmpty { "picture.png" }).apply { writeBytes(bytes) }
    val uri = FileProvider.getUriForFile(context, "id.alignment.gray.files", file)
    val kind = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "image/*"
    val send = Intent(Intent.ACTION_SEND).setType(kind).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = ClipData.newRawUri(name, uri)
    context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}
