package id.alignment.gray.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

private fun drawn(vararg paths: Pair<String, Boolean>): ImageVector {
    val made = ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
    for ((path, stroked) in paths) made.addPath(
        pathData = addPathNodes(path),
        fill = if (stroked) null else SolidColor(Color.Black),
        stroke = if (stroked) SolidColor(Color.Black) else null,
        strokeLineWidth = if (stroked) 1.7f else 0f,
        strokeLineCap = StrokeCap.Butt,
        strokeLineJoin = StrokeJoin.Miter,
    )
    return made.build()
}

object Icons {
    val Archive by lazy { drawn("M3.5 4.5H20.5V9H3.5ZM5 9V20H19V9M9.5 13H14.5" to true) }
    val ArrowDown by lazy { drawn("M12 4.5V19M5.5 12.5L12 19L18.5 12.5" to true) }
    val ArrowUp by lazy { drawn("M12 19.5V5M5.5 11.5L12 5L18.5 11.5" to true) }
    val Bell by lazy { drawn("M3.5 17H20.5M6 17V9L9 4H15L18 9V17M9.5 20.25H14.5" to true) }
    val Bot by lazy { drawn("M4 8H20V20H4ZM12 8V3.5M9 12V16M15 12V16" to true) }
    val Branch by lazy { drawn("M10.25 6.25L8.62 9.06L5.38 9.06L3.75 6.25L5.38 3.44L8.62 3.44ZM10.25 17.75L8.62 20.56L5.38 20.56L3.75 17.75L5.38 14.94L8.62 14.94ZM20.25 7.5L18.62 10.31L15.38 10.31L13.75 7.5L15.38 4.69L18.62 4.69ZM7 9V15M17 10.3V11.5L14.5 14H7" to true) }
    val Chart by lazy { drawn("M3.5 20H20.5M6.5 19V12M12 19V4M17.5 19V8.5" to true) }
    val Check by lazy { drawn("M4.5 12.5L9.5 17.5L19.5 6.5" to true) }
    val ChevronDown by lazy { drawn("M6 9L12 15L18 9" to true) }
    val ChevronLeft by lazy { drawn("M15 6L9 12L15 18" to true) }
    val ChevronRight by lazy { drawn("M9 6L15 12L9 18" to true) }
    val CircleX by lazy { drawn("M21 12L16.5 19.79L7.5 19.79L3 12L7.5 4.21L16.5 4.21ZM9 9L15 15M15 9L9 15" to true) }
    val Clip by lazy { drawn("M17.5 8V16L14.75 20.25H9.25L6.5 16V7L8.5 3.75H12L14 7V16.5H10V8" to true) }
    val Clock by lazy { drawn("M21 12L16.5 19.79L7.5 19.79L3 12L7.5 4.21L16.5 4.21ZM12 7.5V12L15.5 14" to true) }
    val Close by lazy { drawn("M6 6L18 18M18 6L6 18" to true) }
    val Columns by lazy { drawn("M4 4H20V20H4ZM12 4V20" to true) }
    val Compose by lazy { drawn("M11.5 4.5H4.5V19.5H19.5V12.5M17.5 3.5L20.5 6.5L12.5 14.5H9.5V11.5Z" to true) }
    val Computer by lazy { drawn("M3.5 4.5H20.5V16H3.5ZM12 16V20M8 20H16" to true) }
    val Copy by lazy { drawn("M8.5 8.5H20.5V20.5H8.5ZM15.5 8.5V3.5H3.5V15.5H8.5" to true) }
    val Database by lazy { drawn("M4 6L8 3.5H16L20 6L16 8.5H8ZM4 6V18L8 20.5H16L20 18V6M4 12L8 14.5H16L20 12" to true) }
    val DiscordSource by lazy { drawn("M4 4.5H20V16.5H11.5L6.5 20.5V16.5H4Z" to true) }
    val Effort by lazy { drawn("M4 14H8V20H4ZM10 9H14V20H10ZM16 4H20V20H16Z" to false) }
    val Expand by lazy { drawn("M4 10V4H10M14 4H20V10M20 14V20H14M10 20H4V14" to true) }
    val ExternalLink by lazy { drawn("M10 5H4V20H19V14M13 4H20V11M20 4L11 13" to true) }
    val Eye by lazy { drawn("M3 12L8 6H16L21 12L16 18H8Z" to true, "M15.5 12L13.75 15.03L10.25 15.03L8.5 12L10.25 8.97L13.75 8.97Z" to false) }
    val FileText by lazy { drawn("M5 3H14L19 8V21H5ZM13.5 3V8.5H19M8.5 13H15.5M8.5 17H13" to true) }
    val File by lazy { drawn("M5 3H14L19 8V21H5ZM13.5 3V8.5H19" to true) }
    val FolderOpen by lazy { drawn("M18.5 11.5V8H11L9 4.5H3V19.5H16.5L21 11.5H7.5L3.4 18.8" to true) }
    val Folder by lazy { drawn("M3 19.5V4.5H9L11 8H21V19.5Z" to true) }
    val Hexagon by lazy { drawn("M1 12L6.5 2.4H17.5L23 12L17.5 21.6H6.5Z" to false) }
    val Image by lazy { drawn("M4 4H20V20H4ZM4 17.5L9.25 11.5L16.5 20" to true, "M13.75 7H17V10.25H13.75Z" to false) }
    val Inbox by lazy { drawn("M4 4H20V20H4ZM4 13H8L9.75 16H14.25L16 13H20" to true) }
    val Message by lazy { drawn("M4 4.5H20V16.5H12.5L8 20.5V16.5H4Z" to true) }
    val Minus by lazy { drawn("M4 12H20" to true) }
    val More by lazy { drawn("M3 10.25H6.5V13.75H3ZM10.25 10.25H13.75V13.75H10.25ZM17.5 10.25H21V13.75H17.5Z" to false) }
    val PanelLeft by lazy { drawn("M4 4H20V20H4ZM9.5 4V20" to true) }
    val Phone by lazy { drawn("M7 3H17V21H7ZM11 18H13" to true) }
    val Pin by lazy { drawn("M7.5 4H16.5M9.5 4V10L6.5 15H17.5L14.5 10V4M12 15V21" to true) }
    val Plug by lazy { drawn("M9 3V8M15 3V8M6 8H18V11.5L15 16.5H9L6 11.5ZM12 16.5V21" to true) }
    val Plus by lazy { drawn("M12 4.5V19.5M4.5 12H19.5" to true) }
    val Refresh by lazy { drawn("M18 15.46L16 18.93H8L4 12L8 5.07H16L19.25 10.7M20 5.5V11H14.5" to true) }
    val Rows by lazy { drawn("M4 4H20V20H4ZM4 12H20" to true) }
    val Search by lazy { drawn("M18 10.5L14.25 17L6.75 17L3 10.5L6.75 4L14.25 4ZM15 15.7L20.5 20.5" to true) }
    val Settings by lazy { drawn("M3.5 7.5H12M19 7.5H20.5M3.5 16.5H5M12 16.5H20.5M19 7.5L17.25 10.53L13.75 10.53L12 7.5L13.75 4.47L17.25 4.47ZM12 16.5L10.25 19.53L6.75 19.53L5 16.5L6.75 13.47L10.25 13.47Z" to true) }
    val SquareTerminal by lazy { drawn("M4 4H20V20H4ZM7.5 8.5L11 12L7.5 15.5M12.5 15.5H17" to true) }
    val Square by lazy { drawn("M6.5 6.5H17.5V17.5H6.5Z" to false) }
    val Subagents by lazy { drawn("M9 3.5H15V8.5H9ZM3.5 15.5H9.5V20.5H3.5ZM14.5 15.5H20.5V20.5H14.5ZM12 8.5V12M6.5 15.5V12H17.5V15.5" to true) }
    val Table by lazy { drawn("M4 4H20V20H4ZM4 9.5H20M4 14.75H20M10 9.5V20" to true) }
    val Tasks by lazy { drawn("M3 7L5.75 9.75L10.5 4.5M13.5 7H21M3.75 14H9.75V20H3.75ZM13.5 17H21" to true) }
    val TelegramSource by lazy { drawn("M3.5 10.5L20.5 4L17 19.5L10.5 14.5ZM20.5 4L10.5 14.5V20.5L13.75 17" to true) }
    val Theme by lazy { drawn("M21 12L16.5 19.79L7.5 19.79L3 12L7.5 4.21L16.5 4.21Z" to true, "M12 4.21H16.5L21 12L16.5 19.79H12Z" to false) }
    val Undo by lazy { drawn("M9 4.5L4 9.5L9 14.5M4 9.5H20V19H10" to true) }
    val Voice by lazy { drawn("M9 5L10.25 3H13.75L15 5V11.5L13.75 13.5H10.25L9 11.5ZM5.5 10V12.5L8.75 17.5H15.25L18.5 12.5V10M12 17.5V21" to true) }
    val Warning by lazy { drawn("M12 4L21 20H3ZM12 10V14.5M12 16V18" to true) }
    val Working by lazy { drawn("M19.6 7.8L22 12L17 20.7H7L2 12L7 3.3H16" to true) }
}
