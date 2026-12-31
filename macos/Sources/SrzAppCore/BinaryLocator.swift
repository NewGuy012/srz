import Foundation

public enum BinaryLocator {
    public enum Source: String, Sendable, Equatable {
        case customOverride
        case appBundle
        case systemFallback

        public var displayName: String {
            switch self {
            case .customOverride: "Custom"
            case .appBundle: "Bundled"
            case .systemFallback: "System"
            }
        }
    }

    public struct Resolution: Sendable, Equatable {
        public let url: URL
        public let source: Source

        public init(url: URL, source: Source) {
            self.url = url
            self.source = source
        }
    }

    static func isUsableExecutable(
        at path: String,
        fileManager: FileManager = .default
    ) -> Bool {
        var isDir: ObjCBool = false
        guard fileManager.fileExists(atPath: path, isDirectory: &isDir), !isDir.boolValue else {
            return false
        }
        return fileManager.isExecutableFile(atPath: path)
    }

    public static func resolve(
        customPath: String? = nil,
        bundleURL: URL? = Bundle.main.bundleURL,
        homeDirectory: String = NSHomeDirectory(),
        environmentPATH: String? = ProcessInfo.processInfo.environment["PATH"],
        isExecutable: ((String) -> Bool)? = nil
    ) -> Resolution? {
        let checkExecutable = isExecutable ?? { isUsableExecutable(at: $0) }
        if let raw = customPath?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty {
            let expanded = InputClassifier.expandTilde(raw)
            // Require absolute path to prevent CWD binary planting.
            if expanded.hasPrefix("/"), checkExecutable(expanded) {
                return Resolution(url: URL(fileURLWithPath: expanded), source: .customOverride)
            }
            return nil
        }

        if let bundleURL {
            let bundled = bundleURL
                .appendingPathComponent("Contents/Helpers/srz")
                .path
            if checkExecutable(bundled) {
                return Resolution(url: URL(fileURLWithPath: bundled), source: .appBundle)
            }
        }

        var fallbacks = [
            "\(homeDirectory)/.cargo/bin/srz",
            "\(homeDirectory)/.local/bin/srz",
            "/opt/homebrew/bin/srz",
            "/usr/local/bin/srz",
        ]
        if let envPATH = environmentPATH {
            for dir in envPATH.split(separator: ":") where dir.hasPrefix("/") {
                let candidate = "\(dir)/srz"
                if !fallbacks.contains(candidate) {
                    fallbacks.append(candidate)
                }
            }
        }

        for candidate in fallbacks where checkExecutable(candidate) {
            return Resolution(url: URL(fileURLWithPath: candidate), source: .systemFallback)
        }
        return nil
    }
}
