plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.android.test) apply false
    alias(libs.plugins.androidx.baselineprofile) apply false
    alias(libs.plugins.android.dynamic.feature) apply false
    alias(libs.plugins.android.kotlin.multiplatform.library) apply false
    alias(libs.plugins.compose.compiler) apply false
    alias(libs.plugins.kotlin.multiplatform) apply false
    alias(libs.plugins.kotlin.serialization) apply false
}

// Both JUnit's TemporaryFolder and NIO use java.io.tmpdir. Native children
// instead inherit the OS variables. Keep both in the same test sandbox.
subprojects {
    tasks.withType<Test>().configureEach {
        val temp = providers.environmentVariable("TEMP")
            .orElse(providers.environmentVariable("TMPDIR"))
            .orElse(providers.systemProperty("java.io.tmpdir"))
            .get().let(::File)
        val scoped = generateSequence(temp) { it.parentFile }
            .any { it.name == "unit-tests" && it.parentFile?.name == "screen-goated-toolbox" }
        val scratch = if (scoped) temp.resolve("android") else
            temp.resolve("screen-goated-toolbox/unit-tests/android")
        systemProperty("java.io.tmpdir", scratch.absolutePath)
        for (variable in listOf("TEMP", "TMP", "TMPDIR")) environment(variable, scratch.absolutePath)
        doFirst { check(scratch.isDirectory || scratch.mkdirs() || scratch.isDirectory) }
    }
}
