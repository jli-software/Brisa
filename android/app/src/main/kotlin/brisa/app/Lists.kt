package brisa.app

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import brisa.core.Tile
import kotlinx.coroutines.flow.drop

/** The articles of one color. */
@Composable
fun Colors(model: Model) {
    val p = palette
    Column {
        Row(
            Modifier.fillMaxWidth().padding(16.dp, 14.dp, 16.dp, 6.dp),
            Arrangement.SpaceBetween,
        ) {
            for (its in model.colors) {
                val number = its.color.toInt()
                val chosen = number == model.color
                Box(
                    Modifier.size(60.dp)
                        .then(if (chosen) Modifier.border(3.dp, p.text, CircleShape) else Modifier)
                        .padding(6.dp).clip(CircleShape).background(p.marks[number - 1])
                        .selectable(chosen, role = Role.Tab) { model.pick(number) }
                        .semantics { contentDescription = its.name },
                    Alignment.Center,
                ) {
                    if (its.articles > 0u) {
                        Text("${its.articles}", style = Type.heading, color = onMark(number))
                    }
                }
            }
        }
        // The user may have named it.
        Text(
            model.colors.firstOrNull { it.color.toInt() == model.color }?.name.orEmpty(),
            Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
            style = Type.button,
            color = p.muted,
        )
        key(model.color) {
            Rows(model, model.colored) { Empty(stringResource(R.string.empty_color)) }
        }
    }
}

/** Text or a check mark on one of the user's colors. */
@Composable
fun onMark(number: Int): Color =
    if (palette.dark || number == 3) Color(0xff14181d) else Color.White

@Composable
fun Search(model: Model) {
    val focus = remember { FocusRequester() }
    Column {
        Field(
            model.query,
            model::type,
            stringResource(R.string.search),
            Modifier.padding(horizontal = 16.dp, vertical = 12.dp).focusRequester(focus),
            icon = R.drawable.ph_magnifying_glass,
        )
        when {
            model.query.isBlank() -> Empty(stringResource(R.string.search_example))
            else -> key(model.found) {
                Rows(model, model.hits) {
                    if (model.found == model.query) Empty(stringResource(R.string.empty_search))
                }
            }
        }
    }
    LaunchedEffect(Unit) { if (model.query.isEmpty()) focus.requestFocus() }
}

@Composable
private fun Rows(model: Model, tiles: List<Tile>, empty: @Composable () -> Unit) {
    if (tiles.isEmpty()) return empty()
    val list = rememberLazyListState()
    ComeBack(model, list) { id -> tiles.indexOfFirst { it.id == id } }
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 16.dp)) {
        items(tiles, Tile::id) { tile -> ArticleRow(tile) { model.open(tile.id) } }
    }
}

/** A line to write in. */
@Composable
fun Field(
    text: String,
    onText: (String) -> Unit,
    hint: String,
    modifier: Modifier = Modifier,
    icon: Int? = null,
    keyboard: KeyboardType = KeyboardType.Text,
    action: ImeAction = ImeAction.Search,
    onDone: () -> Unit = {},
) {
    val p = palette
    val keys = LocalSoftwareKeyboardController.current
    val state = rememberTextFieldState(text)
    LaunchedEffect(state) { snapshotFlow { state.text.toString() }.drop(1).collect(onText) }
    // Changed from outside: a shared address, or cleared.
    LaunchedEffect(text) { if (text != state.text.toString()) state.setTextAndPlaceCursorAtEnd(text) }
    BasicTextField(
        state,
        modifier.fillMaxWidth().semantics { contentDescription = hint },
        textStyle = Type.body.copy(color = p.text),
        lineLimits = TextFieldLineLimits.SingleLine,
        cursorBrush = SolidColor(p.accent),
        keyboardOptions = KeyboardOptions(keyboardType = keyboard, imeAction = action),
        onKeyboardAction = {
            keys?.hide()
            onDone()
        },
        decorator = { inner ->
            Row(
                Modifier.heightIn(min = 50.dp).clip(CircleShape).background(p.surface)
                    .border(1.dp, p.line, CircleShape).padding(start = if (icon == null) 18.dp else 14.dp),
                Arrangement.spacedBy(10.dp),
                Alignment.CenterVertically,
            ) {
                if (icon != null) Ph(icon, null, tint = p.muted)
                Box(Modifier.weight(1f)) {
                    if (state.text.isEmpty()) Text(hint, style = Type.body, color = p.muted, maxLines = 1)
                    inner()
                }
                if (state.text.isNotEmpty()) {
                    IconButton(R.drawable.ph_x, stringResource(R.string.clear), tint = p.muted) { state.clearText() }
                } else {
                    Box(Modifier.size(14.dp))
                }
            }
        },
    )
}
