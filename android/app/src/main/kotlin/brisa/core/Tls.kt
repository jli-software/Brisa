package brisa.core

import android.content.Context

/**
 * Hands the app's context to the library: Android checks the certificates
 * (ffi/src/tls.rs). Once, before [Brisa.open].
 */
object Tls {
    init {
        System.loadLibrary("brisa_ffi")
    }

    @JvmStatic
    external fun init(context: Context)
}
