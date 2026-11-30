pluginManagement {
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        mavenCentral()
        gradlePluginPortal()
    }
}

// No toolchain resolver plugin: the build never downloads a Java runtime by
// itself (see gradle.properties). JDK 21 must already be installed.

// Only the two public repositories, and Google's only for its own groups.
// Every artifact is also checked against gradle/verification-metadata.xml
// once it exists (see README.md).
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        mavenCentral()
    }
}

rootProject.name = "WiFi Screen Streaming"
include(":app")
 