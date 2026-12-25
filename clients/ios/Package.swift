// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "PledRC",
    platforms: [
        .iOS(.v17),
    ],
    products: [
        .library(
            name: "PledRC",
            targets: ["PledRC"]
        ),
    ],
    targets: [
        // Static XCFramework assembled by scripts/build-xcframework.sh.
        .binaryTarget(
            name: "PledRCFFI",
            path: "PledRCFFI.xcframework"
        ),
        .target(
            name: "PledRC",
            dependencies: ["PledRCFFI"],
            path: "PledRC",
            exclude: [
                "App/PledRCApp.swift",
                "Info.plist",
                "Generated/pled_harness_remote_ffiFFI.h",
                "Generated/pled_harness_remote_ffiFFI.modulemap",
            ],
            linkerSettings: [
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
                .linkedFramework("CryptoKit"),
                .linkedFramework("AVFoundation"),
                .linkedFramework("PhotosUI"),
                .linkedFramework("UserNotifications"),
                .linkedFramework("UniformTypeIdentifiers"),
            ]
        ),
        .testTarget(
            name: "PledRCTests",
            dependencies: ["PledRC"],
            path: "PledRCTests"
        ),
    ]
)
