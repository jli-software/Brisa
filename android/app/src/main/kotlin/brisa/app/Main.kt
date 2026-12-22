package brisa.app

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

/** Everything: the tab in front, the card over it, pages over all. */
@Composable
fun Main(model: Model) {
    val p = palette
    Box(Modifier.fillMaxSize().background(p.background)) {
        val broken = model.broken
        if (broken != null) {
            Box(Modifier.safeDrawingPadding()) { Empty(broken) }
            return@Box
        }
        // Back: first to „Start“, only then out of the app.
        BackHandler(model.tab != Tab.START) { model.go(Tab.START) }
        Column(Modifier.fillMaxSize()) {
            Box(
                Modifier.weight(1f).windowInsetsPadding(
                    WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal),
                ),
            ) {
                when (model.tab) {
                    Tab.START, Tab.URGENT -> Walls(model)
                    Tab.COLORS -> Colors(model)
                    Tab.SEARCH -> Search(model)
                }
            }
            Bar(model)
        }
        model.reading?.let { Card(model, it) }
        model.page?.let { Pages(model, it) }
        Notices(model)
    }
}

@Composable
private fun Bar(model: Model) {
    val p = palette
    Column(Modifier.background(p.surface)) {
        Box(Modifier.fillMaxWidth().heightIn(1.dp, 1.dp).background(p.line))
        Row(
            Modifier.windowInsetsPadding(
                WindowInsets.navigationBars.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal),
            ).padding(horizontal = 8.dp, vertical = 6.dp),
        ) {
            val item: @Composable (Tab, Int, Int, Int) -> Unit = { tab, icon, chosen, label ->
                BarItem(
                    if (model.tab == tab) chosen else icon,
                    stringResource(label),
                    model.tab == tab,
                    if (tab == Tab.URGENT) model.urgent else 0,
                    Modifier.weight(1f),
                ) { model.go(tab) }
            }
            item(Tab.START, R.drawable.ph_house, R.drawable.ph_house_fill, R.string.start)
            item(Tab.URGENT, R.drawable.ph_siren, R.drawable.ph_siren_fill, R.string.urgent)
            item(Tab.COLORS, R.drawable.ph_palette, R.drawable.ph_palette, R.string.colors)
            item(Tab.SEARCH, R.drawable.ph_magnifying_glass, R.drawable.ph_magnifying_glass, R.string.search)
        }
    }
}

@Composable
private fun BarItem(
    @DrawableRes icon: Int,
    label: String,
    selected: Boolean,
    number: Int,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    val p = palette
    val color = if (selected) p.accent else p.muted
    Column(
        modifier.heightIn(min = 50.dp).clip(RoundedCornerShape(14.dp))
            .selectable(selected, role = Role.Tab, onClick = onClick),
        Arrangement.spacedBy(1.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Box {
            Ph(icon, null, tint = color)
            if (number > 0) {
                Text(
                    "$number",
                    Modifier.align(Alignment.TopStart).padding(start = 17.dp)
                        .background(p.danger, CircleShape).padding(horizontal = 5.dp),
                    style = Type.smallStrong,
                    color = p.onDanger,
                )
            }
        }
        BasicText(
            label,
            style = (if (selected) Type.smallStrong else Type.small).copy(color = color, textAlign = TextAlign.Center),
            maxLines = 1,
            // Large text: as large as fits a quarter of the width.
            autoSize = TextAutoSize.StepBased(9.sp, 13.sp, .5.sp),
        )
    }
}

/** A short line above the bar, gone after a moment. */
@Composable
private fun BoxScope.Notices(model: Model) {
    val p = palette
    val notice = model.notice
    LaunchedEffect(notice) {
        if (notice != null) {
            delay(if (notice.text != null) 3500 else 1800)
            model.noticeOver(notice)
        }
    }
    AnimatedVisibility(
        notice != null,
        Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(horizontal = 24.dp, vertical = 76.dp),
        enter = fadeIn(),
        exit = fadeOut(),
    ) {
        val text = notice?.let { it.text ?: stringResource(it.id, *it.args) } ?: return@AnimatedVisibility
        Text(
            text,
            Modifier.semantics { liveRegion = LiveRegionMode.Polite }
                .background(p.text, RoundedCornerShape(20.dp)).padding(horizontal = 16.dp, vertical = 9.dp),
            style = Type.chip,
            color = if (p.dark) p.background else Color.White,
            textAlign = TextAlign.Center,
        )
    }
}
