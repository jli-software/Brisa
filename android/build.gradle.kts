plugins {
    alias(libs.plugins.android.application) apply false
    // Its version is Kotlin's version, too (AGP brings Kotlin itself).
    alias(libs.plugins.compose.compiler) apply false
}
