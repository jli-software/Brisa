package brisa.app

import androidx.annotation.DrawableRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import brisa.core.SignKind
import brisa.core.Tile

/**
 * The picture of an article; without one its topic on a calm ground, or its
 * source where no [SourceLine] names it.
 */
@Composable
fun Picture(
    path: String?,
    tile: Tile,
    modifier: Modifier = Modifier,
    small: Boolean = false,
    source: Boolean = false,
) {
    val p = palette
    val color = p.categories[tile.categoryColor.toInt()]
    val bitmap = picture(path)
    Box(
        modifier.background(Brush.linearGradient(listOf(color.copy(alpha = .22f), color.copy(alpha = .08f)))),
        contentAlignment = Alignment.Center,
    ) {
        if (bitmap != null) {
            Image(bitmap, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        } else if (path == null) {
            if (source) {
                Emblem(tile.sourceIcon, tile.initials, color, 52.dp)
            } else {
                Ph(filled(tile.symbol), null, size = if (small) 30.dp else 44.dp, tint = color)
            }
        }
    }
}

/** A source's logo, else its initials. One with gaps stands on white, one without fills the square. */
@Composable
fun Emblem(icon: String?, initials: String, color: Color, size: Dp) {
    val bitmap = picture(icon)
    val shape = RoundedCornerShape(size / 4)
    if (bitmap != null) {
        val edge = when {
            // Tiny ones (16 or 32 pixels): not blown up over the whole square.
            bitmap.width < 48 -> size / 5
            bitmap.hasAlpha -> size / 10
            else -> 0.dp
        }
        Image(
            bitmap, null,
            Modifier.size(size).clip(shape).background(Color.White)
                // White on white: a fine edge holds it together.
                .then(if (palette.dark) Modifier else Modifier.border(1.dp, palette.line, shape))
                .padding(edge),
            contentScale = ContentScale.Fit,
        )
    } else {
        Box(Modifier.size(size).clip(shape).background(color.copy(alpha = .25f)), Alignment.Center) {
            val style = when {
                size > 40.dp -> Type.page
                size > 24.dp -> Type.smallStrong
                else -> Type.tiny
            }
            Text(initials, style = style, color = color, maxLines = 1)
        }
    }
}

/** The category with its symbol in its color, and what the article is to the user. */
@Composable
fun Label(tile: Tile, modifier: Modifier = Modifier) {
    val p = palette
    val color = p.categories[tile.categoryColor.toInt()]
    Row(modifier, Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        Ph(filled(tile.symbol), null, size = 15.dp, tint = color)
        Text(
            tile.category,
            Modifier.weight(1f, fill = false),
            style = Type.smallStrong,
            color = color,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        tile.sign?.let { sign ->
            when (sign.kind) {
                SignKind.STAR -> Ph(R.drawable.ph_star_fill, sign.label, size = 15.dp, tint = p.warning)
                else -> Text(
                    sign.label,
                    style = Type.smallStrong,
                    color = if (sign.kind == SignKind.DANGER) p.danger else p.warning,
                    maxLines = 1,
                )
            }
        }
    }
}

/** On top of a tile: whose news it is, how old, a dot while it is unread. */
@Composable
fun SourceLine(tile: Tile) {
    val p = palette
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 9.dp),
        Arrangement.spacedBy(9.dp),
        Alignment.CenterVertically,
    ) {
        Emblem(tile.sourceIcon, tile.initials, p.categories[tile.categoryColor.toInt()], 32.dp)
        Column(Modifier.weight(1f)) {
            SourceName(tile)
            Row(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
                Age(tile, Modifier.weight(1f, fill = false))
            }
        }
    }
}

@Composable
private fun SourceName(tile: Tile, modifier: Modifier = Modifier) {
    val p = palette
    Text(
        tile.source,
        modifier,
        style = Type.source,
        color = if (tile.read) p.muted else p.text,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

/** „3 Quellen · 4 Std.“ and the dot. */
@Composable
private fun Age(tile: Tile, modifier: Modifier = Modifier) {
    val p = palette
    val many = tile.reportedBy.size
    val sources = if (many > 1) pluralStringResource(R.plurals.sources, many, many) + " · " else ""
    val state = stringResource(if (tile.read) R.string.read else R.string.unread)
    Text(
        sources + tile.age,
        modifier,
        style = Type.small,
        color = p.muted,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
    Box(
        Modifier.size(8.dp)
            .background(if (tile.read) Color.Transparent else p.accent, CircleShape)
            .semantics { contentDescription = state },
    )
}

/** The user's colors on a picture, ringed in white. */
@Composable
fun Dots(colors: List<UInt>, modifier: Modifier = Modifier) {
    if (colors.isEmpty()) return
    val p = palette
    Row(modifier, Arrangement.spacedBy(4.dp)) {
        for (color in colors) {
            Box(
                Modifier.size(14.dp).shadow(2.dp, CircleShape)
                    .background(p.marks[color.toInt() - 1], CircleShape)
                    .border(2.dp, Color.White, CircleShape),
            )
        }
    }
}

/** An article in a list: text on the left, picture on the right. */
@Composable
fun ArticleRow(tile: Tile, onOpen: () -> Unit) {
    val p = palette
    Column(Modifier.fillMaxWidth().clickable(onClick = onOpen)) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 11.dp), Arrangement.spacedBy(12.dp)) {
            Column(Modifier.weight(1f).heightIn(min = 76.dp), Arrangement.spacedBy(4.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
                    Emblem(tile.sourceIcon, tile.initials, p.categories[tile.categoryColor.toInt()], 22.dp)
                    SourceName(tile, Modifier.weight(1f, fill = false))
                    Age(tile)
                }
                Text(tile.fullTitle, style = Type.row, color = if (tile.read) p.muted else p.text)
                Label(tile)
            }
            val shape = RoundedCornerShape(12.dp)
            Box(Modifier.size(92.dp, 76.dp).alpha(if (tile.read) .72f else 1f)) {
                Picture(
                    tile.image, tile,
                    Modifier.fillMaxSize().clip(shape)
                        .then(if (tile.alarm) Modifier.border(2.dp, p.danger, shape) else Modifier),
                    small = true,
                )
                Dots(tile.colors, Modifier.align(Alignment.TopEnd).padding(5.dp))
            }
        }
        Box(Modifier.fillMaxWidth().heightIn(1.dp, 1.dp).background(p.line))
    }
}

/** A round choice: rooms, categories, settings. */
@Composable
fun Chip(
    text: String,
    selected: Boolean,
    @DrawableRes icon: Int? = null,
    onClick: () -> Unit,
) {
    val p = palette
    val shape = CircleShape
    Row(
        Modifier.heightIn(min = 40.dp).clip(shape)
            .background(if (selected) p.selection else p.raised)
            .border(1.dp, if (selected) p.accent else p.line, shape)
            .selectable(selected, role = Role.Tab, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 6.dp),
        Arrangement.spacedBy(7.dp),
        Alignment.CenterVertically,
    ) {
        if (icon != null) Ph(icon, null, size = 18.dp)
        Text(text, style = Type.chip, color = p.text, maxLines = 1)
    }
}

/** The one thing to do. */
@Composable
fun MainButton(
    text: String,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int? = null,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val p = palette
    Row(
        modifier.heightIn(min = 48.dp).alpha(if (enabled) 1f else .45f).clip(CircleShape)
            .background(p.accent)
            .clickable(enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 20.dp, vertical = 8.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        Alignment.CenterVertically,
    ) {
        if (icon != null) Ph(icon, null, size = 20.dp, tint = p.onAccent)
        Text(text, style = Type.button, color = p.onAccent)
    }
}

/** A quieter one beside it. */
@Composable
fun SideButton(
    text: String,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int? = null,
    color: Color = palette.text,
    onClick: () -> Unit,
) {
    val p = palette
    Row(
        modifier.heightIn(min = 48.dp).clip(CircleShape)
            .background(p.raised).border(1.dp, p.line, CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 18.dp, vertical = 8.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        Alignment.CenterVertically,
    ) {
        if (icon != null) Ph(icon, null, size = 20.dp, tint = color)
        Text(text, style = Type.button, color = color)
    }
}

/** Only an icon; at least 48 dp to touch. */
@Composable
fun IconButton(
    @DrawableRes icon: Int,
    label: String,
    modifier: Modifier = Modifier,
    tint: Color = palette.text,
    onClick: () -> Unit,
) {
    Box(
        modifier.sizeIn(48.dp, 48.dp).clip(CircleShape)
            .clickable(role = Role.Button, onClick = onClick),
        Alignment.Center,
    ) { Ph(icon, label, tint = tint) }
}

/** Nothing to show, and why. */
@Composable
fun Empty(text: String, why: String? = null, action: (@Composable () -> Unit)? = null) {
    val p = palette
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 32.dp, vertical = 60.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterHorizontally,
    ) {
        Text(text, style = Type.bodyStrong, color = p.text, textAlign = TextAlign.Center)
        if (why != null) Text(why, style = Type.teaser, color = p.muted, textAlign = TextAlign.Center)
        if (action != null) Box(Modifier.padding(top = 10.dp)) { action() }
    }
}
