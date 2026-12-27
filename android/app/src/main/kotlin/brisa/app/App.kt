package brisa.app

import android.app.Application
import android.content.Context
import android.net.Uri
import android.os.SystemClock
import android.util.Log
import brisa.core.Brisa
import brisa.core.Tls
import java.io.File

/** Holds the one open Brisa for the whole process. */
class App : Application() {
    val brisa: Brisa by lazy {
        val start = SystemClock.elapsedRealtime()
        Tls.init(this)
        Brisa.open(File(filesDir, "brisa").path, systemLanguage(this))
            .also { brisa ->
                brisa.attachKeys(Keys(this))
                val folder = brisa.syncAddress()
                if (folder != null) brisa.syncAttach(Tree(this, Uri.parse(folder)))
                Tree.holdOnly(this, folder)
                Log.i("Brisa", "open: ${SystemClock.elapsedRealtime() - start} ms")
            }
    }

    override fun onCreate() {
        super.onCreate()
        // Without the background Brisa still works.
        runCatching { Background.plan(this) }.onFailure { Log.w("Brisa", "plan", it) }
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= TRIM_MEMORY_BACKGROUND) Pictures.clear()
    }
}

/** The phone's language, also the one set for this app alone. */
fun systemLanguage(context: Context): String =
    context.resources.configuration.locales[0].toLanguageTag()
