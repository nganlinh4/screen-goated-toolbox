pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
        maven("https://jitpack.io") {
            content {
                includeGroupByRegex("com\\.github\\.MuntashirAkon(\\..*)?")
            }
        }
    }
}

rootProject.name = "sgt-mobile"

include(":androidApp")
include(":baselineprofile")
include(":shared")
include(":feature_creation_runtime")
