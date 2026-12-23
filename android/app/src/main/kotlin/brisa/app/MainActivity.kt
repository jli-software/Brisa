package brisa.app

import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color.TRANSPARENT
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.ViewTreeObserver
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import brisa.core.Language
import brisa.core.Look
import java.util.Locale
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val model: Model by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) take(intent) else model.systemLanguageIs(systemLanguage(this))
        setContent {
            val prefs = model.prefs
            val dark = isDark(prefs?.look ?: Look.SYSTEM)
            LaunchedEffect(dark) { bars(dark) }
            InLanguage(prefs?.language ?: Language.SYSTEM) {
                BrisaTheme(dark) { Main(model) }
            }
        }
        waitForTheWall()
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) { model.watch() }
        }
    }

    override fun onStop() {
        super.onStop()
        // Turning the phone is not leaving.
        if (!isChangingConfigurations) model.left()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        take(intent)
    }

    /** „Teilen“ in another app: an address. */
    private fun take(intent: Intent?) {
        if (intent?.action != Intent.ACTION_SEND) return
        intent.getStringExtra(Intent.EXTRA_TEXT)?.let(model::shared)
    }

    /** Dark or light icons in the system's bars, by Brisa's theme, not the phone's. */
    private fun bars(dark: Boolean) {
        val style = if (dark) SystemBarStyle.dark(TRANSPARENT) else SystemBarStyle.light(TRANSPARENT, TRANSPARENT)
        enableEdgeToEdge(style, style)
        // The bar below has its own ground.
        if (Build.VERSION.SDK_INT >= 29) window.isNavigationBarContrastEnforced = false
    }

    /** The start picture stays until there is a wall: no empty frame between. */
    private fun waitForTheWall() {
        val content = findViewById<View>(android.R.id.content)
        content.viewTreeObserver.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
            override fun onPreDraw(): Boolean {
                val ready = model.broken != null || model.prefs != null && model.ready
                if (ready) content.viewTreeObserver.removeOnPreDrawListener(this)
                return ready
            }
        })
    }
}

/** The app's texts in the chosen language. */
@Composable
private fun InLanguage(language: Language, content: @Composable () -> Unit) {
    val locale = when (language) {
        Language.SYSTEM -> null
        Language.GERMAN -> Locale.forLanguageTag("de-CH")
        Language.ENGLISH -> Locale.ENGLISH
    }
    val context = LocalContext.current
    val current = LocalConfiguration.current
    val config = remember(locale, current) {
        Configuration(current).apply { if (locale != null) setLocale(locale) }
    }
    val resources = remember(config, context) { context.createConfigurationContext(config).resources }
    CompositionLocalProvider(
        LocalConfiguration provides config,
        LocalResources provides resources,
        content = content,
    )
}
