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

/// By default a missing main reader waits, and an unavailable second reader is skipped. Only explicit opt-in
/// permits switching providers or promoting a second reader (the main reader receives more journal context).
/// Even then, a local reader can only fall back to another chosen local reader.
public enum ReaderPick {
    public static func choose<P: Equatable>(main: P, second: P?, fallbacks: [P], allowFallback: Bool = false,
                                            available: (P) -> Bool, isLocal: (P) -> Bool) -> (main: P, second: P?)? {
        func order(_ chosen: P, _ rest: [P]) -> [P] {
            guard allowFallback else { return [chosen] }
            return isLocal(chosen) ? ([chosen] + rest).filter(isLocal) : [chosen] + rest
        }
        // Choosing the same provider twice is not a reason to send a copy elsewhere.
        let second = second == main ? nil : second
        guard let used = order(main, fallbacks + [second].compactMap { $0 }).first(where: available) else { return nil }
        let other = second.flatMap { order($0, fallbacks + [main]).first { $0 != used && available($0) } }
        return (used, other)
    }
}
