import java.security.MessageDigest
import java.util.Properties
import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

/** The ABIs of the protocol library (see the end of this file): "-PwfssAbis=arm64-v8a" builds one. */
val wfssAbis: List<String> = ((findProperty("wfssAbis") as String?) ?: "arm64-v8a,x86_64")
    .split(',').map { it.trim() }.filter { it.isNotEmpty() }

android {
    namespace = "com.cuscus.wifiscreenstreaming"
    compileSdk {
        version = release(37)
    }

    defaultConfig {
        applicationId = "com.cuscus.wifiscreenstreaming"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "1.0"

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

        // The protocol library (native/wfss-host) is built for these ABIs only:
        // 64-bit ARM and 64-bit x86 (the emulator). See wfssAbis above.
        ndk {
            abiFilters += wfssAbis
        }
    }

    buildTypes {
        release {
            optimization {
                enable = false
            }
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
    buildFeatures {
        compose = true
    }
    packaging {
        jniLibs {
            // The library is already stripped by cargo (profile.release).
            keepDebugSymbols += "**/libwfss_host.so"
        }
    }
}

dependencies {
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.material.icons.extended)
    implementation(libs.androidx.graphics.shapes)
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.graphics)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.splashscreen)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.camera.camera2)
    implementation(libs.androidx.camera.lifecycle)
    implementation(libs.androidx.camera.view)
    implementation(libs.zxing.core)
    testImplementation(libs.junit)
    androidTestImplementation(platform(libs.androidx.compose.bom))
    androidTestImplementation(libs.androidx.compose.ui.test.junit4)
    androidTestImplementation(libs.androidx.espresso.core)
    androidTestImplementation(libs.androidx.junit)
    debugImplementation(libs.androidx.compose.ui.test.manifest)
    debugImplementation(libs.androidx.compose.ui.tooling)
}
/*
 * The protocol: WFSS and WFSS-control on WFAS v3, from the bundle in
 * ../wfss (specification and reference implementation, used unmodified,
 * checked byte for byte against ../wfss.sha256), driven by the Rust
 * library in ../native/wfss-host, built here with cargo and the NDK for
 * each ABI in wfssAbis and packaged as libwfss_host.so.
 *
 * Needs: Rust 1.97 or later with the Android targets
 *   rustup target add aarch64-linux-android x86_64-linux-android
 * and the NDK of the Android SDK. "-Pcargo=/path/to/cargo" picks another
 * cargo. 32-bit ABIs (armeabi-v7a, x86) are accepted by the task but have
 * not been tried with WFAS v3: they are not built by default.
 */

val bundleDir: File = rootDir.resolve("wfss")
val bundleManifest: File = rootDir.resolve("wfss.sha256")
val hostCrate: File = rootDir.resolve("native/wfss-host")

/** Fails unless ../wfss is exactly the published bundle. */
abstract class CheckWfssBundle : DefaultTask() {
    @get:InputFile
    abstract val manifest: RegularFileProperty

    @get:InputDirectory
    abstract val bundle: DirectoryProperty

    @get:Input
    abstract val prefix: Property<String>

    @TaskAction
    fun check() {
        val root = bundle.get().asFile
        val expected = manifest.get().asFile.readLines().filter { it.isNotBlank() }.associate {
            it.substring(64).trimStart(' ', '*') to it.substring(0, 64)
        }
        val present = root.walkTopDown().filter { it.isFile }
            .map { prefix.get() + "/" + it.relativeTo(root).invariantSeparatorsPath }.toSet()
        val missing = expected.keys - present
        val extra = present - expected.keys
        if (missing.isNotEmpty() || extra.isNotEmpty()) {
            throw GradleException("wfss/ is not the published bundle: missing $missing, extra $extra")
        }
        for ((name, hash) in expected) {
            val f = File(root, name.removePrefix(prefix.get() + "/"))
            val md = MessageDigest.getInstance("SHA-256")
            f.inputStream().use { input ->
                val buf = ByteArray(65536)
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    md.update(buf, 0, n)
                }
            }
            val got = md.digest().joinToString("") { b: Byte -> "%02x".format(b) }
            if (got != hash) throw GradleException("wfss/ was changed: $name")
        }
    }
}

/** Builds native/wfss-host with cargo and the clang of the NDK, one ABI after the other. */
abstract class CargoNdk @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:Input
    abstract val abis: ListProperty<String>

    @get:Input
    abstract val minSdk: Property<Int>

    /** -Pcargo, or empty: then $CARGO, the PATH, $CARGO_HOME/bin, ~/.cargo/bin. */
    @get:Input
    abstract val cargo: Property<String>

    /** -PwfssNdk, or empty: then ANDROID_NDK_HOME, ANDROID_NDK_ROOT, the newest <sdk>/ndk/<version>, <sdk>/ndk-bundle. */
    @get:Input
    abstract val ndkPath: Property<String>

    /** The Android SDK (sdk.dir of local.properties, or ANDROID_HOME / ANDROID_SDK_ROOT); empty when not known. */
    @get:Input
    abstract val sdkPath: Property<String>

    @get:InputDirectory
    abstract val crate: DirectoryProperty

    @get:InputDirectory
    abstract val bundle: DirectoryProperty

    @get:Internal
    abstract val target: DirectoryProperty

    @get:OutputDirectory
    abstract val outDir: DirectoryProperty

    /**
     * The NDK, found when the task runs (not when Gradle is configured): a
     * missing NDK stops only this task, with a message that says what to do.
     */
    private fun findNdk(): File {
        val candidates = ArrayList<File>()
        ndkPath.get().takeIf { it.isNotBlank() }?.let { candidates += File(it) }
        listOf("ANDROID_NDK_HOME", "ANDROID_NDK_ROOT").mapNotNull { System.getenv(it) }
            .filter { it.isNotBlank() }.forEach { candidates += File(it) }
        val sdk = sdkPath.get().takeIf { it.isNotBlank() }?.let { File(it) }
        if (sdk != null) {
            val versions = File(sdk, "ndk").listFiles()?.filter { it.isDirectory } ?: emptyList()
            // The newest version first: "28.2.13676358" before "27.0.12077973".
            val newest = Comparator<File> { a, b ->
                val x = a.name.split('.').map { it.toIntOrNull() ?: 0 }
                val y = b.name.split('.').map { it.toIntOrNull() ?: 0 }
                var order = 0
                for (i in 0 until maxOf(x.size, y.size)) {
                    order = y.getOrElse(i) { 0 }.compareTo(x.getOrElse(i) { 0 })
                    if (order != 0) break
                }
                order
            }
            versions.sortedWith(newest).forEach { candidates += it }
            candidates += File(sdk, "ndk-bundle")
        }
        return candidates.firstOrNull { File(it, "toolchains/llvm/prebuilt").isDirectory }
            ?: throw GradleException(
                "The Android NDK is not installed, and the protocol library (native/wfss-host) needs its clang.\n" +
                    "Install it from Android Studio (Settings > Languages & Frameworks > Android SDK > SDK Tools > NDK (Side by side)),\n" +
                    "or with: sdkmanager --install \"ndk;28.2.13676358\"\n" +
                    "or point to one with -PwfssNdk=/path/to/ndk or ANDROID_NDK_HOME. Looked in: " +
                    candidates.joinToString { it.path }.ifEmpty { "(no SDK directory known)" }
            )
    }

    /**
     * cargo, found when the task runs. A Gradle daemon started by Android
     * Studio from the desktop does not read the shell profile that puts
     * ~/.cargo/bin on the PATH, so that place is looked at too.
     */
    private fun findCargo(): File {
        val windows = System.getProperty("os.name").lowercase().contains("windows")
        val name = if (windows) "cargo.exe" else "cargo"
        val candidates = ArrayList<File>()
        cargo.get().takeIf { it.isNotBlank() }?.let { candidates += File(it) }
        System.getenv("CARGO")?.takeIf { it.isNotBlank() }?.let { candidates += File(it) }
        (System.getenv("PATH") ?: "").split(File.pathSeparatorChar).filter { it.isNotBlank() }
            .forEach { candidates += File(it, name) }
        System.getenv("CARGO_HOME")?.takeIf { it.isNotBlank() }?.let { candidates += File(it, "bin/$name") }
        candidates += File(System.getProperty("user.home"), ".cargo/bin/$name")
        return candidates.firstOrNull { it.isFile && it.canExecute() }
            ?: throw GradleException(
                "cargo was not found, and the protocol library (native/wfss-host) is built with it.\n" +
                    "Install Rust 1.97 or later with rustup (https://rustup.rs), then:\n" +
                    "  rustup target add aarch64-linux-android x86_64-linux-android\n" +
                    "or point to it with -Pcargo=/path/to/cargo. Looked in: " + candidates.joinToString { it.path }
            )
    }

    /**
     * The C compiler for wfas3-sys: the clang of the NDK with one definition
     * more. Bionic, the C library of Android, has no explicit_bzero, which
     * Lib_Memzero0.c of HACL* calls on every __linux__ system unless
     * LINUX_NO_EXPLICIT_BZERO is defined; with it, HACL* erases with its own
     * loop of volatile writes. The bundle stays unmodified: only this option
     * is added, by a small wrapper (DEVIATIONS.md).
     */
    private fun bionicCc(clang: String, triple: String, windows: Boolean): String {
        val dir = File(target.get().asFile, "wfss-cc").also { it.mkdirs() }
        return if (windows) {
            val f = File(dir, "$triple-cc.cmd")
            f.writeText("@echo off\r\ncall \"$clang\" -DLINUX_NO_EXPLICIT_BZERO %*\r\n")
            f.absolutePath
        } else {
            val f = File(dir, "$triple-cc")
            f.writeText("#!/bin/sh\nexec '" + clang.replace("'", "'\\''") + "' -DLINUX_NO_EXPLICIT_BZERO \"\$@\"\n")
            f.setExecutable(true, true)
            f.absolutePath
        }
    }

    @TaskAction
    fun build() {
        val ndkRoot = findNdk()
        val cargoExe = findCargo()
        val os = System.getProperty("os.name").lowercase()
        val host = when {
            os.contains("windows") -> "windows-x86_64"
            os.contains("mac") -> "darwin-x86_64"
            else -> "linux-x86_64"
        }
        val bin = File(ndkRoot, "toolchains/llvm/prebuilt/$host/bin")
        if (!bin.isDirectory) throw GradleException("no NDK toolchain at $bin: install the NDK from the SDK manager")
        val suffix = if (os.contains("windows")) ".cmd" else ""
        val exe = if (os.contains("windows")) ".exe" else ""
        val out = outDir.get().asFile
        out.deleteRecursively()
        for (abi in abis.get()) {
            val (triple, clangTriple) = when (abi) {
                "arm64-v8a" -> "aarch64-linux-android" to "aarch64-linux-android"
                "x86_64" -> "x86_64-linux-android" to "x86_64-linux-android"
                "armeabi-v7a" -> "armv7-linux-androideabi" to "armv7a-linux-androideabi"
                "x86" -> "i686-linux-android" to "i686-linux-android"
                else -> throw GradleException("unknown ABI $abi")
            }
            val clang = File(bin, "$clangTriple${minSdk.get()}-clang$suffix").absolutePath
            val ar = File(bin, "llvm-ar$exe").absolutePath
            val cc = bionicCc(clang, triple, os.contains("windows"))
            val key = triple.uppercase().replace('-', '_')
            exec.exec {
                workingDir = crate.get().asFile
                environment("CARGO_TARGET_DIR", target.get().asFile.absolutePath)
                // rustc and the rustup proxies live next to cargo.
                environment("PATH", cargoExe.parentFile.absolutePath + File.pathSeparator + (System.getenv("PATH") ?: ""))
                environment("CARGO_TARGET_${key}_LINKER", clang)
                // The build script of wfas3-sys compiles WFAS v3 with these.
                environment("TARGET_CC", cc)
                environment("TARGET_AR", ar)
                // 16 KB pages (Android 15 and later), and a library that names itself.
                environment(
                    "CARGO_TARGET_${key}_RUSTFLAGS",
                    "-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-soname,libwfss_host.so"
                )
                commandLine(cargoExe.absolutePath, "build", "--release", "--locked", "--target", triple)
            }
            val so = File(target.get().asFile, "$triple/release/libwfss_host.so")
            if (!so.isFile) throw GradleException("cargo made no $so")
            val dir = File(out, abi).also { it.mkdirs() }
            so.copyTo(File(dir, "libwfss_host.so"), overwrite = true)
        }
    }
}

/**
 * The Android SDK as a plain path, read at configuration without asking the
 * Android plugin for the NDK (that provider fails, and breaks the
 * configuration cache, when no NDK is installed).
 */
fun sdkDirectory(): String {
    val local = rootDir.resolve("local.properties")
    if (local.isFile) {
        val p = Properties()
        local.inputStream().use { p.load(it) }
        p.getProperty("sdk.dir")?.takeIf { it.isNotBlank() }?.let { return it }
    }
    return listOf("ANDROID_HOME", "ANDROID_SDK_ROOT").mapNotNull { System.getenv(it) }.firstOrNull { it.isNotBlank() } ?: ""
}

val checkWfssBundle by tasks.registering(CheckWfssBundle::class) {
    group = "verification"
    description = "Check that the WFSS bundle in ../wfss is exactly the published one (../wfss.sha256)"
    manifest.set(bundleManifest)
    bundle.set(bundleDir)
    prefix.set("wfss")
}

val buildWfssHost by tasks.registering(CargoNdk::class) {
    group = "build"
    description = "Build native/wfss-host (the protocol) with cargo and the NDK"
    dependsOn(checkWfssBundle)
    abis.set(wfssAbis)
    minSdk.set(26)
    cargo.set((findProperty("cargo") as String?) ?: "")
    ndkPath.set((findProperty("wfssNdk") as String?) ?: "")
    sdkPath.set(sdkDirectory())
    crate.set(hostCrate)
    bundle.set(bundleDir.resolve("crates"))
    target.set(layout.buildDirectory.dir("wfss-host"))
    outDir.set(layout.buildDirectory.dir("wfss-jni"))
}

// The library is packaged with every variant, as a generated directory of native libraries.
androidComponents {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(buildWfssHost, CargoNdk::outDir)
    }
}

tasks.named("check") {
    dependsOn(checkWfssBundle)
}
