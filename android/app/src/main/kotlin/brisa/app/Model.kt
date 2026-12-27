package brisa.app

import android.app.Application
import android.net.Uri
import android.os.Build
import android.util.Log
import androidx.annotation.StringRes
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import brisa.core.AiInfo
import brisa.core.Brisa
import brisa.core.Category
import brisa.core.Chosen
import brisa.core.Colored
import brisa.core.FoundFeed
import brisa.core.FoundSite
import brisa.core.Language
import brisa.core.Look
import brisa.core.Prefs
import brisa.core.Reader
import brisa.core.Room
import brisa.core.Source
import brisa.core.SyncInfo
import brisa.core.Tile
import brisa.core.Wall
import brisa.core.addressIn
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The bar below. */
enum class Tab { START, URGENT, COLORS, SEARCH }

/** What lies over everything else. */
enum class Page { SETTINGS, SOURCES, ADD, SYNC, AI }

/** A line that shows for a moment: a text of the core, or one of the app. */
class Notice(val text: String?, @param:StringRes val id: Int = 0, vararg val args: Any)

/** A wall as read; [mix] counts up when it was mixed anew: then it starts at the top. */
@Immutable
class Shown(val wall: Wall, val mix: Int)

/** The open card: the articles as they stood on the wall, and where it opened. */
@Immutable
class Reading(val tiles: List<Tile>, val start: Int)

/** Rounds of image work after a refresh, as on the desktop. */
private const val IMAGE_ROUNDS = 12

/** Steps of the AI in a row; more come with the next fetch. */
private const val AI_STEPS = 60

/** While the app is in front: look for due sources this often. */
private const val EVERY_MS = 5 * 60_000L

/** The same without a connection: it may be back any moment. */
private const val EVERY_OFFLINE_MS = 20_000L

/** The largest OPML file worth reading; the core has its own limit below. */
private const val MAX_OPML_BYTES = 16 * 1024 * 1024

/**
 * What the screen shows and what the user does. All of it comes from the
 * core; nothing here decides what is shown or in which order.
 */
class Model(private val app: Application, private val saved: SavedStateHandle) : AndroidViewModel(app) {
    // Short calls one after the other, so „read“ is written before the wall
    // is read again. The slow ones (network) run beside it.
    private val line = Dispatchers.IO.limitedParallelism(1)

    private suspend fun <T> core(block: (Brisa) -> T): T =
        withContext(line) { block((app as App).brisa) }

    private suspend fun <T> slow(block: (Brisa) -> T): T =
        withContext(Dispatchers.IO) { block((app as App).brisa) }

    /** The core did not open: nothing else works. */
    var broken by mutableStateOf<String?>(null)
        private set
    var prefs by mutableStateOf<Prefs?>(null)
        private set
    var notice by mutableStateOf<Notice?>(null)
        private set

    var tab by mutableStateOf(saved.get<String>("tab")?.let(Tab::valueOf) ?: Tab.START)
        private set
    /** The room of „Start“: itself, „Leicht“ or a category. */
    var room by mutableStateOf(roomOf(saved["room"]))
        private set
    var page by mutableStateOf(saved.get<String>("page")?.let(Page::valueOf))
        private set

    val walls = mutableStateMapOf<Room, Shown>()
    private var mix = 0
    var categories by mutableStateOf(emptyList<Category>())
        private set
    var urgent by mutableIntStateOf(0)
        private set

    /** There is something to draw. */
    var ready by mutableStateOf(false)
        private set
    var fetching by mutableStateOf(false)
        private set
    /** The last fetch reached nothing. */
    var offline by mutableStateOf(false)
        private set
    var pulling by mutableStateOf(false)
        private set
    private var images: Job? = null

    init {
        launch {
            try {
                core { it.setLanguage(systemLanguage(app)) }
                prefs = core(Brisa::prefs)
                sync = core(Brisa::syncInfo)
                ai = core(Brisa::aiInfo)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                Log.e("Brisa", "open", e)
                broken = e.message ?: e.toString()
                return@launch
            }
            try {
                reload()
                // Their names, for the card.
                colors = core(Brisa::colors)
            } finally {
                ready = true
            }
            // The system ended the app under an open card.
            val among = saved.get<LongArray>("among") ?: return@launch
            saved.get<Long>("open")?.let { id -> open(id, core { it.tilesOf(among.toList()) }) }
        }
    }

    /** Errors of the core are texts for the user. */
    private fun launch(block: suspend () -> Unit): Job = viewModelScope.launch {
        try {
            block()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            Log.w("Brisa", "failed", e)
            show(Notice(e.message ?: e.toString()))
        }
    }

    fun show(notice: Notice) {
        this.notice = notice
    }

    fun noticeOver(seen: Notice) {
        if (notice === seen) notice = null
    }

    // ---- where the user is

    val here: Room get() = if (tab == Tab.URGENT) Room.Urgent else room

    /** The articles in front of the user, in their order. */
    private fun tiles(): List<Tile> = when (tab) {
        Tab.START, Tab.URGENT -> walls[here]?.wall?.tiles.orEmpty()
        Tab.COLORS -> colored
        Tab.SEARCH -> hits
    }

    fun go(to: Tab) {
        // „Start“ once more: back to the first room, and there to the top.
        if (to == Tab.START && tab == Tab.START) {
            if (room == Room.Start) mix++
            return enter(Room.Start)
        }
        tab = to
        saved["tab"] = to.name
        launch(::reload)
    }

    fun enter(to: Room) {
        room = to
        saved["room"] = keyOf(to)
        launch(::reload)
    }

    fun turn(to: Page?) {
        page = to
        saved["page"] = to?.name
        when (to) {
            Page.SOURCES -> launch { sources = core(Brisa::sources) }
            Page.SETTINGS -> launch {
                sources = core(Brisa::sources)
                ai = core(Brisa::aiInfo)
            }
            Page.AI -> launch { ai = core(Brisa::aiInfo) }
            Page.SYNC -> launch { sync = core(Brisa::syncInfo) }
            Page.ADD -> {}
            null -> launch(::reload)
        }
    }

    /** Reads again what is in front of the user. */
    private suspend fun reload() {
        when (tab) {
            Tab.START, Tab.URGENT -> {
                val at = here
                val wall = core { it.wall(at) }
                categories = core(Brisa::categories)
                // The category is gone: back to „Start“.
                if (at is Room.Category && categories.none { it.id == at.id }) {
                    walls.remove(at)
                    if (room == at) {
                        room = Room.Start
                        saved["room"] = keyOf(room)
                    }
                    return reload()
                }
                walls[at] = Shown(wall, mix)
                urgent = wall.urgent.toInt()
            }
            Tab.COLORS -> {
                colors = core(Brisa::colors)
                val wanted = color
                colored = core { it.colorWall(wanted.toUInt()) }
            }
            Tab.SEARCH -> find()
        }
    }

    // ---- fetching

    /** While the app is in front: what is due, now and every few minutes. */
    suspend fun watch() {
        launch { sync() }
        while (true) {
            launch { fetch(asked = false) }.join()
            delay(if (offline) EVERY_OFFLINE_MS else EVERY_MS)
        }
    }

    fun pull() {
        pulling = true
        launch {
            try {
                fetch(asked = true)
            } finally {
                pulling = false
            }
        }
    }

    private suspend fun fetch(asked: Boolean) {
        if (broken != null) return
        fetching = true
        try {
            val done = slow { it.refresh(onlyDue = !asked) }
            offline = done.offline
            if (asked) {
                mix++
                show(Notice(done.message))
            }
            reload()
        } finally {
            fetching = false
        }
        loadImages()
        if (!offline) {
            launch {
                // What other devices know of the new articles, then the rest.
                try {
                    sync()
                } finally {
                    think()
                }
            }
        }
    }

    /** Pictures come bit by bit; the wall is read again after each round. */
    private fun loadImages() {
        if (images?.isActive == true) return
        images = launch {
            repeat(IMAGE_ROUNDS) {
                val round = slow(Brisa::loadImages)
                if (round.changed) reload()
                if (!round.more) return@launch
            }
        }
    }

    /** „N neue – zeigen“. */
    fun showNew() = launch {
        core(Brisa::showNew)
        mix++
        reload()
    }

    // ---- the AI

    var ai by mutableStateOf<AiInfo?>(null)
        private set
    /** Why the AI stopped, until it works again. */
    var aiProblem by mutableStateOf<String?>(null)
        private set
    /** The open article the AI has in hand or takes next. */
    var preparing by mutableStateOf<Long?>(null)
        private set
    private var thinks: Job? = null

    /** Step by step until all is prepared; the wall follows after each. */
    private fun think() {
        if (thinks?.isActive == true || broken != null) return
        thinks = launch {
            var worked = false
            try {
                for (step in 1..AI_STEPS) {
                    val first = preparing
                    val round = slow { it.think(first) }
                    aiProblem = round.problem
                    if (round.changed) {
                        worked = true
                        reload()
                        for (id in readers.keys.toList()) core { it.article(id) }?.let { readers[id] = it }
                    }
                    // Another one was opened meanwhile: that one, too.
                    val another = preparing != first
                    if (!another) preparing = null
                    if (!round.more && !another) break
                }
            } finally {
                preparing = null
            }
            ai = core(Brisa::aiInfo)
            // The other devices need not ask again.
            if (worked) sync()
        }
    }

    /** The whole article if the feed had only a teaser, then its reading help. */
    private fun prepare(id: Long) = launch {
        if (slow { it.loadPage(id) }) core { it.article(id) }?.let { readers[id] = it }
        if (ai?.hasKey == true && core { it.unprepared(id) }) {
            preparing = id
            think()
        }
    }

    /** A change on the page „KI“, then its new state. */
    private fun tune(change: (Brisa) -> Unit) = launch {
        try {
            core(change)
        } finally {
            ai = core(Brisa::aiInfo)
        }
    }

    fun provider(key: String) {
        aiProblem = null
        tune { it.chooseProvider(key) }
    }

    fun tone(key: String) = tune { it.chooseTone(key) }

    fun depth(key: String) = tune { it.chooseDepth(key) }

    fun wish(text: String) = tune { it.setWish(text) }

    fun profile(products: String, companies: String) = tune { it.setProfile(products, companies) }

    fun budget(francs: String) = tune { it.setBudget(francs) }

    fun forgetKey() {
        aiProblem = null
        tune(Brisa::removeKey)
    }

    /** The key is being tried. */
    var testing by mutableStateOf(false)
        private set

    /** Keeps the key, tries it, and the AI starts. */
    fun keepKey(key: String) = launch {
        core { it.saveKey(key) }
        ai = core(Brisa::aiInfo)
        test()
    }

    fun testKey() = launch { test() }

    private suspend fun test() {
        testing = true
        aiProblem = null
        try {
            show(Notice(slow(Brisa::testKey)))
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            aiProblem = e.message
            return
        } finally {
            testing = false
        }
        think()
    }

    // ---- the background

    var hours by mutableIntStateOf(Background.hours(app))
        private set

    fun every(hours: Int) {
        Background.choose(app, hours)
        this.hours = hours
    }

    // ---- the card

    var reading by mutableStateOf<Reading?>(null)
        private set
    val readers = mutableStateMapOf<Long, Reader>()
    /** The article the card was closed at: the wall brings it into view. */
    var back by mutableStateOf<Long?>(null)
        private set

    fun open(id: Long, among: List<Tile> = tiles()) {
        val at = among.indexOfFirst { it.id == id }
        if (at < 0) return
        back = null
        reading = Reading(among, at)
        saved["open"] = id
        saved["among"] = LongArray(among.size) { among[it].id }
    }

    fun read(id: Long) = launch {
        core { it.article(id) }?.let { readers[id] = it }
    }

    /** The card shows `id`: from now on it is read. */
    fun arrive(id: Long) = launch {
        saved["open"] = id
        core { it.setRead(id, true) }
        prepare(id)
        reload()
    }

    /** The card closes, at `id`. */
    fun leave(id: Long) {
        if (reading?.let { it.tiles[it.start].id } != id) back = id
        saved.remove<Long>("open")
        saved.remove<LongArray>("among")
    }

    fun closed() {
        reading = null
        readers.clear()
    }

    fun wentBack() {
        back = null
    }

    fun paint(id: Long, color: Int, on: Boolean) = launch {
        core { it.setColor(id, color.toUInt(), on) }
        core { it.article(id) }?.let { readers[id] = it }
        reload()
    }

    // ---- colors

    var colors by mutableStateOf(emptyList<Colored>())
        private set
    var color by mutableIntStateOf(saved["color"] ?: 1)
        private set
    var colored by mutableStateOf(emptyList<Tile>())
        private set

    fun pick(color: Int) {
        this.color = color
        saved["color"] = color
        launch(::reload)
    }

    // ---- search

    var query by mutableStateOf(saved["query"] ?: "")
        private set
    var hits by mutableStateOf(emptyList<Tile>())
        private set
    /** What [hits] belong to. */
    var found by mutableStateOf("")
        private set
    private var typing: Job? = null

    fun type(text: String) {
        query = text
        saved["query"] = text
        typing?.cancel()
        typing = launch {
            delay(150)
            find()
        }
    }

    private suspend fun find() {
        val wanted = query
        val tiles = core { it.search(wanted) }
        if (wanted == query) {
            hits = tiles
            found = wanted
        }
    }

    // ---- sources

    var sources by mutableStateOf(emptyList<Source>())
        private set
    var address by mutableStateOf(saved["address"] ?: "")
        private set
    var site by mutableStateOf<FoundSite?>(null)
        private set
    var finding by mutableStateOf(false)
        private set
    var addError by mutableStateOf<String?>(null)
        private set
    private var looking: Job? = null

    fun remove(source: Source) = launch {
        core { it.removeSource(source.id) }
        sources = core(Brisa::sources)
        readAgain()
    }

    /** Sources changed: every wall, not only the one in front. */
    private suspend fun readAgain() {
        walls.keys.retainAll { it == here }
        reload()
    }

    fun add() {
        write("")
        turn(Page.ADD)
    }

    /** A page shared from another app. */
    fun shared(text: String) {
        write(addressIn(text) ?: text.trim().take(300))
        turn(Page.ADD)
        look()
    }

    fun write(text: String) {
        looking?.cancel()
        finding = false
        address = text
        saved["address"] = text
        site = null
        addError = null
    }

    fun look() {
        looking?.cancel()
        val wanted = address
        site = null
        addError = null
        finding = true
        looking = viewModelScope.launch {
            try {
                val answer = slow { it.checkAddress(wanted) }
                categories = core(Brisa::categories)
                if (wanted == address) site = answer
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                if (wanted == address) addError = e.message
            } finally {
                if (wanted == address) finding = false
            }
        }
    }

    fun addCategory(name: String, then: (Long) -> Unit) = launch {
        val id = core { it.addCategory(name) }
        categories = core(Brisa::categories)
        then(id)
    }

    fun take(feeds: List<FoundFeed>, category: Long) = launch {
        finding = true
        try {
            for (feed in feeds) slow { it.addSource(feed.url, feed.title, category) }
        } finally {
            finding = false
        }
        write("")
        turn(Page.SOURCES)
        show(Notice(null, R.string.added))
        readAgain()
        loadImages()
    }

    fun import(file: Uri) = launch {
        val text = withContext(Dispatchers.IO) {
            runCatching {
                app.contentResolver.openInputStream(file)!!.use { input ->
                    val bytes = input.readNBytesUpTo(MAX_OPML_BYTES)
                    String(bytes, Charsets.UTF_8)
                }
            }.onFailure { Log.w("Brisa", "opml", it) }.getOrNull()
        } ?: return@launch show(Notice(null, R.string.file_unreadable))
        val done = slow { it.importOpml(text) }
        sources = core(Brisa::sources)
        show(Notice(null, R.string.imported, done.added.toInt(), done.known.toInt()))
        readAgain()
        if (done.added > 0u) launch { fetch(asked = false) }
    }

    // ---- the sync folder

    var sync by mutableStateOf<SyncInfo?>(null)
        private set
    /** What exactly went wrong with the folder, for a report. */
    var trouble by mutableStateOf<String?>(null)
        private set
    /** Syncs that run or wait for the one that runs. */
    private var syncs by mutableIntStateOf(0)
    val syncing: Boolean get() = syncs > 0

    /** The user goes elsewhere: what was read here goes up now. */
    fun left() {
        launch { sync(leaving = true) }
    }

    fun syncNow() = launch { sync() }

    private suspend fun sync(leaving: Boolean = false) {
        if (broken != null) return
        // Right after the start it is not read yet.
        val info = sync ?: core(Brisa::syncInfo)
        if (!info.on || info.asking) return
        syncs++
        Tree.trouble = null
        val done = try {
            slow(Brisa::syncNow)
        } finally {
            syncs--
        }
        sync = core(Brisa::syncInfo).also { trouble = Tree.trouble.takeIf { _ -> it.problem != null } }
        if (done.changed) {
            // Look, color names, sources, articles: all of it may be new.
            prefs = core(Brisa::prefs)
            colors = core(Brisa::colors)
            ai = core(Brisa::aiInfo)
            if (page == Page.SETTINGS || page == Page.SOURCES) sources = core(Brisa::sources)
            readAgain()
        }
        // Behind other apps there is no network; coming back fetches anyway.
        if (done.newSources && !leaving) fetch(asked = false)
    }

    /** The user picked a folder in Android's picker. */
    fun choose(tree: Uri) = link { brisa ->
        Tree.hold(app, tree)
        val folder = Tree(app, tree)
        brisa.syncChoose(folder, tree.toString(), folder.name(), Build.MODEL) == Chosen.ON
    }

    /** „Übernehmen“ or „Zusammenführen“. */
    fun answer(adopt: Boolean) = link { brisa ->
        brisa.syncAnswer(adopt)
        true
    }

    /** „Ausschalten“ or „Nicht jetzt“. */
    fun unlink() = link { brisa ->
        brisa.syncOff()
        false
    }

    fun rename(device: String) = launch {
        slow { it.syncRename(device) }
        sync = core(Brisa::syncInfo)
    }

    /** Another folder, or none; then a sync if [change] says so. */
    private fun link(change: (Brisa) -> Boolean) = launch {
        syncs++
        Tree.trouble = null
        trouble = null
        val on = try {
            slow(change)
        } catch (e: Exception) {
            trouble = Tree.trouble
            throw e
        } finally {
            syncs--
            val info = core(Brisa::syncInfo)
            // The question is still open: it needs its folder.
            if (!info.asking) core { Tree.holdOnly(app, it.syncAddress()) }
            sync = info
        }
        if (on) sync()
    }

    // ---- settings

    fun look(look: Look) = launch {
        core { it.setLook(look) }
        prefs = core(Brisa::prefs)
    }

    fun language(language: Language) = launch {
        core { it.chooseLanguage(language, systemLanguage(app)) }
        prefs = core(Brisa::prefs)
        // Ages, color names and signs are texts of the core.
        colors = core(Brisa::colors)
        ai = core(Brisa::aiInfo)
        aiProblem = null
        readAgain()
    }

    /** The phone's language may have changed. */
    fun systemLanguageIs(tag: String) = launch {
        if (broken == null) core { it.setLanguage(tag) }
    }
}

/** At most `max` bytes (`InputStream.readNBytes` needs Android 13). */
private fun java.io.InputStream.readNBytesUpTo(max: Int): ByteArray {
    val out = java.io.ByteArrayOutputStream()
    val buffer = ByteArray(64 * 1024)
    while (out.size() < max) {
        val n = read(buffer, 0, minOf(buffer.size, max - out.size()))
        if (n < 0) break
        out.write(buffer, 0, n)
    }
    return out.toByteArray()
}

/** A room as a text, to keep it over the end of the process. */
fun keyOf(room: Room): String = when (room) {
    Room.Start -> "start"
    Room.Light -> "light"
    Room.Urgent -> "urgent"
    is Room.Category -> "c${room.id}"
}

private fun roomOf(key: String?): Room = when {
    key == "light" -> Room.Light
    key?.startsWith("c") == true -> key.drop(1).toLongOrNull()?.let { Room.Category(it) } ?: Room.Start
    else -> Room.Start
}
