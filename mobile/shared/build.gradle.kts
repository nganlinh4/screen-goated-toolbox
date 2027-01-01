import org.gradle.api.tasks.Exec
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.android.kotlin.multiplatform.library)
    alias(libs.plugins.kotlin.multiplatform)
    alias(libs.plugins.kotlin.serialization)
}

val generatedLiveModelCatalogSources = layout.buildDirectory.dir("generated/liveModelCatalog")
val generatedPresetDefaultModelsSources = layout.buildDirectory.dir("generated/presetDefaultModels")

// The generator imports these; a change to either must regenerate the catalog.
val catalogGeneratorModules =
    listOf("model_catalog_validation.py", "model_catalog_realtime.py", "preset_catalog.py")
    .map { rootProject.projectDir.parentFile.resolve("scripts/$it") }

val generateLiveModelCatalog = tasks.register<Exec>("generateLiveModelCatalog") {
    val repoRoot = rootProject.projectDir.parentFile
    val manifestSource = repoRoot.resolve("catalog/model_catalog.json")
    val generator = repoRoot.resolve("scripts/generate_android_preset_model_catalog.py")
    inputs.file(manifestSource)
    inputs.file(generator)
    inputs.files(catalogGeneratorModules)
    val outputFile = generatedLiveModelCatalogSources.get()
        .asFile
        .resolve("dev/screengoated/toolbox/mobile/shared/live/GeneratedLiveModelCatalog.kt")
    outputs.file(outputFile)
    commandLine(
        "py",
        "-3",
        generator.absolutePath,
        "--manifest-source",
        manifestSource.absolutePath,
        "--live-output",
        outputFile.absolutePath,
    )
}

val generatePresetDefaultModels = tasks.register<Exec>("generatePresetDefaultModels") {
    val repoRoot = rootProject.projectDir.parentFile
    val manifestSource = repoRoot.resolve("catalog/model_catalog.json")
    val generator = repoRoot.resolve("scripts/generate_android_preset_model_catalog.py")
    inputs.file(manifestSource)
    inputs.file(generator)
    inputs.file(repoRoot.resolve("catalog/presets.json"))
    inputs.files(catalogGeneratorModules)
    val outputFile = generatedPresetDefaultModelsSources.get()
        .asFile
        .resolve("dev/screengoated/toolbox/mobile/shared/preset/GeneratedPresetDefaultModels.kt")
    outputs.file(outputFile)
    outputs.file(outputFile.resolveSibling("GeneratedDefaultPresets.kt"))
    commandLine(
        "py",
        "-3",
        generator.absolutePath,
        "--manifest-source",
        manifestSource.absolutePath,
        "--preset-defaults-output",
        outputFile.absolutePath,
    )
}

kotlin {
    android {
        namespace = "dev.screengoated.toolbox.mobile.shared"
        compileSdk {
            version = release(37) { minorApiLevel = 2 }
        }
        minSdk = 29
        compilerOptions {
            jvmTarget.set(JvmTarget.JVM_17)
        }
        withHostTest {}
    }

    listOf(
        iosX64(),
        iosArm64(),
        iosSimulatorArm64(),
    ).forEach { iosTarget ->
        iosTarget.binaries.framework {
            baseName = "SgtMobileShared"
            isStatic = true
        }
    }

    jvmToolchain(17)

    sourceSets {
        named("commonMain") {
            kotlin.srcDir(generatedLiveModelCatalogSources)
            kotlin.srcDir(generatedPresetDefaultModelsSources)
            dependencies {
                implementation(libs.kotlinx.coroutines.core)
                implementation(libs.kotlinx.serialization.json)
            }
        }
        named("commonTest") {
            dependencies {
                implementation(kotlin("test"))
                implementation(libs.kotlinx.coroutines.test)
            }
        }
        named("androidHostTest") {
            dependencies {
                implementation(kotlin("test"))
                implementation(libs.junit4)
                implementation(libs.kotlinx.serialization.json)
            }
        }
    }
}

tasks.matching {
    it.name.contains("Kotlin", ignoreCase = false)
}.configureEach {
    dependsOn(generateLiveModelCatalog)
    dependsOn(generatePresetDefaultModels)
}
