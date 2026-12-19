// swift-tools-version: 6.0
import PackageDescription
import Foundation

let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let repoRoot = packageDir.deletingLastPathComponent().path
let ffiInclude = "\(repoRoot)/crates/engine-ffi/include"
let rustReleaseLib = "\(repoRoot)/target/release"

let package = Package(
    name: "NoiceCancellerMac",
    platforms: [
        .macOS(.v15),
    ],
    products: [
        .executable(name: "NoiceCancellerApp", targets: ["NoiceCancellerApp"]),
    ],
    targets: [
        .executableTarget(
            name: "NoiceCancellerApp",
            path: "Sources/NoiceCancellerApp",
            exclude: ["Info.plist", "NoiceCancellerApp.entitlements"],
            swiftSettings: [
                .unsafeFlags([
                    "-I\(ffiInclude)",
                    "-Xcc", "-I\(ffiInclude)",
                    "-Xcc", "-fmodule-map-file=\(ffiInclude)/module.modulemap",
                ]),
            ],
            linkerSettings: [
                .unsafeFlags([
                    "-L\(rustReleaseLib)",
                    "-lnoice_engine",
                ]),
                .linkedFramework("CoreAudio"),
                .linkedFramework("AudioToolbox"),
                .linkedFramework("IOKit"),
                .linkedFramework("Carbon"),
                .linkedFramework("AppKit"),
                .linkedFramework("SwiftUI"),
                .linkedFramework("AppIntents"),
                .linkedFramework("WidgetKit"),
                .linkedFramework("ServiceManagement"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("AVFoundation"),
                .linkedLibrary("c++"),
                .linkedLibrary("iconv"),
            ]
        ),
    ]
)
