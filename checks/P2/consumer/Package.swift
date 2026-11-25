// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "Consumer",
    platforms: [.macOS(.v13)],
    dependencies: [.package(name: "DidChat", path: "../../..")],
    targets: [.executableTarget(name: "Consumer", dependencies: [.product(name: "DidChat", package: "DidChat")])]
)
