package brisa.app

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import brisa.core.Category
import brisa.core.Room
import brisa.core.Symbol
import brisa.core.Tile

/** A line of the wall. */
@Immutable
sealed interface Line {
    val key: Long

    /** The big tile. */
    class Big(val tile: Tile) : Line {
        override val key get() = tile.id
    }

    /** Small ones side by side. */
    class Small(val tiles: List<Tile>) : Line {
        override val key get() = tiles.first().id
    }
}

/** One big tile, two lines of small ones, and again. */
fun lines(tiles: List<Tile>, columns: Int): List<Line> = buildList {
    for (block in tiles.chunked(1 + 2 * columns)) {
        add(Line.Big(block.first()))
        block.drop(1).chunked(columns).forEach { add(Line.Small(it)) }
    }
}

@DrawableRes
fun symbol(category: Category): Int = icon(category.symbol)

@DrawableRes
fun icon(symbol: Symbol): Int = when (symbol) {
    Symbol.AI -> R.drawable.ph_robot
    Symbol.SECURITY -> R.drawable.ph_shield_check
    Symbol.MICROSOFT -> R.drawable.ph_windows_logo
    Symbol.TECH -> R.drawable.ph_cpu
    Symbol.CODE -> R.drawable.ph_code
    Symbol.SCIENCE -> R.drawable.ph_flask
    Symbol.NEWS -> R.drawable.ph_newspaper
    Symbol.OTHER -> R.drawable.ph_hash
}

/** The same filled: small beside a text, or large in place of a picture. */
@DrawableRes
fun filled(symbol: Symbol): Int = when (symbol) {
    Symbol.AI -> R.drawable.ph_robot_fill
    Symbol.SECURITY -> R.drawable.ph_shield_check_fill
    Symbol.MICROSOFT -> R.drawable.ph_windows_logo_fill
    Symbol.TECH -> R.drawable.ph_cpu_fill
    Symbol.CODE -> R.drawable.ph_code_fill
    Symbol.SCIENCE -> R.drawable.ph_flask_fill
    Symbol.NEWS -> R.drawable.ph_newspaper_fill
    Symbol.OTHER -> R.drawable.ph_hash_fill
}

/** „Start“ with its rooms, and „Dringend“. */
@Composable
fun Walls(model: Model) {
    val room = model.here
    Column {
        if (model.tab == Tab.START) Rooms(model)
        Box(Modifier.weight(1f)) {
            val shown = model.walls[room]
            PullToRefreshBox(model.pulling, model::pull, Modifier.fillMaxSize()) {
                // Each room keeps its place, also over the end of the process.
                val rooms = rememberSaveableStateHolder()
                if (shown != null) {
                    rooms.SaveableStateProvider(keyOf(room)) { Wall(model, shown, room) }
                }
            }
            val fresh = shown?.wall?.fresh?.toInt() ?: 0
            if (fresh > 0) {
                Text(
                    stringResource(R.string.fresh, fresh),
                    Modifier.align(Alignment.TopCenter)
                        .padding(top = if (model.tab == Tab.START) 2.dp else 12.dp)
                        .shadow(8.dp, CircleShape).clip(CircleShape).background(palette.accent)
                        .clickable(role = Role.Button, onClick = { model.showNew() })
                        .padding(horizontal = 16.dp, vertical = 10.dp),
                    style = Type.button,
                    color = palette.onAccent,
                )
            }
        }
    }
}

@Composable
private fun Rooms(model: Model) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).horizontalScroll(rememberScrollState())
                .padding(start = 12.dp, top = 10.dp, bottom = 10.dp),
            Arrangement.spacedBy(8.dp),
        ) {
            val room = model.room
            Chip(stringResource(R.string.start), room == Room.Start, R.drawable.ph_house) { model.enter(Room.Start) }
            Chip(stringResource(R.string.light), room == Room.Light, R.drawable.ph_coffee) { model.enter(Room.Light) }
            for (category in model.categories) {
                val its = Room.Category(category.id)
                Chip(category.name, room == its, symbol(category)) { model.enter(its) }
            }
        }
        IconButton(R.drawable.ph_gear_six, stringResource(R.string.settings), tint = palette.muted) {
            model.turn(Page.SETTINGS)
        }
    }
}

@Composable
private fun Wall(model: Model, shown: Shown, room: Room) {
    val tiles = shown.wall.tiles
    if (tiles.isEmpty()) {
        // Scrolls, so it can be pulled, too.
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) { NothingHere(model, shown, room) }
        return
    }
    val list = rememberLazyListState()
    // Mixed anew: from the top. Else the list stays, whatever came in.
    var mix by remember { mutableIntStateOf(shown.mix) }
    SideEffect {
        if (mix != shown.mix) {
            mix = shown.mix
            list.requestScrollToItem(0)
        }
    }
    BoxWithConstraints {
        val columns = (maxWidth / 210.dp).toInt().coerceIn(2, 5)
        val wide = maxWidth >= 600.dp
        val lines = remember(tiles, columns) { lines(tiles, columns) }
        ComeBack(model, list) { id ->
            lines.indexOfFirst { line ->
                when (line) {
                    is Line.Big -> line.tile.id == id
                    is Line.Small -> line.tiles.any { it.id == id }
                }
            }
        }
        LazyColumn(
            Modifier.fillMaxSize(),
            list,
            PaddingValues(12.dp, if (model.tab == Tab.START) 2.dp else 12.dp, 12.dp, 16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            items(lines, Line::key, { it is Line.Big }) { line ->
                when (line) {
                    is Line.Big -> BigTile(line.tile, wide) { model.open(line.tile.id) }
                    is Line.Small -> Row(
                        Modifier.fillMaxWidth().height(IntrinsicSize.Min),
                        Arrangement.spacedBy(10.dp),
                    ) {
                        for (tile in line.tiles) {
                            SmallTile(tile, Modifier.weight(1f).fillMaxHeight()) { model.open(tile.id) }
                        }
                        repeat(columns - line.tiles.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
        }
    }
}

/** The card was closed further on: its article comes into view. */
@Composable
fun ComeBack(model: Model, list: LazyListState, indexOf: (Long) -> Int) {
    val id = model.back
    LaunchedEffect(id) {
        if (id == null) return@LaunchedEffect
        val at = indexOf(id)
        val info = list.layoutInfo
        val inView = info.visibleItemsInfo.any {
            it.index == at && it.offset >= 0 && it.offset + it.size <= info.viewportEndOffset
        }
        if (at >= 0 && !inView) list.scrollToItem(at)
        model.wentBack()
    }
}

@Composable
private fun NothingHere(model: Model, shown: Shown, room: Room) {
    when {
        // The very first time.
        shown.wall.articles == 0u && model.fetching -> Column(
            Modifier.fillMaxWidth().padding(60.dp),
            Arrangement.spacedBy(18.dp),
            Alignment.CenterHorizontally,
        ) {
            CircularProgressIndicator()
            Text(stringResource(R.string.fetching), style = Type.body, color = palette.muted)
        }
        shown.wall.articles == 0u ->
            Empty(stringResource(if (model.offline) R.string.no_connection else R.string.empty_first)) {
                MainButton(stringResource(R.string.retry), enabled = !model.fetching, onClick = model::pull)
            }
        // Something waits behind „N neue – zeigen“: no word of „nothing“.
        room == Room.Urgent && shown.wall.fresh > 0u -> Empty(stringResource(R.string.empty))
        room == Room.Urgent ->
            Empty(
                stringResource(R.string.empty_urgent),
                stringResource(
                    if (model.sync?.on == true) R.string.empty_urgent_synced else R.string.empty_urgent_why,
                ),
            )
        room == Room.Start ->
            Empty(stringResource(R.string.empty_start)) {
                MainButton(stringResource(R.string.retry), enabled = !model.fetching, onClick = model::pull)
            }
        else -> Empty(stringResource(R.string.empty))
    }
}

/** The ground of a tile: raised, round, red-edged if it is urgent. */
@Composable
private fun Modifier.tile(tile: Tile, onClick: () -> Unit): Modifier {
    val p = palette
    val shape = RoundedCornerShape(16.dp)
    return shadow(if (p.dark) 0.dp else 1.5.dp, shape)
        .clip(shape)
        .background(p.raised)
        .then(if (tile.alarm) Modifier.border(1.5.dp, p.danger, shape) else Modifier)
        .clickable(onClick = onClick)
}

@Composable
private fun TilePicture(tile: Tile, modifier: Modifier) {
    Box(modifier) {
        Picture(tile.image, tile, Modifier.fillMaxSize().alpha(if (tile.read) .72f else 1f))
        Dots(tile.colors, Modifier.align(Alignment.TopEnd).padding(8.dp))
    }
}

@Composable
private fun BigTile(tile: Tile, wide: Boolean, onClick: () -> Unit) {
    val text: @Composable (Modifier) -> Unit = { modifier ->
        val p = palette
        Column(modifier.padding(12.dp, 10.dp, 12.dp, 12.dp), Arrangement.spacedBy(4.dp)) {
            Label(tile)
            Text(tile.fullTitle, style = Type.tileBig, color = if (tile.read) p.muted else p.text)
            if (tile.teaser.isNotBlank()) {
                Text(
                    tile.teaser,
                    style = Type.teaser,
                    color = p.muted,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
    if (wide) {
        // Lying: picture and text side by side, or it would fill the screen.
        Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min).tile(tile, onClick)) {
            TilePicture(tile, Modifier.weight(1f).heightIn(min = 200.dp).fillMaxHeight())
            Column(Modifier.weight(1f)) {
                SourceLine(tile)
                text(Modifier)
            }
        }
    } else {
        Column(Modifier.fillMaxWidth().tile(tile, onClick)) {
            SourceLine(tile)
            TilePicture(tile, Modifier.fillMaxWidth().aspectRatio(2f))
            text(Modifier)
        }
    }
}

@Composable
private fun SmallTile(tile: Tile, modifier: Modifier, onClick: () -> Unit) {
    val p = palette
    Column(modifier.tile(tile, onClick)) {
        SourceLine(tile)
        TilePicture(tile, Modifier.fillMaxWidth().aspectRatio(16f / 10))
        Column(Modifier.weight(1f).padding(12.dp, 10.dp, 12.dp, 12.dp), Arrangement.spacedBy(4.dp)) {
            Label(tile)
            Text(
                tile.title,
                style = Type.tile,
                color = if (tile.read) p.muted else p.text,
                maxLines = 6,
                overflow = TextOverflow.Ellipsis,
            )
            // Only the AI's sentence: the start of a text says little here.
            if (tile.prepared) {
                Text(
                    tile.teaser,
                    style = Type.small,
                    color = p.muted,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}
