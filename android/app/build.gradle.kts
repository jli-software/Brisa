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

/** The icons the app uses, by their Phosphor names. */
val phosphor = listOf(
    "house", "house-fill", "siren", "siren-fill", "palette", "magnifying-glass",
    "coffee", "robot", "shield-check", "windows-logo", "cpu", "code", "flask", "newspaper", "hash",
    "robot-fill", "shield-check-fill", "windows-logo-fill", "cpu-fill", "code-fill", "flask-fill", "newspaper-fill",
    "hash-fill",
    "star-fill", "gear-six", "check", "x", "caret-left", "caret-right", "link", "arrow-square-out",
    "arrow-left", "brain", "plus", "trash", "file-arrow-up", "rss", "folder", "arrows-clockwise",
)

android {
    // Only the package of the code here, not the app's id.
    namespace = "brisa.app"
    // Compose asks for at least 37.1.
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    buildToolsVersion = "36.0.0"
    // r28 or newer: 16 KB pages.
    ndkVersion = "29.0.14206865"

    defaultConfig {
        // For good: another id would be another app, without the data.
        applicationId = "io.github.jli_software.brisa"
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
            // To try the minified app, never to hand out. The real key never
            // gets near Gradle: CI signs the finished APK anew (build.yml,
            // job `release`; scripts/make-android-signing-key.sh).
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

/**
 * What the desktop app has already: the Phosphor icons as drawables
 * (`house` → `ph_house`, `house-fill` → `ph_house_fill`) and the font.
 */
@CacheableTask
abstract class SharedAssets : DefaultTask() {
    @get:InputDirectory @get:PathSensitive(PathSensitivity.RELATIVE) abstract val icons: DirectoryProperty
    @get:InputFile @get:PathSensitive(PathSensitivity.NONE) abstract val font: RegularFileProperty
    @get:Input abstract val names: ListProperty<String>
    @get:OutputDirectory abstract val res: DirectoryProperty

    @TaskAction
    fun write() {
        val out = res.get().asFile
        out.deleteRecursively()
        val drawable = out.resolve("drawable").apply { mkdirs() }
        for (name in names.get()) {
            val fill = name.endsWith("-fill")
            val svg = icons.file("${if (fill) "fill" else "regular"}/${name.removeSuffix("-fill")}.svg")
                .get().asFile.readText()
            val paths = Regex("<path d=\"([^\"]+)\"/>").findAll(svg).map { it.groupValues[1] }.toList()
            // Any other shape would be missing from the drawable.
            check(paths.isNotEmpty() && Regex("<(?!/|svg|path)").find(svg) == null) { "$name: not only paths" }
            drawable.resolve("ph_${name.replace('-', '_')}.xml").writeText(
                paths.joinToString(
                    "",
                    """<vector xmlns:android="http://schemas.android.com/apk/res/android" """ +
                        """android:width="24dp" android:height="24dp" """ +
                        """android:viewportWidth="256" android:viewportHeight="256">""",
                    "</vector>",
                ) { """<path android:fillColor="#000" android:pathData="$it"/>""" },
            )
        }
        font.get().asFile.copyTo(out.resolve("font/inter.ttf"))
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
        val shared = tasks.register<SharedAssets>("sharedAssets$name") {
            icons = repoDir.dir("app/assets/icons/ph")
            font = repoDir.file("app/assets/fonts/InterVariable.ttf")
            names = phosphor
        }
        variant.sources.res!!.addGeneratedSourceDirectory(shared, SharedAssets::res)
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
