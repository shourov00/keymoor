// swift-tools-version: 6.0
import PackageDescription

// How the app behaves, without any drawing. Compiles on Linux, where its tests run.
let package = Package(
    name: "AppLogic",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [.library(name: "AppLogic", targets: ["AppLogic"])],
    dependencies: [.package(path: "../CoreKit")],
    targets: [
        .target(name: "AppLogic", dependencies: ["CoreKit"]),
        .testTarget(name: "AppLogicTests", dependencies: ["AppLogic"]),
    ],
    swiftLanguageModes: [.v5]
)
