// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SrzMenuBar",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "SrzAppCore", targets: ["SrzAppCore"]),
        .executable(name: "srz-app", targets: ["SrzMenuBar"]),
    ],
    targets: [
        .target(name: "SrzAppCore"),
        .executableTarget(
            name: "SrzMenuBar",
            dependencies: ["SrzAppCore"],
            linkerSettings: [.linkedFramework("Carbon")]
        ),
        .testTarget(
            name: "SrzAppCoreTests",
            dependencies: ["SrzAppCore"]
        ),
    ]
)
