// Host-selected UI and help contracts share a channel and one generated asset root.
val channel = providers.environmentVariable("SGT_COMPONENT_DELIVERY_CHANNEL").orNull
require(channel in listOf(null, "", "production", "staging")) {
    "Unsupported SGT_COMPONENT_DELIVERY_CHANNEL: $channel"
}
val useStaging = channel == "staging"
if (useStaging) {
    tasks.configureEach {
        if (name.contains("Release")) {
            doFirst { error("Android release tasks cannot use staging component delivery") }
        }
    }
}

tasks.register<Sync>("generateHostDeliveryAssets") {
    val repo = rootProject.projectDir.parentFile
    val stagedRoot = providers.environmentVariable("SGT_STAGING_DELIVERY_ROOT").orNull
        ?.takeIf { useStaging && it.isNotBlank() }?.let(::File)
    inputs.property("useStaging", useStaging)
    val destinations = mapOf(
        "help-index-v1.json" to "help-assistant/delivery.json",
        "fonts-v1.json" to "ui-assets/fonts-v1.json",
        "result-assets-v1.json" to "ui-assets/result-assets-v1.json",
        "android-web-assets-v1.json" to "ui-assets/android-web-assets-v1.json",
    )
    destinations.forEach { (name, destination) ->
        val relative = "component-delivery/$name"
        val selected = stagedRoot?.resolve(relative)?.takeIf { it.isFile } ?: repo.resolve(relative)
        inputs.file(selected)
        from(selected) {
            into(destination.substringBefore('/'))
            rename { destination.substringAfter('/') }
        }
    }
    if (!useStaging) {
        eachFile {
            require("sgt-runtime-staging" !in file.readText()) {
                "Staging URL in production host contract: ${file.name}"
            }
        }
    }
    into(layout.buildDirectory.dir("generated/hostDeliveryAssets"))
}
