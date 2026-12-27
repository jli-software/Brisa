package brisa.app

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import brisa.core.Choice
import brisa.core.FoundFeed
import brisa.core.FoundSite
import brisa.core.Language
import brisa.core.Look
import brisa.core.Source
import brisa.core.version
import kotlin.math.roundToInt

@Composable
fun Pages(model: Model, page: Page) {
    val back = {
        model.turn(
            when (page) {
                Page.SETTINGS -> null
                Page.SOURCES -> Page.SETTINGS
                Page.ADD -> Page.SOURCES
                Page.SYNC, Page.AI -> Page.SETTINGS
            },
        )
    }
    BackHandler(onBack = back)
    when (page) {
        Page.SETTINGS -> Settings(model, back)
        Page.SOURCES -> Sources(model, back)
        Page.ADD -> Add(model, back)
        Page.SYNC -> Sync(model, back)
        Page.AI -> Ai(model, back)
    }
}

/** A whole page: an arrow back, its name, its content. */
@Composable
private fun Frame(title: String, onBack: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val p = palette
    Box(
        // Nothing below it gets the touches.
        Modifier.fillMaxSize().background(p.background)
            .clickable(remember { MutableInteractionSource() }, null) {}
            .safeDrawingPadding().imePadding(),
        Alignment.TopCenter,
    ) {
        Column(Modifier.widthIn(max = 640.dp)) {
            Row(Modifier.padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(R.drawable.ph_arrow_left, stringResource(R.string.back), onClick = onBack)
                Text(title, Modifier.semantics { heading() }, style = Type.page, color = p.text)
            }
            content()
        }
    }
}

@Composable
private fun Group(title: String) = Text(
    title,
    Modifier.padding(top = 22.dp, bottom = 8.dp).semantics { heading() },
    style = Type.button,
    color = palette.muted,
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Settings(model: Model, onBack: () -> Unit) = Frame(stringResource(R.string.settings), onBack) {
    val p = palette
    val prefs = model.prefs ?: return@Frame
    Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp, 8.dp)) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Door(
                R.drawable.ph_rss,
                stringResource(R.string.sources_title),
                if (model.sources.isEmpty()) "" else "${model.sources.size}",
            ) { model.turn(Page.SOURCES) }
            val ai = model.ai
            Door(
                R.drawable.ph_brain,
                stringResource(R.string.ai),
                when {
                    ai == null -> ""
                    ai.hasKey -> ai.providers.first { it.chosen }.label
                    else -> stringResource(R.string.off)
                },
                problem = model.aiProblem,
            ) { model.turn(Page.AI) }
            val sync = model.sync
            Door(
                R.drawable.ph_folder,
                stringResource(R.string.sync_folder),
                if (sync?.on == true) sync.place else "",
                problem = sync?.problem,
            ) { model.turn(Page.SYNC) }
        }
        Group(stringResource(R.string.background))
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (hours in Background.CHOICES) {
                val name = if (hours == 0) stringResource(R.string.off) else stringResource(R.string.every_hours, hours)
                Chip(name, model.hours == hours) { model.every(hours) }
            }
        }
        Text(
            stringResource(R.string.background_about),
            Modifier.padding(top = 8.dp),
            style = Type.small,
            color = p.muted,
        )
        Group(stringResource(R.string.look))
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Chip(stringResource(R.string.as_system), prefs.look == Look.SYSTEM) { model.look(Look.SYSTEM) }
            Chip(stringResource(R.string.look_light), prefs.look == Look.LIGHT) { model.look(Look.LIGHT) }
            Chip(stringResource(R.string.look_dark), prefs.look == Look.DARK) { model.look(Look.DARK) }
        }
        Group(stringResource(R.string.language))
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Chip(stringResource(R.string.as_system), prefs.language == Language.SYSTEM) { model.language(Language.SYSTEM) }
            // Languages by their own names: everyone finds theirs.
            Chip("Deutsch", prefs.language == Language.GERMAN) { model.language(Language.GERMAN) }
            Chip("English", prefs.language == Language.ENGLISH) { model.language(Language.ENGLISH) }
        }
        Text("Brisa ${remember { version() }}", Modifier.padding(top = 32.dp), style = Type.small, color = p.muted)
    }
}

/** A row that leads to a page of its own. */
@Composable
private fun Door(@DrawableRes icon: Int, title: String, about: String, problem: String? = null, onClick: () -> Unit) {
    val p = palette
    val shape = RoundedCornerShape(16.dp)
    Row(
        Modifier.fillMaxWidth().clip(shape).background(p.raised).border(1.dp, p.line, shape)
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = 60.dp).padding(16.dp, 10.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Ph(icon, null)
        Column(Modifier.weight(1f)) {
            Text(title, style = Type.bodyStrong, color = p.text)
            if (problem != null) Text(problem, style = Type.small, color = p.warning)
        }
        if (about.isNotEmpty()) {
            Text(
                about,
                Modifier.widthIn(max = 140.dp),
                style = Type.body,
                color = p.muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Ph(R.drawable.ph_caret_right, null, size = 18.dp, tint = p.muted)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Ai(model: Model, onBack: () -> Unit) = Frame(stringResource(R.string.ai), onBack) {
    val p = palette
    val ai = model.ai ?: return@Frame
    val context = LocalContext.current
    val provider = ai.providers.first { it.chosen }
    Column(
        Modifier.verticalScroll(rememberScrollState()).padding(16.dp, 8.dp, 16.dp, 24.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        Choices(ai.providers, model::provider)
        if (ai.hasKey) {
            Row(
                Modifier.padding(top = 4.dp),
                Arrangement.spacedBy(10.dp),
                Alignment.CenterVertically,
            ) {
                Ph(R.drawable.ph_check, null, tint = p.accent)
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.key_saved), style = Type.bodyStrong, color = p.text)
                    val open = ai.open.toInt()
                    val month = stringResource(R.string.month_cost, ai.month)
                    Text(
                        if (open > 0) "$month · ${stringResource(R.string.ai_open, open)}" else month,
                        style = Type.small,
                        color = p.muted,
                    )
                }
                if (model.testing) CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.5.dp)
            }
            model.aiProblem?.let { Text(it, style = Type.body, color = p.warning) }
            var asking by remember(provider.key) { mutableStateOf(false) }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (asking) {
                    SideButton(stringResource(R.string.remove), icon = R.drawable.ph_trash, color = p.danger) {
                        asking = false
                        model.forgetKey()
                    }
                    SideButton(stringResource(R.string.keep)) { asking = false }
                } else {
                    SideButton(stringResource(R.string.test)) { if (!model.testing) model.testKey() }
                    SideButton(stringResource(R.string.remove), icon = R.drawable.ph_trash) { asking = true }
                }
            }
        } else {
            KeyField(provider.key, "${stringResource(R.string.key)} ${ai.keyExample}", model::keepKey)
            SideButton(
                stringResource(R.string.key_get, provider.label),
                icon = R.drawable.ph_arrow_square_out,
            ) { open(context, model, ai.keyPage) }
            Text(stringResource(R.string.key_about), style = Type.small, color = p.muted)
        }
        Group(stringResource(R.string.tone))
        Choices(ai.tones, model::tone)
        Group(stringResource(R.string.depth))
        Choices(ai.depths, model::depth)
        Text(stringResource(R.string.depth_about), style = Type.small, color = p.muted)
        Line(R.string.wish, R.string.wish_example, ai.wish) { model.wish(it) }
        Line(R.string.products, R.string.products_example, ai.products) { model.profile(it, ai.companies) }
        Line(R.string.companies, R.string.companies_example, ai.companies) { model.profile(ai.products, it) }
        Line(R.string.budget, R.string.budget, ai.budget, KeyboardType.Decimal) { model.budget(it) }
        Text(stringResource(R.string.ai_privacy, provider.label), style = Type.small, color = p.muted)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Choices(choices: List<Choice>, onPick: (String) -> Unit) =
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (choice in choices) Chip(choice.label, choice.chosen) { onPick(choice.key) }
    }

/** A setting to write: kept with „done“ or the button that appears. */
@Composable
private fun Line(
    @StringRes title: Int,
    @StringRes example: Int,
    kept: String,
    keyboard: KeyboardType = KeyboardType.Text,
    onKeep: (String) -> Unit,
) {
    Group(stringResource(title))
    var text by rememberSaveable(kept) { mutableStateOf(kept) }
    Field(
        text,
        { text = it },
        stringResource(example),
        keyboard = keyboard,
        action = ImeAction.Done,
        onDone = { onKeep(text) },
    )
    if (text.trim() != kept) SideButton(stringResource(R.string.save), icon = R.drawable.ph_check) { onKeep(text) }
}

/** The field for a key: dots, no suggestions, and never kept with the screen's state. */
@Composable
private fun KeyField(provider: String, hint: String, onKeep: (String) -> Unit) {
    val p = palette
    val state = remember(provider) { TextFieldState() }
    val keep = {
        if (state.text.isNotBlank()) {
            onKeep(state.text.toString())
            state.clearText()
        }
    }
    BasicSecureTextField(
        state,
        Modifier.fillMaxWidth().semantics { contentDescription = hint },
        textStyle = Type.body.copy(color = p.text),
        cursorBrush = SolidColor(p.accent),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
        onKeyboardAction = { keep() },
        decorator = { inner ->
            Box(
                Modifier.heightIn(min = 50.dp).clip(CircleShape).background(p.surface)
                    .border(1.dp, p.line, CircleShape).padding(horizontal = 18.dp),
                Alignment.CenterStart,
            ) {
                if (state.text.isEmpty()) Text(hint, style = Type.body, color = p.muted, maxLines = 1)
                inner()
            }
        },
    )
    MainButton(
        stringResource(R.string.save),
        Modifier.fillMaxWidth(),
        icon = R.drawable.ph_check,
        enabled = state.text.isNotBlank(),
        onClick = keep,
    )
}

/** For a report: the reason behind the sentence, to copy. */
@Composable
private fun Trouble(model: Model, text: String) = Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
    val context = LocalContext.current
    Text(text, style = Type.small, color = palette.muted)
    SideButton(stringResource(R.string.copy_details)) {
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        clipboard.setPrimaryClip(ClipData.newPlainText("Brisa", text))
        // From Android 13 on the system says so itself.
        if (Build.VERSION.SDK_INT < 33) model.show(Notice(null, R.string.details_copied))
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Sync(model: Model, onBack: () -> Unit) = Frame(stringResource(R.string.sync_folder), onBack) {
    val p = palette
    val sync = model.sync ?: return@Frame
    val picker = rememberLauncherForActivityResult(OpenDocumentTree()) { uri -> uri?.let { model.choose(it) } }
    // A phone without a picker for folders.
    val pick = {
        try {
            picker.launch(null)
        } catch (_: ActivityNotFoundException) {
            model.show(Notice(null, R.string.no_picker))
        }
    }
    Column(
        Modifier.verticalScroll(rememberScrollState()).padding(16.dp, 8.dp, 16.dp, 24.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        if (sync.on || sync.asking) {
            Row(
                Modifier.padding(vertical = 6.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Ph(R.drawable.ph_folder, null)
                Column(Modifier.weight(1f)) {
                    Text(sync.place, style = Type.bodyStrong, color = p.text)
                    if (!sync.asking) Text(sync.last, style = Type.small, color = p.muted)
                }
                if (model.syncing) CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.5.dp)
            }
        } else {
            Text(stringResource(R.string.sync_about), style = Type.body, color = p.text)
        }
        sync.problem?.let { Text(it, style = Type.body, color = p.warning) }
        model.trouble?.let { Trouble(model, it) }
        when {
            sync.asking -> if (!model.syncing) {
                Text(stringResource(R.string.sync_ask), style = Type.body, color = p.text)
                Answer(R.string.sync_adopt, R.string.sync_adopt_about, true) { model.answer(adopt = true) }
                Answer(R.string.sync_merge, R.string.sync_merge_about, false) { model.answer(adopt = false) }
                SideButton(stringResource(R.string.not_now), Modifier.fillMaxWidth()) { model.unlink() }
            }
            sync.on -> {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    MainButton(
                        stringResource(R.string.sync_now),
                        icon = R.drawable.ph_arrows_clockwise,
                        enabled = !model.syncing,
                    ) { model.syncNow() }
                    SideButton(stringResource(R.string.sync_other), icon = R.drawable.ph_folder, onClick = pick)
                }
                Text(stringResource(R.string.device_name), Modifier.padding(top = 8.dp), style = Type.button, color = p.muted)
                var device by rememberSaveable(sync.device) { mutableStateOf(sync.device) }
                Field(
                    device,
                    { device = it },
                    stringResource(R.string.device_name),
                    action = ImeAction.Done,
                    onDone = { model.rename(device) },
                )
                if (device.isNotBlank() && device != sync.device) {
                    SideButton(stringResource(R.string.save), icon = R.drawable.ph_check) { model.rename(device) }
                }
                Column(Modifier.padding(top = 14.dp), Arrangement.spacedBy(8.dp)) {
                    SideButton(stringResource(R.string.sync_off), icon = R.drawable.ph_x) { model.unlink() }
                    Text(stringResource(R.string.sync_off_about), style = Type.small, color = p.muted)
                }
            }
            model.syncing -> CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.5.dp)
            else -> {
                MainButton(
                    stringResource(R.string.choose_folder),
                    Modifier.fillMaxWidth(),
                    icon = R.drawable.ph_folder,
                    onClick = pick,
                )
                Text(stringResource(R.string.sync_which), style = Type.small, color = p.muted)
            }
        }
    }
}

/** A choice, and what it does. */
@Composable
private fun Answer(@StringRes text: Int, @StringRes about: Int, main: Boolean, onClick: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (main) {
            MainButton(stringResource(text), Modifier.fillMaxWidth(), onClick = onClick)
        } else {
            SideButton(stringResource(text), Modifier.fillMaxWidth(), onClick = onClick)
        }
        Text(stringResource(about), style = Type.small, color = palette.muted)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Sources(model: Model, onBack: () -> Unit) = Frame(stringResource(R.string.sources_title), onBack) {
    val p = palette
    val file = rememberLauncherForActivityResult(OpenDocument()) { uri -> uri?.let { model.import(it) } }
    var asking by rememberSaveable { mutableStateOf<Long?>(null) }
    LazyColumn(contentPadding = PaddingValues(16.dp, 8.dp, 16.dp, 24.dp)) {
        item {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                MainButton(stringResource(R.string.add_source), icon = R.drawable.ph_plus, onClick = model::add)
                // Files called OPML come under many types.
                SideButton(stringResource(R.string.import_opml), icon = R.drawable.ph_file_arrow_up) {
                    file.launch(arrayOf("*/*"))
                }
            }
        }
        for (category in model.categories) {
            val its = model.sources.filter { it.categoryId == category.id }
            item(key = "c${category.id}") {
                Row(
                    Modifier.padding(top = 22.dp, bottom = 6.dp),
                    Arrangement.spacedBy(8.dp),
                    Alignment.CenterVertically,
                ) {
                    val color = p.categories[category.color.toInt()]
                    Ph(symbol(category), null, size = 18.dp, tint = color)
                    Text(category.name, Modifier.semantics { heading() }, style = Type.button, color = color)
                }
            }
            items(its, { it.id }) { source ->
                SourceRow(
                    source,
                    p.categories[category.color.toInt()],
                    asking == source.id,
                    onAsk = { asking = if (it) source.id else null },
                    onRemove = {
                        asking = null
                        model.remove(source)
                    },
                )
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SourceRow(
    source: Source,
    color: Color,
    asking: Boolean,
    onAsk: (Boolean) -> Unit,
    onRemove: () -> Unit,
) {
    val p = palette
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.heightIn(min = 56.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Emblem(source.icon, source.initials, color, 32.dp)
            Column(Modifier.weight(1f)) {
                Text(source.title, style = Type.bodyStrong, color = p.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
                source.error?.let { Text(it, style = Type.small, color = p.danger, maxLines = 2) }
            }
            IconButton(R.drawable.ph_trash, "${stringResource(R.string.remove)}: ${source.title}", tint = p.muted) {
                onAsk(!asking)
            }
        }
        if (asking) {
            Text(stringResource(R.string.remove_ask), style = Type.teaser, color = p.text)
            FlowRow(
                Modifier.padding(vertical = 10.dp),
                Arrangement.spacedBy(8.dp),
                Arrangement.spacedBy(8.dp),
            ) {
                SideButton(stringResource(R.string.remove), icon = R.drawable.ph_trash, color = p.danger, onClick = onRemove)
                SideButton(stringResource(R.string.keep)) { onAsk(false) }
            }
        }
    }
}

@Composable
private fun Add(model: Model, onBack: () -> Unit) = Frame(stringResource(R.string.add_source), onBack) {
    val p = palette
    val focus = remember { FocusRequester() }
    Column(
        Modifier.verticalScroll(rememberScrollState()).padding(16.dp, 8.dp, 16.dp, 24.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        Field(
            model.address,
            model::write,
            stringResource(R.string.address),
            Modifier.focusRequester(focus),
            keyboard = KeyboardType.Uri,
            onDone = model::look,
        )
        val site = model.site
        when {
            model.finding -> Row(
                Modifier.padding(vertical = 12.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.5.dp)
                Text(stringResource(R.string.finding), style = Type.body, color = p.muted)
            }
            site != null -> Found(model, site)
            else -> {
                model.addError?.let { Text(it, style = Type.body, color = p.danger) }
                MainButton(
                    stringResource(R.string.find),
                    Modifier.fillMaxWidth(),
                    enabled = model.address.isNotBlank(),
                    onClick = model::look,
                )
            }
        }
    }
    LaunchedEffect(Unit) { if (model.address.isEmpty()) focus.requestFocus() }
}

/** What an address leads to: which feeds, into which category. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Found(model: Model, site: FoundSite) {
    val p = palette
    var ticked by remember(site) { mutableStateOf(site.feeds.filter { it.suggested }.map { it.url }.toSet()) }
    val chosen = site.feeds.filter { it.url in ticked }
    // The core's suggestion, until the user picks one.
    var picked by remember(site) { mutableStateOf<Long?>(null) }
    val category = picked ?: (chosen.firstOrNull() ?: site.feeds.firstOrNull())?.categoryId
        ?: model.categories.firstOrNull()?.id
    Text(site.name, style = Type.heading, color = p.text)
    Column {
        for (feed in site.feeds) {
            FeedRow(feed, feed.url in ticked) { on -> ticked = if (on) ticked + feed.url else ticked - feed.url }
        }
    }
    Text(stringResource(R.string.category), style = Type.button, color = p.muted)
    var naming by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf("") }
    val create = {
        model.addCategory(name.trim()) {
            picked = it
            naming = false
            name = ""
        }
        Unit
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (its in model.categories) Chip(its.name, its.id == category, symbol(its)) { picked = its.id }
        Chip(stringResource(R.string.new_category), false, R.drawable.ph_plus) { naming = !naming }
    }
    if (naming) {
        Field(name, { name = it }, stringResource(R.string.new_category), action = ImeAction.Done, onDone = create)
        SideButton(stringResource(R.string.create), onClick = create)
    }
    MainButton(
        stringResource(R.string.add),
        Modifier.fillMaxWidth().padding(top = 6.dp),
        enabled = chosen.isNotEmpty() && category != null,
    ) { category?.let { model.take(chosen, it) } }
}

@Composable
private fun FeedRow(feed: FoundFeed, on: Boolean, onTick: (Boolean) -> Unit) {
    val p = palette
    val often = when (val n = feed.perDay) {
        null -> null
        else -> when {
            n >= 1 -> stringResource(R.string.per_day, n.roundToInt())
            n * 7 >= 1 -> stringResource(R.string.per_week, (n * 7).roundToInt())
            else -> stringResource(R.string.rare)
        }
    }
    val about = listOfNotNull(if (feed.known) stringResource(R.string.known) else null, feed.side, often)
    Row(
        Modifier.fillMaxWidth().alpha(if (feed.known) .5f else 1f)
            .toggleable(on, enabled = !feed.known, role = Role.Checkbox, onValueChange = onTick)
            .heightIn(min = 56.dp).padding(vertical = 6.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        val shape = RoundedCornerShape(7.dp)
        Box(
            Modifier.size(24.dp).clip(shape).background(if (on) p.accent else Color.Transparent)
                .border(2.dp, if (on) p.accent else p.muted, shape),
            Alignment.Center,
        ) { if (on) Ph(R.drawable.ph_check, null, size = 16.dp, tint = p.onAccent) }
        Column(Modifier.weight(1f)) {
            Text(feed.title, style = Type.bodyStrong, color = p.text)
            if (about.isNotEmpty()) Text(about.joinToString(" · "), style = Type.small, color = p.muted)
        }
    }
}
