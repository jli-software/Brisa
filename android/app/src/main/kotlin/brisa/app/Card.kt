package brisa.app

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import brisa.core.Block
import brisa.core.Reader
import brisa.core.Tile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

private val Rise = CubicBezierEasing(.2f, .8f, .3f, 1f)

/** The article over the wall; to the side the next one, in the wall's order. */
@Composable
fun Card(model: Model, reading: Reading) {
    val p = palette
    val scope = rememberCoroutineScope()
    val pager = rememberPagerState(reading.start) { reading.tiles.size }
    // 1: below the screen, 0: open.
    val away = remember { Animatable(1f) }
    var closing by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { away.animateTo(0f, tween(240, easing = Rise)) }
    LaunchedEffect(pager.settledPage) { model.arrive(reading.tiles[pager.settledPage].id) }

    fun close() {
        if (closing) return
        closing = true
        model.leave(reading.tiles[pager.currentPage].id)
        scope.launch {
            away.animateTo(1f, tween(200))
            model.closed()
        }
    }
    // The card gives way under the finger before it goes.
    PredictiveBackHandler(!closing) { events ->
        try {
            events.collect { away.snapTo(it.progress * .12f) }
            close()
        } catch (e: CancellationException) {
            scope.launch { away.animateTo(0f, tween(150)) }
            throw e
        }
    }

    Box(
        Modifier.fillMaxSize().drawBehind { drawRect(Color.Black, alpha = .6f * (1 - away.value)) }
            .clickable(remember { MutableInteractionSource() }, null, onClick = ::close),
        Alignment.TopCenter,
    ) {
        Column(
            Modifier
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                .padding(top = 6.dp)
                // Wide screens: a readable column, as on the desktop.
                .widthIn(max = 760.dp).fillMaxSize()
                .graphicsLayer { translationY = away.value * size.height }
                .clip(RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp))
                .background(p.background)
                .clickable(remember { MutableInteractionSource() }, null) {},
        ) {
            Box(Modifier.weight(1f)) {
                HorizontalPager(
                    pager,
                    beyondViewportPageCount = 1,
                    key = { reading.tiles[it].id },
                ) { at -> Article(model, reading.tiles[at]) }
                Row(Modifier.fillMaxWidth().padding(8.dp)) {
                    Round(R.drawable.ph_x, stringResource(R.string.close), onClick = ::close)
                    Spacer(Modifier.weight(1f))
                    val step = { by: Int ->
                        scope.launch { pager.animateScrollToPage(pager.currentPage + by) }
                        Unit
                    }
                    if (pager.currentPage > 0) {
                        Round(R.drawable.ph_caret_left, stringResource(R.string.previous)) { step(-1) }
                    }
                    if (pager.currentPage < reading.tiles.lastIndex) {
                        Round(R.drawable.ph_caret_right, stringResource(R.string.next)) { step(1) }
                    } else {
                        // „Previous“ stays where it is.
                        Spacer(Modifier.width(48.dp))
                    }
                }
            }
            val tile = reading.tiles[pager.currentPage]
            Tools(model, tile, model.readers[tile.id])
        }
    }
}

/** A dark round button on the picture. */
@Composable
private fun Round(icon: Int, label: String, onClick: () -> Unit) {
    Box(
        Modifier.size(48.dp).padding(2.dp).clip(CircleShape).background(Color(0xb80b1418))
            .clickable(role = Role.Button, onClick = onClick),
        Alignment.Center,
    ) { Ph(icon, label, tint = Color.White) }
}

@Composable
private fun Article(model: Model, tile: Tile) {
    val p = palette
    LaunchedEffect(tile.id) { if (tile.id !in model.readers) model.read(tile.id) }
    val reader = model.readers[tile.id]
    val context = LocalContext.current
    BoxWithConstraints {
        val high = minOf(250.dp, maxHeight * .4f)
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            // The wall's picture at once, the large one when it is there.
            Box(Modifier.fillMaxWidth().height(high)) {
                Picture(tile.image, tile, Modifier.fillMaxSize(), source = true)
                if (reader?.image != null) Picture(reader.image, tile, Modifier.fillMaxSize(), source = true)
            }
            SelectionContainer {
                Column(Modifier.padding(20.dp, 16.dp, 20.dp, 30.dp), Arrangement.spacedBy(11.dp)) {
                    Label(tile)
                    Text(
                        reader?.title ?: tile.fullTitle,
                        Modifier.semantics { heading() },
                        style = Type.title,
                        color = p.text,
                    )
                    val minutes = reader?.let { " · " + stringResource(R.string.minutes, it.minutes.toInt()) }
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(9.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Emblem(tile.sourceIcon, tile.initials, p.categories[tile.categoryColor.toInt()], 32.dp)
                        Column {
                            Text(tile.source, style = Type.source, color = p.text)
                            Text("${tile.age}${minutes.orEmpty()}", style = Type.small, color = p.muted)
                        }
                    }
                    if (reader != null) Body(reader, model.preparing == tile.id) { open(context, model, it) }
                }
            }
        }
    }
}

@Composable
private fun Body(reader: Reader, preparing: Boolean, onLink: (String) -> Unit) {
    val p = palette
    val summary = reader.summary
    if (summary != null || preparing) {
        Column(Modifier.fillMaxWidth().background(p.surface, RoundedCornerShape(16.dp)).padding(16.dp, 13.dp)) {
            Text(stringResource(R.string.in_short), style = Type.smallStrong, color = p.accent)
            if (summary != null) Text(summary, style = Type.bodyStrong, color = p.text)
            if (preparing) Text(stringResource(R.string.preparing), style = Type.teaser, color = p.muted)
        }
    }
    if (reader.blocks.isEmpty()) {
        Text(stringResource(R.string.no_text), style = Type.body, color = p.muted)
    }
    for (block in reader.blocks) {
        when (block) {
            is Block.Heading -> Text(
                block.text,
                Modifier.padding(top = 8.dp).semantics { heading() },
                style = Type.heading,
                color = p.text,
            )
            is Block.Paragraph -> Text(block.text, style = Type.reading, color = p.text)
            is Block.Bullets -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                for (item in block.items) {
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text("•", style = Type.reading, color = p.accent)
                        Text(item, style = Type.reading, color = p.text)
                    }
                }
            }
            is Block.Quote -> Text(
                block.text,
                Modifier.drawBehind { drawRect(p.line, size = size.copy(width = 3.dp.toPx())) }.padding(start = 14.dp),
                style = Type.reading.copy(fontStyle = FontStyle.Italic),
                color = p.muted,
            )
        }
    }
    reader.technical?.let { technical ->
        Text(
            stringResource(R.string.technical),
            Modifier.padding(top = 8.dp).semantics { heading() },
            style = Type.heading,
            color = p.text,
        )
        Text(technical, style = Type.reading, color = p.text)
    }
    if (reader.terms.isNotEmpty()) {
        Text(
            stringResource(R.string.terms),
            Modifier.padding(top = 8.dp).semantics { heading() },
            style = Type.heading,
            color = p.text,
        )
        for (term in reader.terms) {
            Column {
                Text(term.term, style = Type.bodyStrong, color = p.accent)
                Text(term.text, style = Type.body, color = p.text)
            }
        }
    }
    if (reader.links.isNotEmpty()) {
        Column {
            for (link in reader.links) {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Button) { onLink(link.url) },
                    Arrangement.spacedBy(10.dp),
                    Alignment.CenterVertically,
                ) {
                    Ph(R.drawable.ph_arrow_square_out, null, size = 18.dp, tint = p.muted)
                    Text(
                        link.label,
                        Modifier.weight(1f, fill = false),
                        style = Type.teaser,
                        color = p.accent,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (!link.label.startsWith(link.host)) {
                        Text(link.host, style = Type.small, color = p.muted, maxLines = 1)
                    }
                }
            }
        }
    }
}

/** Below the card: five colors, copy the link, open the article. */
@Composable
private fun Tools(model: Model, tile: Tile, reader: Reader?) {
    val p = palette
    val context = LocalContext.current
    Column(Modifier.background(p.surface)) {
        Box(Modifier.fillMaxWidth().heightIn(1.dp, 1.dp).background(p.line))
        Row(
            Modifier.fillMaxWidth()
                .windowInsetsPadding(WindowInsets.navigationBars.only(WindowInsetsSides.Bottom))
                .padding(horizontal = 6.dp, vertical = 6.dp),
            Arrangement.SpaceBetween,
            Alignment.CenterVertically,
        ) {
            val colors = reader?.colors ?: tile.colors
            for (number in 1..5) {
                val on = number.toUInt() in colors
                val name = model.colors.firstOrNull { it.color.toInt() == number }?.name ?: "$number"
                Box(
                    Modifier.sizeIn(44.dp, 48.dp).clip(CircleShape)
                        .toggleable(on, role = Role.Checkbox) { model.paint(tile.id, number, it) }
                        .semantics { contentDescription = name },
                    Alignment.Center,
                ) {
                    Box(
                        Modifier.size(34.dp)
                            .then(if (on) Modifier.border(2.dp, p.text, CircleShape) else Modifier)
                            .padding(4.dp).background(p.marks[number - 1], CircleShape),
                        Alignment.Center,
                    ) {
                        if (on) Ph(R.drawable.ph_check, null, size = 16.dp, tint = onMark(number))
                    }
                }
            }
            val link = reader?.link
            if (link != null) {
                IconButton(R.drawable.ph_link, stringResource(R.string.copy_link)) {
                    val clipboard = context.getSystemService(ClipboardManager::class.java)
                    clipboard.setPrimaryClip(ClipData.newPlainText("Link", link))
                    // From Android 13 on the system says so itself.
                    if (Build.VERSION.SDK_INT < 33) model.show(Notice(null, R.string.link_copied))
                }
                IconButton(R.drawable.ph_arrow_square_out, stringResource(R.string.open_article)) {
                    open(context, model, link)
                }
            } else {
                Spacer(Modifier.width(96.dp))
            }
        }
    }
}

/** Opens an address the core has let through (`checked_url`). */
fun open(context: Context, model: Model, url: String) {
    val view = Intent(Intent.ACTION_VIEW, url.toUri()).addCategory(Intent.CATEGORY_BROWSABLE)
    try {
        context.startActivity(view)
    } catch (_: ActivityNotFoundException) {
        model.show(Notice(null, R.string.no_browser))
    }
}
