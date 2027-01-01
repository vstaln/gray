package id.alignment.gray.screens.chat.dock

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.ClipboardManager
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.OpenableColumns
import android.view.KeyCharacterMap
import android.view.KeyEvent.FLAG_SOFT_KEYBOARD
import android.webkit.MimeTypeMap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.activity.result.contract.ActivityResultContracts.TakePicture
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.KeyEvent
import androidx.core.content.FileProvider
import id.alignment.gray.context
import java.io.ByteArrayOutputStream
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn

private const val DAY = 86_400_000L
private val shown = setOf("image/png", "image/jpeg", "image/gif", "image/webp")

private fun picked(uri: Uri): Picked {
    val resolver = context.contentResolver
    val kind = resolver.getType(uri)
    var name = uri.lastPathSegment?.substringAfterLast('/') ?: "file"
    var size: Long? = null
    runCatching {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use {
            if (it.moveToFirst()) {
                it.getString(0)?.let { said -> name = said }
                if (!it.isNull(1)) size = it.getLong(1)
            }
        }
    }
    if (kind?.startsWith("image/") == true && kind != "image/svg+xml" && kind !in shown) {
        return Picked("${name.substringBeforeLast('.')}.jpg", null) { flow { emitAll(split(jpeg(uri))) }.flowOn(Dispatchers.IO) }
    }
    val end = MimeTypeMap.getSingleton().getExtensionFromMimeType(kind)
    if (end != null && (!name.contains('.') || kind in shown && !picture(name))) name = "$name.$end"
    return Picked(name, size) {
        flow {
            val input = resolver.openInputStream(uri) ?: error("The file could not be read.")
            input.use {
                val part = ByteArray(PART)
                while (true) {
                    var held = 0
                    while (held < PART) {
                        val n = it.read(part, held, PART - held)
                        if (n < 0) break
                        held += n
                    }
                    if (held > 0) emit(part.copyOf(held))
                    if (held < PART) break
                }
            }
        }.flowOn(Dispatchers.IO)
    }
}

private fun jpeg(uri: Uri): ByteArray {
    val image = ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, uri)) { it, _, _ ->
        it.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
    }
    return ByteArrayOutputStream().also { image.compress(Bitmap.CompressFormat.JPEG, 92, it) }.toByteArray()
}

@Composable
actual fun picker(wrong: (String) -> Unit, found: (List<Picked>) -> Unit): (Source) -> Unit {
    var shot by rememberSaveable { mutableStateOf<String?>(null) }
    val photos = rememberLauncherForActivityResult(PickMultipleVisualMedia()) { uris -> found(uris.map(::picked)) }
    val files = rememberLauncherForActivityResult(OpenMultipleDocuments()) { uris -> found(uris.map(::picked)) }
    val camera = rememberLauncherForActivityResult(TakePicture()) { done ->
        val uri = shot
        if (done && uri != null) found(listOf(picked(Uri.parse(uri))))
    }
    val shoot = {
        val folder = File(context.cacheDir, "shared").apply { mkdirs() }
        val old = System.currentTimeMillis() - DAY
        folder.listFiles { file -> file.isFile && file.lastModified() < old }?.forEach { it.delete() }
        val uri = FileProvider.getUriForFile(context, "id.alignment.gray.files", File(folder, "photo-${System.currentTimeMillis()}.jpg"))
        shot = uri.toString()
        try {
            camera.launch(uri)
        } catch (_: ActivityNotFoundException) {
            wrong("There is no camera app on this phone.")
        }
    }
    val allow = rememberLauncherForActivityResult(RequestPermission()) { ok ->
        if (ok) shoot() else wrong("Gray may not use the camera. Allow it in the settings of this phone.")
    }
    return { source ->
        try {
            when (source) {
                Source.Photos -> photos.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
                Source.Files -> files.launch(arrayOf("*/*"))
                Source.Camera ->
                    if (context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) shoot()
                    else allow.launch(Manifest.permission.CAMERA)
            }
        } catch (_: ActivityNotFoundException) {
            wrong("The file chooser could not be opened. Type @ and the name of the file.")
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
actual fun Modifier.pasted(found: (List<Picked>) -> Unit): Modifier = contentReceiver { content ->
    val pictures = ArrayList<Uri>()
    val rest = content.consume { item ->
        val uri = item.uri
        val ours = uri != null && context.contentResolver.getType(uri)?.startsWith("image/") == true
        if (ours) pictures += uri
        ours
    }
    if (pictures.isNotEmpty()) found(pictures.map(::picked))
    rest
}

private val board get() = context.getSystemService(ClipboardManager::class.java)

actual fun copied(): Boolean = board.primaryClipDescription?.hasMimeType("image/*") == true

actual fun paste(): List<Picked> {
    val clip = board.primaryClip ?: return emptyList()
    return (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }.map(::picked)
}

actual val KeyEvent.hard: Boolean
    get() = nativeKeyEvent.flags and FLAG_SOFT_KEYBOARD == 0 && nativeKeyEvent.deviceId != KeyCharacterMap.VIRTUAL_KEYBOARD
