package id.alignment.gray.screens.home

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import id.alignment.gray.context
import java.io.File
import java.util.TimeZone

actual fun offset(at: Long): Long = TimeZone.getDefault().getOffset(at).toLong()

private fun place(name: String, bytes: ByteArray): Uri {
    val folder = File(context.cacheDir, "shared/out").apply { deleteRecursively(); mkdirs() }
    val file = File(folder, File(name).name.ifEmpty { "file" })
    file.writeBytes(bytes)
    return FileProvider.getUriForFile(context, "id.alignment.gray.files", file)
}

private fun kind(name: String) =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "text/plain"

actual fun share(name: String, bytes: ByteArray) {
    val uri = place(name, bytes)
    val send = Intent(Intent.ACTION_SEND).setType(kind(name)).putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = android.content.ClipData.newRawUri(name, uri)
    context.startActivity(Intent.createChooser(send, name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

actual fun openIn(name: String, bytes: ByteArray) {
    val open = Intent(Intent.ACTION_VIEW).setDataAndType(place(name, bytes), kind(name))
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
    try {
        context.startActivity(open)
    } catch (_: ActivityNotFoundException) {
        share(name, bytes)
    }
}
