import Foundation

/// A reader account's state for Settings › Readers.
public enum ReaderStatus: Sendable, Hashable {
    /// CLI signed in, or an API key is in the Keychain.
    case signedIn
    case notSignedIn
    /// Not returned by a probe: the UI shows it while `ClaudeCLIReader.signIn()` runs.
    case waitingForBrowser
    /// Ollama answered; `version` is its server version.
    case running(version: String)
    case noKey
    case notInstalled
    /// Installed but not answering (Ollama stopped, CLI erroring).
    case offline(String)

    public var isReady: Bool {
        switch self {
        case .signedIn, .running: true
        default: false
        }
    }
}

/// A read that reached the reader but failed (bad reply, refusal). Not "offline": the page is not retried automatically.
public struct ReaderFailure: Error, Sendable, Equatable, LocalizedError {
    public let message: String
    public init(_ message: String) { self.message = message }
    public var errorDescription: String? { message }
}

/// Readers are interchangeable: the chosen main reader when it is available, otherwise the first available fallback,
/// then the chosen second reader (so a local model is used only when chosen). The second reader, when on, follows the
/// same order and is never the provider actually used as main.
public enum ReaderPick {
    /// nil when no reader is available.
    public static func choose<P: Equatable>(main: P, second: P?, fallbacks: [P],
                                            available: (P) -> Bool) -> (main: P, second: P?)? {
        guard let used = ([main] + fallbacks + [second].compactMap { $0 }).first(where: available) else { return nil }
        let other = second.flatMap { ([$0] + fallbacks + [main]).first { $0 != used && available($0) } }
        return (used, other)
    }
}
