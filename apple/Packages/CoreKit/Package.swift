// swift-tools-version: 6.0
import Foundation
import PackageDescription

// Swift side of the Rust core. `scripts/build-core.sh` writes `Generated` and the XCFramework.
#if os(Linux)
let library = Context.packageDirectory + "/../../../core/target/debug"
let core = Target.systemLibrary(name: "CoreFFI", path: "Generated/include")
let linking: [LinkerSetting] = [.unsafeFlags(["-L\(library)", "-lcore_ffi", "-Xlinker", "-rpath", "-Xlinker", library])]
#else
let core = Target.binaryTarget(name: "CoreFFI", path: "CoreFFI.xcframework")
let linking: [LinkerSetting] = [.linkedFramework("Security"), .linkedFramework("SystemConfiguration"), .linkedFramework("IOKit", .when(platforms: [.macOS]))]
#endif

let package = Package(
    name: "CoreKit",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [.library(name: "CoreKit", targets: ["CoreKit"])],
    targets: [
        core,
        .target(
            name: "CoreKit", dependencies: ["CoreFFI"], path: ".",
            exclude: ["Tests", "Generated/include"], sources: ["Sources/CoreKit", "Generated/swift"],
            linkerSettings: linking),
        .testTarget(name: "CoreKitTests", dependencies: ["CoreKit"]),
    ],
    swiftLanguageModes: [.v5]
)
