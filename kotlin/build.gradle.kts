plugins { kotlin("jvm") version "2.2.21" }
group = "org.didchat"
version = "0.1.0"
kotlin { jvmToolchain(21) }
val generated = providers.gradleProperty("generatedDir").orElse("../.local/native/generated")
sourceSets.main {
    kotlin.srcDir(generated)
    resources.srcDir("../.local/native/kotlin-resources")
}
dependencies {
    implementation("net.java.dev.jna:jna:5.17.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.10.2")
}
