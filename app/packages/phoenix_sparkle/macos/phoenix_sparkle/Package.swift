// swift-tools-version: 5.9
// Sparkle 2 for Phoenix Player's in-app updates on macOS (ADR 0032).

import PackageDescription

let package = Package(
    name: "phoenix_sparkle",
    platforms: [
        .macOS("12.0")
    ],
    products: [
        .library(name: "phoenix-sparkle", targets: ["phoenix_sparkle"])
    ],
    dependencies: [
        .package(name: "FlutterFramework", path: "../FlutterFramework"),
        // 2.9: markdown release notes in the appcast (tools/update-manifest.sh).
        .package(url: "https://github.com/sparkle-project/Sparkle", from: "2.9.0"),
    ],
    targets: [
        .target(
            name: "phoenix_sparkle",
            dependencies: [
                .product(name: "FlutterFramework", package: "FlutterFramework"),
                .product(name: "Sparkle", package: "Sparkle"),
            ]
        )
    ]
)
