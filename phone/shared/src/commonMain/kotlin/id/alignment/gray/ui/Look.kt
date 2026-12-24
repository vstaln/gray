package id.alignment.gray.ui

import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import id.alignment.gray.Bars
import id.alignment.gray.Store
import id.alignment.gray.res.Res
import id.alignment.gray.res.gray_mono_bold
import id.alignment.gray.res.gray_mono_regular
import id.alignment.gray.res.gray_sans_bold
import id.alignment.gray.res.gray_sans_bold_italic
import id.alignment.gray.res.gray_sans_italic
import id.alignment.gray.res.gray_sans_medium
import id.alignment.gray.res.gray_sans_regular
import id.alignment.gray.res.gray_sans_semibold
import org.jetbrains.compose.resources.Font

val graySans: FontFamily @Composable get() = FontFamily(
    Font(Res.font.gray_sans_regular),
    Font(Res.font.gray_sans_medium, FontWeight.Medium),
    Font(Res.font.gray_sans_semibold, FontWeight.SemiBold),
    Font(Res.font.gray_sans_bold, FontWeight.Bold),
    Font(Res.font.gray_sans_italic, style = FontStyle.Italic),
    Font(Res.font.gray_sans_bold_italic, FontWeight.Bold, FontStyle.Italic),
)
val grayMono: FontFamily @Composable get() = FontFamily(Font(Res.font.gray_mono_regular), Font(Res.font.gray_mono_bold, FontWeight.Bold))

@Immutable
data class Type(
    val body: TextStyle, val strong: TextStyle, val title: TextStyle, val large: TextStyle,
    val small: TextStyle, val code: TextStyle,
)

fun typeOf(sans: FontFamily, mono: FontFamily, text: Float = 16f, code: Float = 13f) = Type(
    body = TextStyle(fontFamily = sans, fontSize = text.sp, lineHeight = (text * 1.5f).sp),
    strong = TextStyle(fontFamily = sans, fontSize = text.sp, lineHeight = (text * 1.5f).sp, fontWeight = FontWeight.Medium),
    title = TextStyle(fontFamily = sans, fontSize = 17.sp, lineHeight = 24.sp, fontWeight = FontWeight.Medium),
    large = TextStyle(fontFamily = sans, fontSize = 26.sp, lineHeight = 33.sp, fontWeight = FontWeight.Medium),
    small = TextStyle(fontFamily = sans, fontSize = 13.sp, lineHeight = 18.sp),
    code = TextStyle(fontFamily = mono, fontSize = code.sp, lineHeight = (code * 1.55f).sp),
)

object Looks {
    private val store = Store("look")
    var mode by mutableStateOf(store["mode"] ?: "System")
        private set
    var darkTheme by mutableStateOf(store["dark"] ?: "Gray")
        private set
    var lightTheme by mutableStateOf(store["light"] ?: "Gray")
        private set

    fun wear(mode: String = this.mode, dark: String = darkTheme, light: String = lightTheme) {
        this.mode = mode
        darkTheme = dark
        lightTheme = light
        store["mode"] = mode
        store["dark"] = dark
        store["light"] = light
    }
}

val LocalShade = compositionLocalOf { Mix.built("Gray", true) }
val LocalType = compositionLocalOf<Type> { error("no type") }

val shade: Shade @Composable get() = LocalShade.current
val type: Type @Composable get() = LocalType.current

@Composable
fun Look(content: @Composable () -> Unit) {
    val dark = when (Looks.mode) {
        "Dark" -> true
        "Light" -> false
        else -> isSystemInDarkTheme()
    }
    val name = if (dark) Looks.darkTheme else Looks.lightTheme
    val shade = remember(name, dark) { Mix.built(name, dark) }
    val scheme = (if (dark) darkColorScheme() else lightColorScheme()).copy(
        primary = shade.accent, onPrimary = shade.onAccent, background = shade.page, onBackground = shade.text,
        surface = shade.page, onSurface = shade.text, surfaceContainerLow = shade.frame, onSurfaceVariant = shade.mute,
        outline = shade.line, error = shade.del,
    )
    Bars(dark)
    val sans = graySans
    val mono = grayMono
    val type = remember(sans, mono) { typeOf(sans, mono) }
    MaterialTheme(colorScheme = scheme) {
        CompositionLocalProvider(
            LocalShade provides shade,
            LocalType provides type,
            LocalIndication provides ripple(color = shade.text),
            LocalTextSelectionColors provides TextSelectionColors(shade.accent, shade.accent.copy(alpha = 0.32f)),
            content = content,
        )
    }
}
