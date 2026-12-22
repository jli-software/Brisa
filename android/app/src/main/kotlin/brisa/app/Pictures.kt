package brisa.app

import android.graphics.ImageDecoder
import android.util.Log
import android.util.LruCache
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Pictures from the core's cache. They are files, already in the size they
 * are shown in (`images.rs`), so all there is to do: decode, and keep.
 */
object Pictures {
    private val dispatcher = Dispatchers.IO.limitedParallelism(4)

    private val kept = object : LruCache<String, ImageBitmap>(
        (Runtime.getRuntime().maxMemory() / 1024 / 5).toInt(),
    ) {
        override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4 / 1024
    }

    fun kept(path: String): ImageBitmap? = kept[path]

    fun clear() = kept.evictAll()

    suspend fun load(path: String): ImageBitmap? = kept[path] ?: withContext(dispatcher) {
        try {
            ImageDecoder.decodeBitmap(ImageDecoder.createSource(File(path)))
                .asImageBitmap().also { kept.put(path, it) }
        } catch (e: IOException) {
            // Gone or broken: the tile shows its source instead.
            Log.w("Brisa", "picture: ${e.message}")
            null
        }
    }
}

/** The picture at `path`; `null` while it loads, or if there is none. */
@Composable
fun picture(path: String?): ImageBitmap? {
    var bitmap by remember(path) { mutableStateOf(path?.let(Pictures::kept)) }
    if (path != null && bitmap == null) {
        LaunchedEffect(path) { bitmap = Pictures.load(path) }
    }
    return bitmap
}
