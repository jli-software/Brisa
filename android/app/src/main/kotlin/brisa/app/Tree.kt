package brisa.app

import android.content.Context
import android.content.Intent
import android.database.ContentObserver
import android.database.Cursor
import android.database.CursorWrapper
import android.net.Uri
import android.os.Build
import android.os.RemoteException
import android.os.SystemClock
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.util.Log
import brisa.core.StoreEntry
import brisa.core.StoreException
import brisa.core.SyncStore
import java.io.FileNotFoundException
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit

/** So long a cloud app may take to list a folder. */
private const val LIST_MS = 20_000L

/** A listing may come in pieces: so long nothing more has to come. */
private const val QUIET_MS = 200L

/** Word of news takes longer when Brisa is behind another app: then it looks itself. */
private const val LOOK_MS = 300L

/** From this many files on, a cloud app may have more of them to come. */
private const val PAGE = 100
private const val QUIET_LONG_MS = 2_000L

/** The storage of the phone itself. */
private const val PHONE = "com.android.externalstorage.documents"

/** No answer at all: so often it is asked again, after a growing pause. */
private const val TRIES = 3
private const val PAUSE_MS = 400L

/** Keeps the name as it is: „text/plain“ would become `quellen.toml.txt`. */
private const val ANY_TYPE = "application/octet-stream"

/**
 * A folder of another app (kDrive, Nextcloud, the phone itself) that the
 * user chose in Android's folder picker. Only access; what goes in there and
 * when is the core's business.
 */
class Tree(private val context: Context, private val tree: Uri) : SyncStore {
    private class Doc(val id: String, val entry: StoreEntry)

    private val resolver = context.contentResolver
    private val rootId = DocumentsContract.getTreeDocumentId(tree)

    /** Each folder as listed last: documents have ids, not paths. */
    private val known = HashMap<String, Map<String, Doc>>()

    /** The folder asked for last. */
    private var asked: String? = null

    /** Some folder in the chosen one, to ask for in between (see [load]). */
    private val notes = context.getSharedPreferences("tree", Context.MODE_PRIVATE)
    private var aside: String? = notes.getString(tree.toString(), null)

    /** The chosen folder's name. */
    fun name(): String = runCatching { nameOf(rootId) }.getOrNull()
        ?: rootId.substringAfterLast(':').substringAfterLast('/')

    override fun list(dir: String): List<StoreEntry>? = guarded("list", dir) {
        look(dir)?.values?.map(Doc::entry)
    }

    override fun read(file: String): ByteArray = guarded("read", file) {
        val doc = find(file) ?: throw FileNotFoundException(file)
        val input = resolver.openInputStream(uri(doc.id)) ?: silent("nothing to read")
        input.use { it.readBytes() }
    }

    override fun write(file: String, bytes: ByteArray) = guarded("write", file) {
        val dir = parent(file)
        val id = find(file)?.id ?: create(folder(dir), ANY_TYPE, last(file)).also { known.remove(dir) }
        // „t“: what was longer before must not stay behind.
        val out = resolver.openOutputStream(uri(id), "wt") ?: silent("nothing to write to")
        out.use { it.write(bytes) }
    }

    override fun makeDir(dir: String) = guarded("make", dir) {
        folder(dir)
        Unit
    }

    /** Not every app can move: a copy, then the old one goes. */
    override fun shift(file: String, dir: String, name: String) {
        write(if (dir.isEmpty()) name else "$dir/$name", read(file))
        remove(file)
    }

    override fun remove(file: String) = guarded("remove", file) {
        find(file)?.let { DocumentsContract.deleteDocument(resolver, uri(it.id)) }
        known.remove(parent(file))
        Unit
    }

    // ---- documents

    private fun uri(id: String): Uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)

    private fun parent(path: String) = path.substringBeforeLast('/', "")

    private fun last(path: String) = path.substringAfterLast('/')

    /** Missing in an old listing, a file may be there by now: that is asked anew. */
    private fun find(path: String): Doc? =
        known[parent(path)]?.get(last(path)) ?: look(parent(path))?.get(last(path))

    private fun nameOf(id: String): String? =
        resolver.query(uri(id), arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }

    /** The id of a folder, made if it is missing. */
    private fun folder(path: String): String {
        if (path.isEmpty()) return rootId
        val above = folder(parent(path))
        find(path)?.takeIf { it.entry.dir }?.let { return it.id }
        return create(above, Document.MIME_TYPE_DIR, last(path)).also { known.remove(parent(path)) }
    }

    private fun create(dir: String, type: String, name: String): String {
        val made = DocumentsContract.createDocument(resolver, uri(dir), type, name)
            ?: silent("not made")
        val id = DocumentsContract.getDocumentId(made)
        // Something of that name was there already: „quellen (1).toml“ would
        // only confuse the other devices.
        val got = nameOf(id)
        if (got != null && got != name) {
            DocumentsContract.deleteDocument(resolver, uri(id))
            known.clear()
            silent("made under another name")
        }
        return id
    }

    /** Asks for a folder's files now; `null`: there is no such folder. */
    private fun look(dir: String): Map<String, Doc>? {
        val id = if (dir.isEmpty()) rootId else find(dir)?.takeIf { it.entry.dir }?.id ?: return null
        val docs = load(id)
        if (docs == null && dir.isEmpty()) {
            known.clear()
            throw StoreException.Gone()
        }
        if (docs.isNullOrEmpty() && dir.isNotEmpty()) {
            // Empty, gone or no network? The folder above knows.
            known.remove(dir)
            val above = look(parent(dir))
            if (above.isNullOrEmpty()) silent("empty")
            if (above[last(dir)]?.entry?.dir != true) return null
        }
        // It is there under a new id: next time.
        if (docs == null) silent("moved")
        val folder = docs.firstOrNull { it.entry.dir }?.id
        if (dir.isEmpty() && folder != null && folder != aside) {
            aside = folder
            notes.edit().clear().putString(tree.toString(), folder).apply()
        }
        return docs.associateBy { it.entry.name }.also { known[dir] = it }
    }

    /**
     * Only the phone's own storage can say that a folder is gone. A cloud app
     * says the same when it just does not know it, or failed.
     */
    private fun missing(id: String): Boolean = tree.authority == PHONE && try {
        resolver.query(uri(id), null, null, null, null)?.use { it.count == 0 } ?: true
    } catch (_: IllegalArgumentException) {
        true
    }

    /**
     * All files of a folder; `null`: there is no such folder (see [missing]).
     * Cloud apps answer at once with nothing or a part and „loading“, and say
     * later that there is more.
     */
    private fun load(id: String): List<Doc>? {
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
        // Asked twice in a row, such an app may repeat its old answer, even
        // one from before Brisa's start.
        if (asked == id || asked == null) askElsewhere(id)
        asked = id
        val end = SystemClock.elapsedRealtime() + LIST_MS
        var background = false
        // How many files it had when nobody said that there is more.
        var before = -1
        var told = false
        var silences = 0
        while (true) {
            val news = Semaphore(0)
            val observer = object : ContentObserver(null) {
                override fun onChange(selfChange: Boolean) = news.release()
            }
            val cursor = try {
                query(children)
            } catch (_: IllegalArgumentException) {
                null
            }
            if (cursor == null) {
                // Not „gone“: also an app that failed inside or was ended
                // answers with nothing.
                if (missing(id)) return null
                if (++silences > TRIES) {
                    // The id may be an old one: it is looked up next time.
                    known.clear()
                    silent("null x$silences")
                }
                Thread.sleep(PAUSE_MS * silences)
                askElsewhere(id)
                before = -1
                told = false
                continue
            }
            cursor.use {
                it.registerContentObserver(observer)
                try {
                    val extras = it.extras
                    if (extras.getString(DocumentsContract.EXTRA_ERROR) != null) silent("error")
                    val loading = extras.getBoolean(DocumentsContract.EXTRA_LOADING)
                    background = background || loading
                    val docs = rows(it)
                    if (!background) return docs
                    // Told, or the same files twice; nothing at all is no
                    // answer until the app says so.
                    val same = docs.isNotEmpty() && docs.size == before
                    if (loading || !told && !same) {
                        if (news.tryAcquire(LOOK_MS, TimeUnit.MILLISECONDS)) told = true
                    } else {
                        val quiet = if (docs.size < PAGE) QUIET_MS else QUIET_LONG_MS
                        if (!news.tryAcquire(quiet, TimeUnit.MILLISECONDS)) return docs
                        told = true
                    }
                    before = docs.size
                    if (SystemClock.elapsedRealtime() > end) silent("still loading")
                } finally {
                    it.unregisterContentObserver(observer)
                }
            }
        }
    }

    /** Another folder than [id], so that its app does not repeat itself. */
    private fun askElsewhere(id: String) {
        val other = (if (id != rootId) rootId else aside) ?: return
        try {
            query(DocumentsContract.buildChildDocumentsUriUsingTree(tree, other))?.close()
        } catch (_: IllegalArgumentException) {
            // That one is gone; it was only to ask.
        }
    }

    /**
     * Every column the app has, as Android's own picker asks. With a choice
     * of columns kDrive fails at the second question for a folder: it copies
     * its kept answer and expects all of them there.
     *
     * Tied loosely to that app: were it to end, Android would otherwise end
     * Brisa with it.
     */
    private fun query(children: Uri): Cursor? {
        val client = resolver.acquireUnstableContentProviderClient(children) ?: return null
        var cursor: Cursor? = null
        try {
            cursor = client.query(children, null, null, null, null)
        } catch (_: RemoteException) {
            // It ended; the next question starts it again.
        } finally {
            if (cursor == null) client.close()
        }
        return cursor?.let {
            object : CursorWrapper(it) {
                override fun close() {
                    super.close()
                    client.close()
                }
            }
        }
    }

    private fun rows(cursor: Cursor): List<Doc> = buildList {
        // Apps may leave out columns they do not know.
        val at = { name: String -> cursor.getColumnIndex(name) }
        val id = at(Document.COLUMN_DOCUMENT_ID)
        val name = at(Document.COLUMN_DISPLAY_NAME)
        val type = at(Document.COLUMN_MIME_TYPE)
        val size = at(Document.COLUMN_SIZE)
        val modified = at(Document.COLUMN_LAST_MODIFIED)
        while (cursor.moveToNext()) {
            val entry = StoreEntry(
                name = cursor.getString(name) ?: continue,
                dir = cursor.getString(type) == Document.MIME_TYPE_DIR,
                len = (if (size < 0) 0L else cursor.getLong(size)).coerceAtLeast(0).toULong(),
                modified = if (modified < 0) 0L else cursor.getLong(modified) / 1000,
            )
            add(Doc(cursor.getString(id) ?: continue, entry))
        }
    }

    /** No usable answer; [why] is for [trouble]. */
    private fun silent(why: String): Nothing {
        silence = why
        throw StoreException.NoAnswer()
    }

    private var silence = ""

    /** Whatever another app throws becomes one of three reasons. */
    private inline fun <T> guarded(what: String, path: String, block: () -> T): T = try {
        block()
    } catch (e: StoreException) {
        Log.w("Brisa", "sync folder: $e")
        note(what, path, if (e is StoreException.NoAnswer) silence else "gone")
        throw e
    } catch (e: SecurityException) {
        Log.w("Brisa", "sync folder", e)
        note(what, path, "SecurityException")
        known.clear()
        // Cloud apps also refuse what they do not know at the moment.
        throw if (held()) StoreException.NoAnswer() else StoreException.Denied()
    } catch (e: Exception) {
        Log.w("Brisa", "sync folder", e)
        note(what, path, e.javaClass.simpleName)
        known.clear()
        throw StoreException.NoAnswer()
    }

    private fun held() = resolver.persistedUriPermissions.any { it.uri == tree && it.isReadPermission && it.isWritePermission }

    /** For a report: no names of folders or accounts, no addresses. */
    private fun note(what: String, path: String, why: String) {
        val place = when {
            path.isEmpty() -> "."
            '/' in path -> path.substringBefore('/') + "/"
            path in OWN -> path
            else -> "*"
        }
        val app = tree.authority.orEmpty()
        val packages = context.packageManager
        fun version(name: String?) = runCatching { packages.getPackageInfo(name!!, 0).versionName }.getOrNull() ?: "?"
        val its = runCatching { packages.resolveContentProvider(app, 0)?.packageName }.getOrNull()
        trouble = "Brisa ${version(context.packageName)}, Android ${Build.VERSION.RELEASE}, $app ${version(its)}, $what $place: $why" +
            if (held()) "" else ", no permission"
    }

    companion object {
        private val OWN = setOf("quellen.toml", "einstellungen.toml", "gelesen", "ki", "farben", "konflikte", "Brisa")

        /** What went wrong last, for a report. */
        @Volatile
        var trouble: String? = null

        private const val ACCESS = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION

        /** The permission outlives the app's end. */
        fun hold(context: Context, tree: Uri) = context.contentResolver.takePersistableUriPermission(tree, ACCESS)

        /** Gives back every folder but this one. */
        fun holdOnly(context: Context, address: String?) {
            val resolver = context.contentResolver
            for (held in resolver.persistedUriPermissions) {
                if (held.uri.toString() == address) continue
                try {
                    resolver.releasePersistableUriPermission(held.uri, ACCESS)
                } catch (e: SecurityException) {
                    Log.w("Brisa", "release", e)
                }
            }
        }
    }
}
