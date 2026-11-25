// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "DidChat",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [.library(name: "DidChat", targets: ["DidChat"])],
    targets: [
        .binaryTarget(name: "DidChatFFI", path: ".local/native/DidChatFFI.xcframework"),
        .target(name: "DidChat", dependencies: ["DidChatFFI"], path: ".local/native/swift",
                linkerSettings: [
                    .linkedFramework("Security"), .linkedFramework("SystemConfiguration"),
                    .linkedFramework("CoreFoundation"), .linkedLibrary("c++"), .linkedLibrary("resolv")
                ])
    ]
)
