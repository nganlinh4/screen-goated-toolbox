import groovy.json.JsonOutput
import groovy.json.JsonSlurper

// What the DJ fetches: its page, which is the same archive as on Windows, and its music engine.
// Only the full version has the DJ, so only the full version gets these contracts.
val useStaging = providers.environmentVariable("SGT_COMPONENT_DELIVERY_CHANNEL").orNull == "staging"
val stagedRoot = providers.environmentVariable("SGT_STAGING_DELIVERY_ROOT").orNull
    ?.takeIf { useStaging && it.isNotBlank() }?.let(::File)

fun contract(name: String): File {
    val relative = "component-delivery/$name"
    return stagedRoot?.resolve(relative)?.takeIf { it.isFile }
        ?: rootProject.projectDir.parentFile.resolve(relative)
}

tasks.register("generateDjDeliveryAssets") {
    val windowsPages = contract("windows/web-assets-v1.json")
    val liveMusic = contract("android-live-music-v1.json")
    val stagingAllowed = useStaging
    val output = layout.buildDirectory.dir("generated/djDeliveryAssets")
    inputs.files(windowsPages, liveMusic)
    inputs.property("stagingAllowed", stagingAllowed)
    outputs.dir(output)
    doLast {
        val components = (JsonSlurper().parse(windowsPages) as Map<*, *>)
            .let { it["windows"] as Map<*, *> }["components"] as List<*>
        val page = components.map { it as Map<*, *> }.single { it["id"] == "prompt-dj-web" }
        // With its old id on phones, the clean-up of old versions also finds the page of older apps.
        val pageContract = mapOf("schemaVersion" to 1, "promptDj" to page + ("id" to "android-prompt-dj-web"))
        val assets = mapOf(
            "prompt-dj-web-v1.json" to JsonOutput.toJson(pageContract),
            "android-live-music-v1.json" to liveMusic.readText(),
        )
        val folder = output.get().asFile.resolve("dj").apply { mkdirs() }
        for ((name, json) in assets) {
            require(stagingAllowed || "sgt-runtime-staging" !in json) { "Staging URL in the contract $name" }
            folder.resolve(name).writeText(json)
        }
    }
}
