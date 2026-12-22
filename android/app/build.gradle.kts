import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.compose.compiler)
}

val repoDir = rootProject.layout.projectDirectory.dir("..")

/** Brisa's version: the one in the root `Cargo.toml`. */
val brisaVersion: String =
    providers.fileContents(repoDir.file("Cargo.toml")).asText.get()
        .lineSequence().first { it.startsWith("version = ") }
        .substringAfter('"').substringBefore('"')

/** The Kotlin part of the certificate check must match the crate. */
val verifierVersion: String =
    providers.fileContents(repoDir.file("Cargo.lock")).asText.get()
        .lines().dropWhile { it != "name = \"rustls-platform-verifier-android\"" }
        .first { it.startsWith("version = ") }
        .substringAfter('"').substringBefore('"')

android {
    // Only the package of the code here, not the app's id.
    namespace = "brisa.app"
    // Compose asks for at least 37.1.
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    buildToolsVersion = "36.0.0"
    // r28 or newer: 16 KB pages.
    ndkVersion = "29.0.14206865"

    defaultConfig {
        // The probe app (stage 17a): its own id, so the real app never
        // meets it.
        applicationId = "io.github.jli_software.brisa"
        applicationIdSuffix = ".probe"
        minSdk = 28
        targetSdk = 36
        versionName = brisaVersion
        // 0.23.1 → 2301
        versionCode = brisaVersion.substringBefore('-').split('.').map(String::toInt)
            .let { (major, minor, patch) -> major * 10_000 + minor * 100 + patch }
        ndk { abiFilters += "arm64-v8a" }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // No release key yet: only to measure and to try R8.
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures { compose = true }
}

/** Builds `brisa-ffi` for Android and writes its Kotlin side. */
abstract class BuildRust : DefaultTask() {
    @get:Inject abstract val exec: ExecOperations
    @get:Internal abstract val repo: DirectoryProperty
    @get:Internal abstract val ndk: DirectoryProperty
    @get:Input abstract val minSdk: Property<Int>
    @get:OutputDirectory abstract val libs: DirectoryProperty
    @get:OutputDirectory abstract val kotlin: DirectoryProperty

    init {
        // Cargo knows best what has changed.
        outputs.upToDateWhen { false }
    }

    @TaskAction
    fun build() {
        cargo(
            "ndk", "--target", "arm64-v8a", "--platform", minSdk.get().toString(),
            "--output-dir", libs.get().asFile.path,
            "build", "--locked", "--profile", "android", "-p", "brisa-ffi",
        )
        // From the library itself, before Gradle strips its symbols.
        cargo(
            "run", "--locked", "--quiet", "-p", "brisa-ffi", "--features", "bindgen",
            "--bin", "uniffi-bindgen", "--", "generate",
            libs.file("arm64-v8a/libbrisa_ffi.so").get().asFile.path,
            "--language", "kotlin", "--no-format", "--out-dir", kotlin.get().asFile.path,
        )
    }

    private fun cargo(vararg args: String) {
        exec.exec {
            workingDir(repo)
            environment("ANDROID_NDK_HOME", ndk.get().asFile.path)
            commandLine("cargo", *args)
        }
    }
}

androidComponents {
    onVariants { variant ->
        val name = variant.name.replaceFirstChar(Char::uppercase)
        val rust = tasks.register<BuildRust>("buildRust$name") {
            repo = repoDir
            ndk = sdkComponents.ndkDirectory
            minSdk = variant.minSdk.apiLevel
        }
        variant.sources.jniLibs!!.addGeneratedSourceDirectory(rust, BuildRust::libs)
        variant.sources.kotlin!!.addGeneratedSourceDirectory(rust, BuildRust::kotlin)
    }
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.material3)
    implementation(libs.activity.compose)
    implementation(libs.coroutines.android)
    implementation(libs.jna) { artifact { type = "aar" } }
    implementation("${libs.rustls.platform.verifier.get().module}:$verifierVersion")
}
