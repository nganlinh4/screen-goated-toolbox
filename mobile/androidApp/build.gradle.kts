import groovy.json.JsonSlurper
import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.provider.Property
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.InputFile
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.process.ExecOperations

abstract class BuildControlCoreNativeLibsTask : DefaultTask() {
    @get:Inject abstract val execOperations: ExecOperations
    @get:InputFile @get:PathSensitive(PathSensitivity.RELATIVE) abstract val cargoManifest: RegularFileProperty
    @get:InputFile @get:PathSensitive(PathSensitivity.RELATIVE) abstract val cargoLock: RegularFileProperty
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE) abstract val rustSources: ConfigurableFileCollection
    @get:Input abstract val targetAbi: Property<String>
    @get:Input abstract val ndkDirPath: Property<String>
    @get:Input abstract val cargoTargetDirPath: Property<String>
    @get:OutputDirectory abstract val outputDir: DirectoryProperty

    @TaskAction
    fun build() {
        val abi = targetAbi.get()
        val triple = when (abi) {
            "arm64-v8a" -> "aarch64-linux-android"
            "x86_64" -> "x86_64-linux-android"
            else -> error("Unsupported control core native ABI: $abi")
        }
        val osName = System.getProperty("os.name").lowercase()
        val prebuiltHost = if (osName.contains("win")) "windows-x86_64" else if (osName.contains("mac")) "darwin-x86_64" else "linux-x86_64"
        val ndkBin = File(ndkDirPath.get()).resolve("toolchains/llvm/prebuilt/$prebuiltHost/bin")
        val clang = ndkBin.resolve("${triple}29-clang${if (osName.contains("win")) ".cmd" else ""}")
        val llvmAr = ndkBin.resolve("llvm-ar${if (osName.contains("win")) ".exe" else ""}")
        require(clang.isFile && llvmAr.isFile) { "Missing NDK toolchain binaries under ${ndkBin.absolutePath}" }
        val targetDir = File(cargoTargetDirPath.get()).apply { mkdirs() }
        val upper = triple.uppercase().replace('-', '_')
        val lower = triple.replace('-', '_')
        execOperations.exec {
            commandLine("cargo", "build", "--release", "--locked", "--features", "jni", "--target", triple, "--manifest-path", cargoManifest.get().asFile.absolutePath)
            environment("CARGO_TARGET_DIR", targetDir.absolutePath)
            environment("CARGO_TARGET_${upper}_LINKER", clang.absolutePath)
            environment("CC_$lower", clang.absolutePath)
            environment("AR_$lower", llvmAr.absolutePath)
            environment(
                "CARGO_TARGET_${upper}_RUSTFLAGS",
                "-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,--gc-sections -C link-arg=-Wl,--icf=safe",
            )
        }
        val builtLib = targetDir.resolve("$triple/release/libsgt_control_core.so")
        require(builtLib.isFile) { "Expected Rust control core library missing: ${builtLib.absolutePath}" }
        builtLib.copyTo(outputDir.get().asFile.resolve(abi).apply { mkdirs() }.resolve("libsgt_control_core.so"), overwrite = true)
    }
}

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.androidx.baselineprofile)
    alias(libs.plugins.compose.compiler)
    alias(libs.plugins.kotlin.serialization)
}

baselineProfile {
    dexLayoutOptimization = true
    automaticGenerationDuringBuild = false
    mergeIntoMain = true
}

fun extractCargoPackageVersion(cargoToml: File): String {
    var inPackageSection = false
    for (rawLine in cargoToml.readLines()) {
        val line = rawLine.trim()
        if (line.startsWith("[") && line.endsWith("]")) {
            inPackageSection = line == "[package]"
        } else if (inPackageSection && line.startsWith("version")) {
            val match = Regex("""version\s*=\s*"([^"]+)"""").find(line)
            if (match != null) {
                return match.groupValues[1]
            }
        }
    }
    error("Missing [package].version in ${cargoToml.absolutePath}")
}

val canonicalAppVersion = extractCargoPackageVersion(rootProject.projectDir.parentFile.resolve("Cargo.toml"))
val catalogSources = rootProject.layout.projectDirectory.file("../component-delivery/update-catalog-v1.sources.json")
val compiledCatalogSequence = (JsonSlurper().parseText(
    providers.fileContents(catalogSources).asText.get()
) as Map<*, *>)["sequence"] as Number
val imageToSvgContractFile = rootProject.projectDir.parentFile
    .resolve("parity-fixtures/image-to-svg/state-contract.json")
val imageToSvgContract = JsonSlurper().parse(imageToSvgContractFile) as Map<*, *>
val imageToSvgReleaseEnabled =
    ((imageToSvgContract["releaseAvailability"] as Map<*, *>)["enabled"] as Boolean)

/** Convert semver string to an integer versionCode: "4.9.0" → 40900, "4.10.1" → 41001. */
fun semverToVersionCode(version: String): Int {
    val parts = version.split(".").map { it.toIntOrNull() ?: 0 }
    val major = parts.getOrElse(0) { 0 }
    val minor = parts.getOrElse(1) { 0 }
    val patch = parts.getOrElse(2) { 0 }
    return major * 10000 + minor * 100 + patch
}

val canonicalVersionCode = semverToVersionCode(canonicalAppVersion)
val creationAcceptanceNativeAbi = providers.gradleProperty("creationAcceptanceNativeAbi")
    .orNull
    ?.also { require(it in setOf("arm64-v8a", "x86_64")) }
    ?: "arm64-v8a"

// Release signing credentials never live in tracked source. Supply them through the
// SGT_RELEASE_STORE_PASSWORD / SGT_RELEASE_KEY_PASSWORD environment variables or the
// sgt.release.storePassword / sgt.release.keyPassword Gradle properties (~/.gradle/gradle.properties).
class ReleaseSigning(val keystore: File, val storePassword: String?, val keyPassword: String?) {
    val ready: Boolean
        get() = keystore.isFile && !storePassword.isNullOrEmpty() && !keyPassword.isNullOrEmpty()
}

fun releaseSecret(property: String, variable: String): String? =
    providers.gradleProperty(property).orElse(providers.environmentVariable(variable)).orNull

val releaseSigning = ReleaseSigning(
    keystore = rootProject.projectDir.resolve("release.keystore"),
    storePassword = releaseSecret("sgt.release.storePassword", "SGT_RELEASE_STORE_PASSWORD"),
    keyPassword = releaseSecret("sgt.release.keyPassword", "SGT_RELEASE_KEY_PASSWORD"),
)

// Without credentials AGP silently emits an unsigned artifact; fail the signed packaging instead.
if (!releaseSigning.ready) {
    val releasePackaging = Regex("^(package|sign)(Full|Play)Release(Bundle)?$")
    tasks.matching { releasePackaging.matches(it.name) }.configureEach {
        doFirst {
            error(
                "Release signing needs mobile/release.keystore and SGT_RELEASE_STORE_PASSWORD plus " +
                    "SGT_RELEASE_KEY_PASSWORD (or sgt.release.storePassword / sgt.release.keyPassword).",
            )
        }
    }
}

val generatedPresetOverlayAssets = layout.buildDirectory.dir("generated/presetOverlayAssets")
val generatedPresetModelCatalogSources = layout.buildDirectory.dir("generated/presetModelCatalog")
val generatedPhoneControlContract = layout.buildDirectory.dir("generated/phoneControlContract")
val generatedComponentUpdateTrustAssets =
    layout.buildDirectory.dir("generated/componentUpdateTrustAssets")
val generatedModelFeedTrustAssets =
    layout.buildDirectory.dir("generated/modelFeedTrustAssets")
val generatedFullCreationRuntimeDeliveryAssets =
    layout.buildDirectory.dir("generated/fullCreationRuntimeDeliveryAssets")
val generatedFullDownloaderRuntimeDeliveryAssets =
    layout.buildDirectory.dir("generated/fullDownloaderRuntimeDeliveryAssets")
val generatedFullDownloaderLauncherJniLibs =
    layout.buildDirectory.dir("generated/fullDownloaderLauncherJniLibs")
extra["generatedFullDownloaderLauncherJniLibs"] = generatedFullDownloaderLauncherJniLibs
val generatedControlCoreJniLibs =
    layout.buildDirectory.dir("generated/controlCoreJniLibs")
val controlCoreCargoTargetDir =
    layout.buildDirectory.dir("rust-target")
apply(from = file("gradle/host-delivery.gradle.kts"))
val generateHostDeliveryAssets = tasks.named<Sync>("generateHostDeliveryAssets")
apply(from = file("gradle/dj-delivery.gradle.kts"))
val generateDjDeliveryAssets = tasks.named("generateDjDeliveryAssets")

val generatePresetOverlayAssets = tasks.register<Exec>("generatePresetOverlayAssets") {
    val repoRoot = rootProject.projectDir.parentFile
    val generator = rootProject.projectDir.resolve("scripts/generate_preset_overlay_assets.py")
    val fitSource = repoRoot.resolve("src/overlay/result/markdown_view/fit.rs")
    val fitScriptSources = listOf(
        repoRoot.resolve("src/overlay/result/markdown_view/streaming/fit_impl/fit_font_script_part1.js"),
        repoRoot.resolve("src/overlay/result/markdown_view/streaming/fit_impl/fit_font_script_part2.js"),
    )
    val cssSource = repoRoot.resolve("src/overlay/result/markdown_view/css.rs")
    val buttonCanvasCssSource = repoRoot.resolve(
        "src/overlay/result/scene_compositor/control_surface/css.rs",
    )
    val buttonCanvasJsSource = repoRoot.resolve(
        "src/overlay/result/scene_compositor/control_surface/runtime.rs",
    )
    val buttonCanvasThemeSource = repoRoot.resolve(
        "src/overlay/result/scene_compositor/control_surface/theme.rs",
    )
    val gridJsSource = repoRoot.resolve("src/overlay/html_components/grid_js.rs")
    val recordingUiSource = repoRoot.resolve("src/overlay/recording/ui.rs")
    val selectionBadgeSource = repoRoot.resolve("src/overlay/text_selection/html.rs")
    val textInputSources = repoRoot.resolve("src/overlay/text_input")
    val iconsSource = repoRoot.resolve("src/overlay/html_components/icons.rs")
    inputs.file(fitSource)
    inputs.files(fitScriptSources)
    inputs.file(cssSource)
    inputs.file(buttonCanvasCssSource)
    inputs.file(buttonCanvasJsSource)
    inputs.file(buttonCanvasThemeSource)
    inputs.file(gridJsSource)
    inputs.dir(repoRoot.resolve("src/overlay/result/scene_compositor/vendor"))
    inputs.file(repoRoot.resolve("src/overlay/result/scene_compositor/dom_patch_runtime.js"))
    inputs.dir(recordingUiSource.parentFile)
    inputs.file(selectionBadgeSource)
    inputs.files(listOf("styles.rs", "activation.rs", "editor_text.rs").map { textInputSources.resolve(it) })
    inputs.files(fileTree(repoRoot.resolve("src/gui/locale")) { include("**/preset_editor.rs", "**/overlay.rs") })
    inputs.file(rootProject.projectDir.resolve("scripts/preset_overlay_text_input.py"))
    inputs.file(iconsSource)
    inputs.dir(repoRoot.resolve("ui-shared/material-symbols"))
    inputs.file(generator)
    inputs.dir(projectDir.resolve("src/main/preset_overlay_static"))
    outputs.dir(generatedPresetOverlayAssets)
    commandLine(
        "py", "-3", "-B", generator.absolutePath,
        "--fit-source", fitSource.absolutePath,
        "--css-source", cssSource.absolutePath,
        "--button-css-source", buttonCanvasCssSource.absolutePath,
        "--button-js-source", buttonCanvasJsSource.absolutePath,
        "--button-theme-source", buttonCanvasThemeSource.absolutePath,
        "--grid-source", gridJsSource.absolutePath,
        "--recording-source", recordingUiSource.absolutePath,
        "--selection-source", selectionBadgeSource.absolutePath,
        "--text-input-source", textInputSources.resolve("styles.rs").absolutePath,
        "--icons-source", iconsSource.absolutePath,
        "--static-assets", projectDir.resolve("src/main/preset_overlay_static").absolutePath,
        "--output", generatedPresetOverlayAssets.get().asFile.absolutePath,
    )
}

val generatePresetModelCatalog = tasks.register<Exec>("generatePresetModelCatalog") {
    val repoRoot = rootProject.projectDir.parentFile
    val manifestSource = repoRoot.resolve("catalog/model_catalog.json")
    val generator = repoRoot.resolve("scripts/generate_android_preset_model_catalog.py")
    inputs.file(manifestSource)
    inputs.file(generator)
    inputs.files(
        listOf("model_catalog_validation.py", "model_catalog_realtime.py", "preset_catalog.py")
            .map { repoRoot.resolve("scripts/$it") },
    )
    val outputFile = generatedPresetModelCatalogSources.get()
        .asFile
        .resolve("dev/screengoated/toolbox/mobile/preset/GeneratedPresetModelCatalogData.kt")
    outputs.file(outputFile)
    inputs.file(repoRoot.resolve("catalog/whisper-languages.json"))
    outputs.file(outputFile.resolveSibling("GeneratedSpeechLanguages.kt"))
    commandLine(
        "py",
        "-3",
        generator.absolutePath,
        "--manifest-source",
        manifestSource.absolutePath,
        "--preset-output",
        outputFile.absolutePath,
    )
}

val generateModelFeedTrustAssets = tasks.register<Sync>("generateModelFeedTrustAssets") {
    val publicKey = rootProject.projectDir.parentFile
        .resolve("monitoring/monitoring-p256-public-key.hex")
    inputs.file(publicKey)
    from(publicKey) {
        into("model-feed")
        rename { "public-key.hex" }
    }
    into(generatedModelFeedTrustAssets)
}

val generatePhoneControlContract = tasks.register<Exec>("generatePhoneControlContract") {
    val repoRoot = rootProject.projectDir.parentFile
    val catalogSource = repoRoot.resolve("parity-fixtures/phone-control/tool-catalog.json")
    val promptSource = repoRoot.resolve("parity-fixtures/phone-control/prompt-core.txt")
    val authoritySource = repoRoot.resolve("parity-fixtures/phone-control/authority-matrix.json")
    val orbContractSource = repoRoot.resolve("parity-fixtures/phone-control/orb-contract.json")
    val orbSource = repoRoot.resolve("src/overlay/computer_control/orb/orb.html")
    val generator = repoRoot.resolve("scripts/generate_android_phone_control_contract.py")
    inputs.files(
        catalogSource,
        promptSource,
        authoritySource,
        orbContractSource,
        orbSource,
        generator,
    )
    val outputRoot = generatedPhoneControlContract.get().asFile
    outputs.dir(outputRoot)
    commandLine(
        "py", "-3", generator.absolutePath,
        "--catalog-source", catalogSource.absolutePath,
        "--prompt-source", promptSource.absolutePath, "--prompt-output", outputRoot.resolve("assets/phone_control/prompt_core.txt").absolutePath,
        "--authority-source", authoritySource.absolutePath, "--authority-output", outputRoot.resolve("assets/phone_control/authority-matrix.json").absolutePath,
        "--orb-contract-source", orbContractSource.absolutePath, "--orb-contract-output", outputRoot.resolve("assets/phone_control/orb-contract.json").absolutePath,
        "--orb-source", orbSource.absolutePath, "--orb-output", outputRoot.resolve("assets/phone_control/orb.html").absolutePath,
        "--kotlin-output", outputRoot.resolve("kotlin/dev/screengoated/toolbox/mobile/phonecontrol/GeneratedPhoneControlContract.kt").absolutePath,
        "--asset-output", outputRoot.resolve("assets/phone_control/catalog.json").absolutePath,
    )
}
android {
    namespace = "dev.screengoated.toolbox.mobile"
    dynamicFeatures += setOf(":feature_creation_runtime")
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    ndkVersion = "30.0.16248370"
    externalNativeBuild {
        cmake {
            path = file("native/file_namespace/CMakeLists.txt")
            version = "4.4.5"
        }
    }
    // Build Tools 36 and later escape Windows paths in generated AIDL comments; older output can
    // contain path fragments that javac interprets as malformed Unicode escapes.
    buildToolsVersion = "37.0.0"

    defaultConfig {
        applicationId = "dev.screengoated.toolbox.mobile"
        minSdk = 29
        targetSdk = 36
        // versionCode follows Cargo.toml semver, but can be bumped for store
        // re-uploads at the same version via -PversionCodeOverride=<int>.
        versionCode = (project.findProperty("versionCodeOverride") as String?)?.toIntOrNull()
            ?: canonicalVersionCode
        versionName = canonicalAppVersion
        buildConfigField("String", "CANONICAL_APP_VERSION", "\"$canonicalAppVersion\"")
        buildConfigField("long", "CATALOG_SEQUENCE", "${compiledCatalogSequence.toLong()}L")
        buildConfigField("String", "PARITY_PROFILE", "\"windows-live-translate-v2\"")
        // Overlay (float-over-other-apps) shipped on every distribution, including Play.
        buildConfigField("boolean", "OVERLAY_SUPPORTED", "true")
        buildConfigField(
            "boolean",
            "IMAGE_TO_SVG_RELEASE_ENABLED",
            imageToSvgReleaseEnabled.toString(),
        )

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        vectorDrawables.useSupportLibrary = true

        ndk {
            abiFilters += creationAcceptanceNativeAbi
        }

    }

    flavorDimensions += "distribution"
    productFlavors {
        create("full") {
            dimension = "distribution"
            versionNameSuffix = "-full"
            buildConfigField("boolean", "DOWNLOADER_SUPPORTED", "true")
        }
        create("play") {
            dimension = "distribution"
            versionNameSuffix = "-play"
            // yt-dlp only stays usable by updating itself from the network, which Play's
            // Device and Network Abuse policy forbids, so the downloader ships disabled
            // here. The card stays visible and explains itself when tapped.
            buildConfigField("boolean", "DOWNLOADER_SUPPORTED", "false")
        }
    }

    signingConfigs {
        create("release") {
            if (releaseSigning.ready) {
                storeFile = releaseSigning.keystore
                storePassword = releaseSigning.storePassword
                keyAlias = "sgt-release"
                keyPassword = releaseSigning.keyPassword
            }
        }
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            signingConfig = signingConfigs.getByName("release")
        }
        // Benchmark builds use the debug key, so they need their own ID to
        // install beside the released app instead of replacing it.
        create("benchmarkRelease") {
            // Without this the benchmark measures code that was never shrunk.
            initWith(getByName("release"))
            applicationIdSuffix = ".benchmark"
            signingConfig = signingConfigs.getByName("debug")
        }
        create("nonMinifiedRelease") {
            applicationIdSuffix = ".benchmark"
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
        aidl = true
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
            // Only the multi-MB zip payloads are fetched at runtime. The tiny python/ffmpeg
            // wrapper binaries must stay in the APK: from Android 10 exec() is only allowed
            // out of the real nativeLibraryDir, never app-writable storage. They are staged
            // only for Full, so Play has no downloader launchers or dependency payload.
            excludes += "**/libpython.zip.so"
            excludes += "**/libffmpeg.zip.so"
            // The downloader's ffmpeg AAR carries libc++_shared.so; no APK packages it.
            excludes += "**/libc++_shared.so"
        }
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
            merges += "/META-INF/LICENSE.md"
            excludes += "DebugProbesKt.bin"
            excludes += "kotlin/*.kotlin_builtins"
            excludes += "kotlin/**/*.kotlin_builtins"
            excludes += "META-INF/*.version"
            excludes += "META-INF/androidx/**/LICENSE.txt"
            excludes += "/*.properties"
            // Orphaned Bouncy Castle resources retained through libadb's transitive
            // graph even though the corresponding providers are absent after R8.
            excludes += "/org/bouncycastle/pqc/crypto/picnic/lowmcL1.bin.properties"
            excludes += "/org/bouncycastle/pqc/crypto/picnic/lowmcL3.bin.properties"
            excludes += "/org/bouncycastle/pqc/crypto/picnic/lowmcL5.bin.properties"
            excludes += "/org/bouncycastle/x509/CertPathReviewerMessages.properties"
            excludes += "/org/bouncycastle/x509/CertPathReviewerMessages_de.properties"
        }
    }

    androidResources {
        // SGT only ships English, Korean, and Vietnamese UI translations; strip ~80 unused
        // AndroidX/material locale string tables from resources.arsc.
        localeFilters += listOf("en", "ko", "vi")
        // OkHttp 5 ships a 42 KiB compressed PublicSuffixDatabase.list asset only
        // used by HttpUrl.topPrivateDomain() and CookieJar; SGT uses neither.
        ignoreAssetsPattern = "!PublicSuffixDatabase.list:!.svn:!.git:!.ds_store:!*.scc:.*:!CVS:!thumbs.db:!picasa.ini:!*~"
    }

    sourceSets.named("main") {
        assets.directories.add(rootProject.projectDir.parentFile.resolve("ui-shared/live-translate").absolutePath)
        assets.directories.add(rootProject.projectDir.parentFile.resolve("parity-fixtures/tts-runtime").absolutePath)
        assets.directories.add(generatedPresetOverlayAssets.get().asFile.absolutePath)
        kotlin.directories.add(generatedPresetModelCatalogSources.get().asFile.absolutePath)
        assets.directories.add(generatedPhoneControlContract.get().dir("assets").asFile.absolutePath)
        kotlin.directories.add(generatedPhoneControlContract.get().dir("kotlin").asFile.absolutePath)
        assets.directories.add(generatedModelFeedTrustAssets.get().asFile.absolutePath)
        assets.directories.add(generateHostDeliveryAssets.get().destinationDir.absolutePath)
        jniLibs.directories.add(generatedControlCoreJniLibs.get().asFile.absolutePath)
    }
    sourceSets.named("full") {
        assets.directories.add(generatedFullCreationRuntimeDeliveryAssets.get().asFile.absolutePath)
        assets.directories.add(generatedFullDownloaderRuntimeDeliveryAssets.get().asFile.absolutePath)
        assets.directories.add(generatedComponentUpdateTrustAssets.get().asFile.absolutePath)
        assets.directories.add(generateDjDeliveryAssets.get().outputs.files.singleFile.absolutePath)
        jniLibs.directories.add(generatedFullDownloaderLauncherJniLibs.get().asFile.absolutePath)
    }
    sourceSets.maybeCreate("testFullDebug").kotlin.directories.add(file("src/testDebug/java").absolutePath)
    sourceSets.maybeCreate("testPlayDebug").kotlin.directories.add(file("src/testDebug/java").absolutePath)
}

kotlin {
    compilerOptions {
        // Best-effort calls ignore their runCatching result on purpose.
        freeCompilerArgs.add("-Xreturn-value-checker=disable")
    }
}

tasks.withType<Test>().configureEach {
    dependsOn(generatePresetOverlayAssets)
    inputs.dir(generatedPresetOverlayAssets).withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.dir(rootProject.projectDir.parentFile.resolve("parity-fixtures"))
        .withPathSensitivity(PathSensitivity.RELATIVE)
    if ("Play" !in name) dependsOn(generateDjDeliveryAssets)
}

tasks.matching {
    it.name != generatePresetOverlayAssets.name &&
        it.name != generateModelFeedTrustAssets.name &&
        it.name != generateHostDeliveryAssets.name &&
        it.name != generateDjDeliveryAssets.name &&
        it.name != "verifyCreationModelViewerAssets" &&
        it.name.contains("Assets", ignoreCase = false)
}.configureEach {
    dependsOn(generatePresetOverlayAssets)
    dependsOn(generateModelFeedTrustAssets)
    dependsOn(generateHostDeliveryAssets)
    if ("Play" !in name) dependsOn(generateDjDeliveryAssets)
}

tasks.matching {
    it.name != generatePresetModelCatalog.name &&
        (it.name.contains("Kotlin", ignoreCase = false) || it.name.contains("Java", ignoreCase = false))
}.configureEach {
    dependsOn(generatePresetModelCatalog)
}

tasks.matching {
    it.name != generatePhoneControlContract.name &&
        (it.name.contains("Kotlin") || it.name.contains("Java") ||
            it.name.contains("Assets") || it.name.contains("lint", ignoreCase = true))
}.configureEach {
    dependsOn(generatePhoneControlContract)
}

val buildControlCoreNativeLibs = tasks.register<BuildControlCoreNativeLibsTask>("buildControlCoreNativeLibs") {
    val crateRoot = rootProject.projectDir.parentFile.resolve("native/control_core")
    cargoManifest.set(crateRoot.resolve("Cargo.toml"))
    cargoLock.set(crateRoot.resolve("Cargo.lock"))
    rustSources.from(fileTree(crateRoot.resolve("src")))
    targetAbi.set(creationAcceptanceNativeAbi)
    ndkDirPath.set(androidComponents.sdkComponents.ndkDirectory.map { it.asFile.absolutePath })
    cargoTargetDirPath.set(controlCoreCargoTargetDir.map { it.asFile.absolutePath })
    outputDir.set(generatedControlCoreJniLibs)
}

tasks.matching {
    it.name.startsWith("merge") &&
        (it.name.endsWith("NativeLibs") || it.name.endsWith("JniLibFolders")) &&
        !it.name.contains("UnitTest") &&
        !it.name.contains("AndroidTest")
}.configureEach {
    dependsOn(buildControlCoreNativeLibs)
    if (name.startsWith("mergeFull")) {
        dependsOn("verifyFullDownloaderLaunchers")
    }
}

tasks.matching {
    it.name.contains("lint", ignoreCase = true)
}.configureEach {
    dependsOn(generatePresetOverlayAssets)
    dependsOn(generatePresetModelCatalog)
    dependsOn(generateModelFeedTrustAssets)
    dependsOn(generateHostDeliveryAssets)
    if ("Play" !in name) dependsOn(generateDjDeliveryAssets)
}

// Compress DEX for direct APK distribution. Leave Play splits and development installs alone.
androidComponents.onVariants(androidComponents.selector().withBuildType("release")) { variant ->
    if (variant.flavorName == "full") variant.packaging.dex.useLegacyPackaging.set(true)
}

dependencies {
    constraints {
        implementation(libs.androidx.fragment) {
            because("Play Services transitively pulls fragment 1.0.0 which trips InvalidFragmentVersionForActivityResult lint")
        }
    }
    implementation(project(":shared"))
    "baselineProfile"(project(":baselineprofile"))

    implementation(platform(libs.androidx.compose.bom))
    androidTestImplementation(platform(libs.androidx.compose.bom))

    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.compose.foundation)
    // material-icons-extended removed — replaced by Material Symbols vector drawables (res/drawable/ms_*.xml)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.graphics.shapes)
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.graphics)
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.core.splashscreen)
    implementation(libs.androidx.profileinstaller)
    implementation(libs.androidx.browser)
    implementation(libs.androidx.webkit)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.lifecycle.service)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.okhttp)
    implementation(libs.jsoup)
    implementation(libs.commonmark)
    implementation(libs.commonmark.ext.gfm.tables)
    implementation(libs.commonmark.ext.gfm.strikethrough)
    implementation(libs.commonmark.ext.task.list.items)
    implementation(libs.shizuku.api)
    implementation(libs.shizuku.provider)
    implementation(libs.libadb.android)
    // Google Play In-App Updates and Play Feature Delivery (Play flavor only).
    add("playImplementation", libs.play.app.update.ktx)
    add("playImplementation", libs.play.feature.delivery)
    add("playImplementation", libs.play.feature.delivery.ktx)
    androidTestImplementation(libs.play.feature.delivery)

    debugImplementation(libs.androidx.compose.ui.test.manifest)
    debugImplementation(libs.androidx.compose.ui.tooling)

    testImplementation(libs.junit4)
    testImplementation(libs.kotlinx.coroutines.test)
    // Real org.json for JVM unit tests (the android.jar stub throws "not mocked"),
    // so parity tests can exercise the org.json-based S2S setup-payload builder.
    testImplementation("org.json:json:20261213")
    androidTestImplementation(libs.androidx.compose.ui.test.junit4)
    androidTestImplementation(libs.androidx.espresso.core)
    androidTestImplementation(libs.androidx.junit)
    androidTestImplementation(libs.androidx.uiautomator)
}

extra["downloaderLauncherNdkPath"] = androidComponents.sdkComponents.ndkDirectory.map { it.asFile.absolutePath }
apply(from = file("gradle/runtime-delivery.gradle.kts"))
apply(from = file("gradle/play-compliance.gradle.kts"))
