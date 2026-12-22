package brisa.app

import android.graphics.BitmapFactory
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import brisa.core.Brisa
import brisa.core.Room
import brisa.core.Tile
import brisa.core.Wall
import brisa.core.version
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The probe app: does the core run on a phone? One screen, a button, real
 * headlines. How Brisa looks on Android comes with the next stage.
 */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            MaterialTheme(if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()) {
                Surface(Modifier.fillMaxSize()) { Probe() }
            }
        }
    }
}

/** Rounds of image work after a refresh, as on the desktop. */
private const val IMAGE_ROUNDS = 12

@Composable
private fun Probe() {
    val app = LocalContext.current.applicationContext as App
    val scope = rememberCoroutineScope()
    var wall by remember { mutableStateOf<Wall?>(null) }
    var message by remember { mutableStateOf("") }
    var failed by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }

    // The core blocks: everything on the IO threads, errors on the screen.
    suspend fun run(work: suspend (Brisa) -> Unit) {
        busy = true
        try {
            withContext(Dispatchers.IO) { work(app.brisa) }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            Log.e("Brisa", "probe", e)
            message = e.message ?: e.toString()
            failed = true
        } finally {
            busy = false
        }
    }

    LaunchedEffect(Unit) { run { wall = it.wall(Room.Start) } }

    Column(Modifier.safeDrawingPadding().padding(horizontal = 16.dp)) {
        Row(
            Modifier.padding(vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Button(
                enabled = !busy,
                onClick = {
                    scope.launch {
                        run { brisa ->
                            val start = SystemClock.elapsedRealtime()
                            message = app.getString(R.string.refreshing)
                            failed = false
                            val done = brisa.refresh(onlyDue = false)
                            Log.i("Brisa", "refresh: ${SystemClock.elapsedRealtime() - start} ms, $done")
                            message = done.message
                            failed = done.offline
                            wall = brisa.wall(Room.Start)
                            var rounds = 0
                            while (rounds++ < IMAGE_ROUNDS) {
                                val round = brisa.loadImages()
                                if (round.changed) wall = brisa.wall(Room.Start)
                                if (!round.more) break
                            }
                            Log.i("Brisa", "images: ${SystemClock.elapsedRealtime() - start} ms")
                        }
                    }
                },
            ) { Text(stringResource(R.string.refresh)) }
            Column {
                val count = wall?.articles?.toInt() ?: 0
                Text(
                    pluralStringResource(R.plurals.articles, count, count),
                    fontWeight = FontWeight.Bold,
                )
                if (message.isNotEmpty()) {
                    Text(
                        message,
                        style = MaterialTheme.typography.bodySmall,
                        color = if (failed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
        // To report back: which Brisa on which phone.
        Text(
            "Brisa ${remember { runCatching(::version).getOrDefault("?") }} · ${Build.MODEL} · Android ${Build.VERSION.RELEASE}",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        LazyColumn(
            Modifier.padding(top = 12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            items(wall?.tiles.orEmpty(), key = Tile::id) { Headline(it) }
        }
    }
}

@Composable
private fun Headline(tile: Tile) {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        val picture by produceState<ImageBitmap?>(null, tile.image) {
            value = tile.image?.let { path ->
                withContext(Dispatchers.IO) { BitmapFactory.decodeFile(path)?.asImageBitmap() }
            }
        }
        Box(
            Modifier.size(96.dp, 64.dp).clip(RoundedCornerShape(8.dp))
                .background(MaterialTheme.colorScheme.surfaceVariant),
        ) {
            picture?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
        }
        Column {
            Text(tile.fullTitle, style = MaterialTheme.typography.titleSmall)
            Text(
                "${tile.source} · ${tile.age}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
