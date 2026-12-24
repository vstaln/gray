@file:OptIn(ExperimentalForeignApi::class)

package id.alignment.gray.screens.chat.dock

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.KeyEvent
import kotlin.math.min
import kotlinx.cinterop.ByteVar
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.plus
import kotlinx.cinterop.reinterpret
import kotlinx.cinterop.usePinned
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import platform.Foundation.NSData
import platform.Foundation.NSItemProvider
import platform.Foundation.NSURL
import platform.Foundation.dataWithContentsOfURL
import platform.PhotosUI.PHPickerConfiguration
import platform.PhotosUI.PHPickerConfigurationAssetRepresentationModeCompatible
import platform.PhotosUI.PHPickerFilter
import platform.PhotosUI.PHPickerResult
import platform.PhotosUI.PHPickerViewController
import platform.PhotosUI.PHPickerViewControllerDelegateProtocol
import platform.UIKit.UIApplication
import platform.UIKit.UIDocumentPickerDelegateProtocol
import platform.UIKit.UIDocumentPickerViewController
import platform.UIKit.UIImage
import platform.UIKit.UIImageJPEGRepresentation
import platform.UIKit.UIImagePNGRepresentation
import platform.UIKit.UIImagePickerController
import platform.UIKit.UIImagePickerControllerDelegateProtocol
import platform.UIKit.UIImagePickerControllerOriginalImage
import platform.UIKit.UIImagePickerControllerSourceType
import platform.UIKit.UINavigationControllerDelegateProtocol
import platform.UIKit.UIPasteboard
import platform.UIKit.UIViewController
import platform.UIKit.UIWindow
import platform.UniformTypeIdentifiers.UTTypeGIF
import platform.UniformTypeIdentifiers.UTTypeItem
import platform.UniformTypeIdentifiers.UTTypeJPEG
import platform.UniformTypeIdentifiers.UTTypePNG
import platform.UniformTypeIdentifiers.UTTypeWebP
import platform.darwin.NSObject
import platform.darwin.dispatch_async
import platform.darwin.dispatch_get_main_queue
import platform.posix.memcpy

private fun NSData.slice(at: Int, size: Int): ByteArray {
    val from = bytes ?: return ByteArray(0)
    val all = from.reinterpret<ByteVar>()
    return ByteArray(size).also { out -> if (size > 0) out.usePinned { memcpy(it.addressOf(0), all + at, size.toULong()) } }
}

private fun picked(name: String, data: NSData): Picked {
    val size = data.length.toInt()
    return Picked(name, size.toLong()) {
        flow {
            var at = 0
            while (at < size) {
                val part = data.slice(at, min(PART, size - at))
                emit(part)
                at += part.size
            }
        }.flowOn(Dispatchers.IO)
    }
}

private fun picked(url: NSURL): Picked? = NSData.dataWithContentsOfURL(url)?.let { picked(url.lastPathComponent ?: "file", it) }

private fun top(): UIViewController? {
    val windows = UIApplication.sharedApplication.windows.filterIsInstance<UIWindow>()
    var now = (windows.firstOrNull { it.isKeyWindow() } ?: windows.firstOrNull())?.rootViewController
    while (now?.presentedViewController != null) now = now.presentedViewController
    return now
}

private class Pickers(val wrong: (String) -> Unit, val found: (List<Picked>) -> Unit) :
    NSObject(), PHPickerViewControllerDelegateProtocol, UIDocumentPickerDelegateProtocol,
    UIImagePickerControllerDelegateProtocol, UINavigationControllerDelegateProtocol {

    fun open(source: Source) {
        val made: UIViewController = when (source) {
            Source.Photos -> {
                val wanted = PHPickerConfiguration().also {
                    it.selectionLimit = 0
                    it.filter = PHPickerFilter.imagesFilter
                    it.preferredAssetRepresentationMode = PHPickerConfigurationAssetRepresentationModeCompatible
                }
                PHPickerViewController(wanted).also { it.delegate = this }
            }
            Source.Camera -> {
                val camera = UIImagePickerControllerSourceType.UIImagePickerControllerSourceTypeCamera
                if (!UIImagePickerController.isSourceTypeAvailable(camera)) return wrong("There is no camera on this phone.")
                UIImagePickerController().also {
                    it.sourceType = camera
                    it.delegate = this
                }
            }
            Source.Files -> UIDocumentPickerViewController(forOpeningContentTypes = listOf(UTTypeItem), asCopy = true).also {
                it.allowsMultipleSelection = true
                it.delegate = this
            }
        }
        top()?.presentViewController(made, true, null) ?: wrong("The file chooser could not be opened. Type @ and the name of the file.")
    }

    override fun picker(picker: PHPickerViewController, didFinishPicking: List<*>) {
        picker.dismissViewControllerAnimated(true, null)
        didFinishPicking.filterIsInstance<PHPickerResult>().forEach { load(it.itemProvider) }
    }

    private fun load(item: NSItemProvider) {
        val kinds = listOf(UTTypeGIF to "gif", UTTypeWebP to "webp", UTTypePNG to "png", UTTypeJPEG to "jpg")
        val (kind, end) = kinds.firstOrNull { item.hasItemConformingToTypeIdentifier(it.first.identifier) } ?: kinds.last()
        val name = "${item.suggestedName ?: "photo"}.$end"
        item.loadDataRepresentationForTypeIdentifier(kind.identifier) { data, _ ->
            dispatch_async(dispatch_get_main_queue()) {
                if (data != null) found(listOf(picked(name, data))) else wrong("The picture could not be read.")
            }
        }
    }

    override fun documentPicker(controller: UIDocumentPickerViewController, didPickDocumentsAtURLs: List<*>) =
        found(didPickDocumentsAtURLs.filterIsInstance<NSURL>().mapNotNull(::picked))

    override fun imagePickerController(picker: UIImagePickerController, didFinishPickingMediaWithInfo: Map<Any?, *>) {
        picker.dismissViewControllerAnimated(true, null)
        val image = didFinishPickingMediaWithInfo[UIImagePickerControllerOriginalImage] as? UIImage
        image?.let { UIImageJPEGRepresentation(it, 0.92) }?.let { found(listOf(picked("photo.jpg", it))) }
    }

    override fun imagePickerControllerDidCancel(picker: UIImagePickerController) = picker.dismissViewControllerAnimated(true, null)
}

@Composable
actual fun picker(wrong: (String) -> Unit, found: (List<Picked>) -> Unit): (Source) -> Unit {
    val sorry = rememberUpdatedState(wrong)
    val take = rememberUpdatedState(found)
    val pickers = remember { Pickers({ sorry.value(it) }, { take.value(it) }) }
    return pickers::open
}

@Composable
actual fun Modifier.pasted(found: (List<Picked>) -> Unit): Modifier = this

actual fun copied(): Boolean = UIPasteboard.generalPasteboard.hasImages

actual fun paste(): List<Picked> =
    listOfNotNull(UIPasteboard.generalPasteboard.image?.let(::UIImagePNGRepresentation)?.let { picked("pasted.png", it) })

actual val KeyEvent.hard: Boolean get() = true
