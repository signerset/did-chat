plugins {
    kotlin("jvm")
    application
}
application { mainClass.set("ConsumerKt") }
dependencies {
    implementation(project(":"))
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.10.2")
}
kotlin { jvmToolchain(21) }
