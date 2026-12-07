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
        versionName = "1.0.0"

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
    private fun bionicCc(clang: String, triple: String, windows: Boolean, prefixMap: String): String {
        val dir = File(target.get().asFile, "wfss-cc").also { it.mkdirs() }
        return if (windows) {
            val f = File(dir, "$triple-cc.cmd")
            f.writeText("@echo off\r\ncall \"$clang\" -DLINUX_NO_EXPLICIT_BZERO %*\r\n")
            f.absolutePath
        } else {
            val f = File(dir, "$triple-cc")
            // The folder of the sources is written as /src in what the compiler leaves in
            // the library (__FILE__, debug paths): the same APK from any folder.
            f.writeText("#!/bin/sh\nexec '" + clang.replace("'", "'\\''") + "' -DLINUX_NO_EXPLICIT_BZERO '-ffile-prefix-map=" +
                prefixMap.replace("'", "'\\''") + "=/src' \"\$@\"\n")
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
            // The repository: crate.get() is native/wfss-host.
            val repo = crate.get().asFile.parentFile.parentFile.canonicalPath
            val cargoHome = (System.getenv("CARGO_HOME")?.takeIf { it.isNotBlank() }?.let { File(it) }
                ?: File(System.getProperty("user.home"), ".cargo")).canonicalPath
            val cc = bionicCc(clang, triple, os.contains("windows"), repo)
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
                // The folders of the sources and of cargo are written as /src and /cargo
                // in the library: the same bytes from any folder and any user, which a
                // reproducible build needs (.github/izzyondroid/).
                environment(
                    "CARGO_TARGET_${key}_RUSTFLAGS",
                    "-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-soname,libwfss_host.so " +
                        "--remap-path-prefix=$repo=/src --remap-path-prefix=$cargoHome=/cargo"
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

// ---------------------------------------------------------------------------
// Licences. Every licence text copied from another project is pinned in
// scripts/licence-copies.lock (commit and SHA-256 of the text, line endings
// made LF); verifyLicenceCopies checks the copies on every build, and that
// every file of app/src/main/assets/licenses is listed in its README.txt and
// files.txt. scripts/check-licence-copies.py does the same and, with
// --online, reads each text upstream again (the release workflow runs it).

abstract class VerifyLicenceCopies : DefaultTask() {
    @get:InputFile
    abstract val lock: RegularFileProperty

    @get:InputDirectory
    abstract val folder: DirectoryProperty

    @get:Internal
    abstract val root: DirectoryProperty

    @TaskAction
    fun verify() {
        val base = folder.get().asFile
        val top = root.get().asFile
        fun lfSha(b: ByteArray): String {
            val t = String(b, Charsets.ISO_8859_1).replace("\r\n", "\n").replace("\r", "\n")
            return MessageDigest.getInstance("SHA-256").digest(t.toByteArray(Charsets.ISO_8859_1))
                .joinToString("") { x: Byte -> "%02x".format(x) }
        }
        val problems = mutableListOf<String>()
        val locked = mutableSetOf<String>()
        val pending = mutableListOf<String>()
        lock.get().asFile.readLines().map { it.trim() }.filter { it.isNotEmpty() && !it.startsWith("#") }.forEach { line ->
            val f = line.split(Regex("\\s+"))
            if (f.size != 6) {
                problems += "licence-copies.lock: a line needs 6 fields: $line"
                return@forEach
            }
            val rel = f[5].substringAfter("assets/licenses/")
            locked += rel
            if (f[2] == "-" || f[4] == "-") {
                pending += f[0]
                return@forEach
            }
            val copy = File(base, rel)
            if (!copy.isFile) problems += "${f[0]}: licenses/$rel is missing"
            else if (lfSha(copy.readBytes()) != f[4]) problems += "${f[0]}: licenses/$rel is not the upstream ${f[3]} the lock pins"
        }
        val own = mapOf(
            "wifi-screen-streaming/LICENSE.txt" to "LICENSE.md",
            "WFSS-MIT.txt" to "wfss/LICENSE",
            "WFSS-THIRD-PARTY.txt" to "wfss/THIRD_PARTY_NOTICES.md"
        )
        for ((rel, original) in own) {
            val a = File(base, rel)
            val b = File(top, original)
            if (!a.isFile || !b.isFile || lfSha(a.readBytes()) != lfSha(b.readBytes())) problems += "licenses/$rel is not $original"
        }
        val written = setOf("README.txt", "files.txt", "wifi-screen-streaming/NOTICE.txt")
        val onDisk = base.walkTopDown().filter { it.isFile }.map { it.relativeTo(base).invariantSeparatorsPath }.toSet()
        val listed = File(base, "files.txt").readLines().map { it.trim() }.filter { it.isNotEmpty() && !it.startsWith("#") }.toSet()
        val readme = File(base, "README.txt").readText()
        (onDisk - listed).forEach { problems += "licenses/$it is not in licenses/files.txt" }
        (listed - onDisk).forEach { problems += "licenses/files.txt lists $it, which is not there" }
        onDisk.filter { it !in setOf("README.txt", "files.txt") && it !in readme }.forEach { problems += "licenses/$it is not named in licenses/README.txt" }
        onDisk.filter { it !in locked && it !in own && it !in written }.forEach { problems += "licenses/$it is neither pinned nor one of the app's own files" }
        if (pending.isNotEmpty()) {
            logger.warn("Licence texts not pinned yet (a release is refused until they are): $pending. " +
                "Run scripts/check-licence-copies.py --fetch NAME --commit COMMIT.")
        }
        if (problems.isNotEmpty()) throw GradleException("Licence texts:\n  " + problems.joinToString("\n  "))
    }
}

val verifyLicenceCopies by tasks.registering(VerifyLicenceCopies::class) {
    group = "verification"
    description = "Check the licence texts of the app against scripts/licence-copies.lock, README.txt and files.txt"
    lock.set(rootProject.file("scripts/licence-copies.lock"))
    folder.set(file("src/main/assets/licenses"))
    root.set(rootProject.layout.projectDirectory)
}


// The licence inventory: every library of the release APK (releaseRuntimeClasspath,
// with its exact version), with the licence texts in app/src/main/assets/licenses
// that cover it, in licence-inventory.lock (root of the repository). A release
// build with a library the inventory does not cover is refused.
// -PwriteLicenceInventory=true adds what is missing (licences guessed from the
// group, UNKNOWN where no rule fits): read it, fix every UNKNOWN, commit it.
abstract class LicenceInventory : DefaultTask() {
    @get:Internal
    abstract val inventory: RegularFileProperty

    @get:Internal
    abstract val licences: DirectoryProperty

    @get:Input
    abstract val write: Property<Boolean>

    @get:Internal
    abstract val modules: ListProperty<String>

    @TaskAction
    fun run() {
        val guesses = listOf(
            Regex("^org\\.jetbrains\\.kotlinx:kotlinx-coroutines") to "kotlinx-coroutines/LICENSE.txt",
            Regex("^(org\\.jetbrains\\.kotlinx|com\\.google\\.auto\\.value)[.:]") to "Apache-2.0.txt",
            Regex("^org\\.jetbrains\\.kotlin:") to "kotlin/LICENSE.txt,kotlin/NOTICE.txt",
            Regex("^(androidx|com\\.google\\.guava|org\\.jspecify|org\\.jetbrains:annotations)[.:]") to "Apache-2.0.txt",
            Regex("^com\\.google\\.zxing:") to "zxing/LICENSE.txt",
        )
        val lockFile = inventory.get().asFile
        val known = linkedMapOf<String, String>()
        if (lockFile.isFile) {
            lockFile.readLines().map { it.trim() }.filter { it.isNotEmpty() && !it.startsWith("#") }.forEach {
                val parts = it.split(Regex("\\s+"), limit = 2)
                known[parts[0]] = parts.getOrElse(1) { "UNKNOWN" }
            }
        }
        val current = modules.get()
        if (write.get()) {
            for (id in current) if (id !in known) known[id] = guesses.firstOrNull { it.first.containsMatchIn(id) }?.second ?: "UNKNOWN"
            lockFile.writeText(
                "# The licence inventory of the APK (app/build.gradle.kts, checkLicenceInventory):\n" +
                    "# each library of releaseRuntimeClasspath, with the texts in\n" +
                    "# app/src/main/assets/licenses that cover it. Made with -PwriteLicenceInventory=true,\n" +
                    "# read and corrected by hand: no line may say UNKNOWN.\n" +
                    known.entries.sortedBy { it.key }.joinToString("") { "${it.key} ${it.value}\n" }
            )
            logger.lifecycle("Wrote ${lockFile.name}: read it, fix every UNKNOWN, then commit it.")
            return
        }
        if (!lockFile.isFile) {
            throw GradleException("licence-inventory.lock is missing: make it with -PwriteLicenceInventory=true, read it and commit it")
        }
        val problems = mutableListOf<String>()
        val base = licences.get().asFile
        for (id in current) {
            val lic = known[id]
            when {
                lic == null -> problems += "$id is not in licence-inventory.lock"
                lic == "UNKNOWN" -> problems += "$id has no licence in licence-inventory.lock"
                else -> lic.split(',').map { it.trim() }.filter { !File(base, it).isFile }
                    .forEach { problems += "$id: licenses/$it is missing" }
            }
        }
        if (problems.isNotEmpty()) throw GradleException("Licence inventory:\n  " + problems.joinToString("\n  "))
        logger.lifecycle("Licence inventory: ${current.size} libraries, each covered.")
    }
}

val checkLicenceInventory by tasks.registering(LicenceInventory::class) {
    group = "verification"
    description = "Check every library of the release APK against licence-inventory.lock (-PwriteLicenceInventory=true to add)"
    inventory.set(rootProject.file("licence-inventory.lock"))
    licences.set(file("src/main/assets/licenses"))
    write.set((findProperty("writeLicenceInventory") as String?)?.toBoolean() == true)
    outputs.upToDateWhen { false }
    modules.set(provider {
        configurations.getByName("releaseRuntimeClasspath").incoming.resolutionResult.allComponents
            .filter { it.id is org.gradle.api.artifacts.component.ModuleComponentIdentifier }
            .mapNotNull { it.moduleVersion }
            .map { "${it.group}:${it.name}:${it.version}" }
            .distinct().sorted()
    })
}

tasks.matching { it.name == "preBuild" }.configureEach { dependsOn(verifyLicenceCopies) }
tasks.matching { it.name == "preReleaseBuild" }.configureEach { dependsOn(checkLicenceInventory) }
