package brisa.app

import androidx.annotation.DrawableRes
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.Hyphens
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import brisa.core.Look

/** The roles of Brisa's palette, as on the desktop (`app/src/theme.rs`). */
@Immutable
class Palette(
    val dark: Boolean,
    val background: Color,
    val surface: Color,
    val raised: Color,
    val line: Color,
    val text: Color,
    val muted: Color,
    val accent: Color,
    val onAccent: Color,
    val selection: Color,
    val danger: Color,
    val onDanger: Color,
    val warning: Color,
    /** In the order of the categories; the first five as on the desktop. */
    val categories: List<Color>,
    /** The user's colors, red to blue. */
    val marks: List<Color>,
)

private val Dark = Palette(
    dark = true,
    background = Color(0xff14181d),
    surface = Color(0xff1a1f26),
    raised = Color(0xff212730),
    line = Color(0xff2b323c),
    text = Color(0xffdce3ea),
    muted = Color(0xff97a3b0),
    accent = Color(0xff5cb8c4),
    onAccent = Color(0xff0d1a1c),
    selection = Color(0xff26414a),
    danger = Color(0xffe5736b),
    onDanger = Color(0xff2a0f0c),
    warning = Color(0xffe3b45e),
    categories = listOf(0xffe08a5f, 0xff5ea4e3, 0xffa98be6, 0xff6cc09b, 0xffd98cb6, 0xffb5c26a, 0xff9db4cf, 0xffc9ab90).map { Color(it) },
    marks = listOf(0xffef6461, 0xfff0a04b, 0xffe6cb45, 0xff5dc48a, 0xff5b9cf0).map { Color(it) },
)

private val Light = Palette(
    dark = false,
    background = Color(0xfffbfcfd),
    surface = Color(0xffeef2f5),
    raised = Color(0xffffffff),
    line = Color(0xffd8dee5),
    text = Color(0xff1c242c),
    muted = Color(0xff5d6976),
    accent = Color(0xff16808d),
    onAccent = Color(0xffffffff),
    selection = Color(0xffc4e3e7),
    danger = Color(0xffc23b2e),
    onDanger = Color(0xffffffff),
    warning = Color(0xff8f5600),
    categories = listOf(0xffb0521e, 0xff2b70bd, 0xff7552c4, 0xff1f7a54, 0xffb0467f, 0xff66730f, 0xff4d6a8a, 0xff7d6048).map { Color(it) },
    marks = listOf(0xffd63c35, 0xffd9791a, 0xffc9a50a, 0xff25965a, 0xff2f74d0).map { Color(it) },
)

private val LocalPalette = staticCompositionLocalOf { Dark }

/** The colors in use. */
val palette: Palette @Composable get() = LocalPalette.current

private val Inter = FontFamily(
    listOf(400, 500, 600, 700).map {
        Font(
            R.font.inter,
            FontWeight(it),
            variationSettings = FontVariation.Settings(FontVariation.weight(it)),
        )
    },
)

/** Every text style: a size, a line height, a weight. */
object Type {
    private fun style(size: Int, line: Float, weight: Int = 400) = TextStyle(
        fontFamily = Inter,
        fontSize = size.sp,
        lineHeight = (size * line).sp,
        fontWeight = FontWeight(weight),
    )

    val tiny = style(10, 1.2f, 600)
    val small = style(13, 1.4f)
    val smallStrong = style(13, 1.4f, 600)
    val source = style(15, 1.25f, 600)
    val chip = style(15, 1.3f, 500)
    val button = style(15, 1.3f, 600)
    val body = style(16, 1.5f)
    val bodyStrong = style(16, 1.5f, 500)
    val reading = style(17, 1.6f).copy(lineBreak = LineBreak.Paragraph)
    val heading = style(19, 1.3f, 600)
    val teaser = style(15, 1.45f)
    val tile = style(15, 1.3f, 600).copy(hyphens = Hyphens.Auto, lineBreak = LineBreak.Heading)
    val tileBig = style(22, 1.2f, 600).copy(hyphens = Hyphens.Auto, lineBreak = LineBreak.Heading)
    val row = style(16, 1.28f, 600).copy(hyphens = Hyphens.Auto)
    val title = style(26, 1.17f, 700)
        .copy(letterSpacing = (-0.26).sp, hyphens = Hyphens.Auto, lineBreak = LineBreak.Heading)
    val page = style(20, 1.3f, 600)
}

@Composable
fun isDark(look: Look): Boolean = when (look) {
    Look.SYSTEM -> isSystemInDarkTheme()
    Look.LIGHT -> false
    Look.DARK -> true
}

@Composable
fun BrisaTheme(dark: Boolean, content: @Composable () -> Unit) {
    val p = if (dark) Dark else Light
    // What Material's own parts (ripple, fields, the pull indicator) use.
    val scheme = (if (dark) darkColorScheme() else lightColorScheme()).copy(
        primary = p.accent,
        onPrimary = p.onAccent,
        background = p.background,
        onBackground = p.text,
        surface = p.background,
        onSurface = p.text,
        surfaceVariant = p.surface,
        onSurfaceVariant = p.muted,
        surfaceContainerHigh = p.raised,
        surfaceContainerHighest = p.raised,
        outline = p.line,
        error = p.danger,
        onError = p.onDanger,
    )
    MaterialTheme(scheme, typography = Typography(bodyLarge = Type.body)) {
        CompositionLocalProvider(LocalPalette provides p, content = content)
    }
}

/** A Phosphor icon; `label` only if no text beside it says the same. */
@Composable
fun Ph(
    @DrawableRes icon: Int,
    label: String?,
    modifier: Modifier = Modifier,
    size: Dp = 22.dp,
    tint: Color = palette.text,
) = Icon(painterResource(icon), label, modifier.size(size), tint)
