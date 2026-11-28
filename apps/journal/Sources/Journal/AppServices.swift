import Foundation
import JournalCore

/// The one composition root. Today it wires in-memory fakes seeded with synthetic pages; swap the
/// store, readers and detector here for `SQLiteStore`, the real readers and Vision.
struct AppServices: Sendable {
    var store: any PageStore
    var mainReader: any Reader
    var secondReader: any Reader
    var detector: any WordBoxDetector
    /// Folder that `PageRecord.imageFile` is relative to.
    var library: URL
    var notebooks: [String]
    /// Account rows for Settings › Readers. Real status comes from the reader adapters.
    var accounts: [ReaderAccount]
    /// Photos to push through Import on launch (`-JournalDemo import`).
    var demoImports: [URL] = []

    enum Demo: String { case sample, empty, error, slow, `import` }

    struct LoadError: LocalizedError {
        var errorDescription: String? { "The library could not be opened." }
    }

    /// `-JournalDemo empty|error|slow|import` picks a state to look at; the default is the sample library.
    static func make() async throws -> AppServices {
        let demo = Demo(rawValue: UserDefaults.standard.string(forKey: "JournalDemo") ?? "") ?? .sample
        switch demo {
        case .error: throw LoadError()
        case .slow: try await Task.sleep(for: .seconds(4))
        default: break
        }
        let library = FileManager.default.temporaryDirectory.appendingPathComponent("JournalSample", isDirectory: true)
        try FileManager.default.createDirectory(at: library.appendingPathComponent("pages"), withIntermediateDirectories: true)

        let store = InMemoryPageStore()
        var boxes: [String: [WordBox]] = [:]
        var imports: [URL] = []
        if demo != .empty {
            boxes = try await Sample.seed(store, library: library)
            if demo == .import {
                for (i, page) in Sample.importPages.enumerated() {
                    let url = library.appendingPathComponent("incoming-\(i + 1).png")
                    boxes["incoming-\(i + 1).png"] = try PlaceholderPage.render(page.truth, to: url, seed: 50 + i)
                    imports.append(url)
                }
            }
        }
        let texts = Sample.readerTexts
        return AppServices(
            store: store,
            mainReader: FakeReader(name: "Claude", delay: .seconds(1.5), failures: 0) { name in texts.first { name.hasSuffix($0.key) }?.value.main ?? Sample.genericMain },
            // The second reader starts offline for one read so Import shows the offline state and Retry.
            secondReader: FakeReader(name: "Gemma", delay: .seconds(2.5), failures: demo == .import ? 1 : 0) { name in texts.first { name.hasSuffix($0.key) }?.value.second ?? Sample.genericSecond },
            detector: FakeDetector(boxes: boxes),
            library: library,
            notebooks: ["Notebook 1"],
            accounts: [
                ReaderAccount(name: "Claude", status: .notSignedIn, auth: .subscriptionOrKey),
                ReaderAccount(name: "Codex", status: .signedIn, auth: .cli),
                ReaderAccount(name: "Ollama", status: .running, auth: .local),
                ReaderAccount(name: "OpenRouter", status: .noKey, auth: .key),
            ],
            demoImports: imports
        )
    }
}

/// One provider row in Settings › Readers.
struct ReaderAccount: Identifiable, Hashable, Sendable {
    enum Status: String, Sendable { case signedIn = "Signed in", notSignedIn = "Not signed in", waiting = "Waiting for browser", running = "Running", noKey = "No key", offline = "Offline" }
    enum Auth: Sendable { case subscriptionOrKey, cli, key, local }
    var name: String
    var status: Status
    var auth: Auth
    var id: String { name }
}

/// A reader that answers from canned synthetic text, optionally offline for its first reads.
actor FakeReader: Reader {
    nonisolated let name: String
    private let delay: Duration
    private var failures: Int
    private let text: @Sendable (String) -> String

    init(name: String, delay: Duration, failures: Int, text: @escaping @Sendable (String) -> String) {
        self.name = name
        self.delay = delay
        self.failures = failures
        self.text = text
    }

    func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
        try await Task.sleep(for: delay)
        if failures > 0 {
            failures -= 1
            throw ReaderError.unavailable("\(name) is offline")
        }
        return text(image.lastPathComponent)
    }
}

/// Word boxes recorded when the placeholder pages were drawn, keyed by file name.
struct FakeDetector: WordBoxDetector {
    var boxes: [String: [WordBox]]
    func detect(image: URL) async throws -> [WordBox] { boxes.first { image.lastPathComponent.hasSuffix($0.key) }?.value ?? [] }
}
