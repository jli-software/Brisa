package brisa.app

import android.content.Context
import android.content.Intent
import android.database.ContentObserver
import android.database.Cursor
import android.net.Uri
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

/** Keeps the name as it is: „text/plain“ would become `quellen.toml.txt`. */
private const val ANY_TYPE = "application/octet-stream"

/**
 * A folder of another app (kDrive, Nextcloud, the phone itself) that the
 * user chose in Android's folder picker. Only access; what goes in there and
 * when is the core's business.
 */
class Tree(context: Context, private val tree: Uri) : SyncStore {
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

    override fun list(dir: String): List<StoreEntry>? = guarded {
        look(dir)?.values?.map(Doc::entry)
    }

    override fun read(file: String): ByteArray = guarded {
        val doc = find(file) ?: throw FileNotFoundException(file)
        val input = resolver.openInputStream(uri(doc.id)) ?: throw StoreException.NoAnswer()
        input.use { it.readBytes() }
    }

    override fun write(file: String, bytes: ByteArray) = guarded {
        val dir = parent(file)
        val id = find(file)?.id ?: create(folder(dir), ANY_TYPE, last(file)).also { known.remove(dir) }
        // „t“: what was longer before must not stay behind.
        val out = resolver.openOutputStream(uri(id), "wt") ?: throw StoreException.NoAnswer()
        out.use { it.write(bytes) }
    }

    override fun makeDir(dir: String) = guarded {
        folder(dir)
        Unit
    }

    /** Not every app can move: a copy, then the old one goes. */
    override fun shift(file: String, dir: String, name: String) {
        write(if (dir.isEmpty()) name else "$dir/$name", read(file))
        remove(file)
    }

    override fun remove(file: String) = guarded {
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
            ?: throw StoreException.NoAnswer()
        val id = DocumentsContract.getDocumentId(made)
        // Something of that name was there already: „quellen (1).toml“ would
        // only confuse the other devices.
        val got = nameOf(id)
        if (got != null && got != name) {
            DocumentsContract.deleteDocument(resolver, uri(id))
            known.clear()
            throw StoreException.NoAnswer()
        }
        return id
    }

    /** Asks for a folder's files now; `null`: there is no such folder. */
    private fun look(dir: String): Map<String, Doc>? {
        val id = if (dir.isEmpty()) rootId else find(dir)?.takeIf { it.entry.dir }?.id ?: return null
        val docs = load(id)
        if (docs == null) {
            known.remove(dir)
            if (dir.isEmpty()) throw StoreException.Gone()
            // Its id may be an old one: the folder above is asked next time.
            known.remove(parent(dir))
            return null
        }
        if (docs.isEmpty() && dir.isNotEmpty()) {
            // Empty, gone or no network? The folder above knows.
            known.remove(dir)
            val above = look(parent(dir))
            if (above.isNullOrEmpty()) throw StoreException.NoAnswer()
            if (above[last(dir)]?.entry?.dir != true) return null
        }
        val folder = docs.firstOrNull { it.entry.dir }?.id
        if (dir.isEmpty() && folder != null && folder != aside) {
            aside = folder
            notes.edit().clear().putString(tree.toString(), folder).apply()
        }
        return docs.associateBy { it.entry.name }.also { known[dir] = it }
    }

    /**
     * All files of a folder. Cloud apps answer at once with nothing or a part
     * and „loading“, and say later that there is more.
     */
    private fun load(id: String): List<Doc>? {
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
        // Asked twice in a row, such an app may repeat its old answer, even
        // one from before Brisa's start.
        if (asked == id || asked == null) {
            val other = if (id != rootId) rootId else aside
            other?.let { query(DocumentsContract.buildChildDocumentsUriUsingTree(tree, it))?.close() }
        }
        asked = id
        val end = SystemClock.elapsedRealtime() + LIST_MS
        var background = false
        // How many files it had when nobody said that there is more.
        var before = -1
        var told = false
        while (true) {
            val news = Semaphore(0)
            val observer = object : ContentObserver(null) {
                override fun onChange(selfChange: Boolean) = news.release()
            }
            val cursor = query(children) ?: return null
            cursor.use {
                it.registerContentObserver(observer)
                try {
                    val extras = it.extras
                    if (extras.getString(DocumentsContract.EXTRA_ERROR) != null) throw StoreException.NoAnswer()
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
                    if (SystemClock.elapsedRealtime() > end) throw StoreException.NoAnswer()
                } finally {
                    it.unregisterContentObserver(observer)
                }
            }
        }
    }

    private fun query(children: Uri): Cursor? = try {
        resolver.query(
            children,
            arrayOf(
                Document.COLUMN_DOCUMENT_ID,
                Document.COLUMN_DISPLAY_NAME,
                Document.COLUMN_MIME_TYPE,
                Document.COLUMN_SIZE,
                Document.COLUMN_LAST_MODIFIED,
            ),
            null, null, null,
        )
    } catch (_: IllegalArgumentException) {
        // So the phone's own storage says „no such folder“.
        null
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

    /** Whatever another app throws becomes one of three reasons. */
    private inline fun <T> guarded(block: () -> T): T = try {
        block()
    } catch (e: StoreException) {
        Log.w("Brisa", "sync folder: $e")
        throw e
    } catch (e: SecurityException) {
        Log.w("Brisa", "sync folder", e)
        throw StoreException.Denied()
    } catch (e: Exception) {
        Log.w("Brisa", "sync folder", e)
        known.clear()
        throw StoreException.NoAnswer()
    }

    companion object {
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
