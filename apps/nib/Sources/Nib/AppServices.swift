import Foundation
import NibCore

/// The one composition root: the SQLite library, the word-box locator and the readers chosen in Settings.
/// Debug builds can swap in the in-memory sample library with `-NibDemo`.
struct AppServices: Sendable {
    var store: any PageStore
    var location: LibraryLocation
    /// The word-box locator for the current settings; nil when Settings › Readers › Word boxes is Off.
    var locator: @Sendable () -> (any BoxLocator)?
    /// The readers for the current settings and the providers available now; nil when none is. Called for every
    /// page, so a settings change applies to the next read.
    var readers: @Sendable (_ available: (Provider) -> Bool) -> Readers?
    /// Only the live composition may probe account CLIs, Ollama or the Keychain.
    var usesLiveAccounts = false
    /// Photos to push through Import on launch: `-NibImport <file or folder>`, or the demo's own.
    var launchImports: [URL] = []
    /// Delete launch imports once copied (the demo's generated photos).
    var launchImportsAreTemporary = false
    /// Import › Prepare › Prepare with AI: the main reader's model takes rounds after the tools. Read when a page is
    /// prepared, so a change applies to the next page.
    var prepareWithAI: @Sendable () -> Bool = { UserDefaults.standard.object(forKey: AppModel.prepareWithAIKey) as? Bool ?? true }

    var images: ImageLibrary { ImageLibrary(location: location) }

    /// `-NibLibrary <folder>` opens that folder instead of `~/Library/Application Support/Nib`.
    static func make() async throws -> AppServices {
        #if DEBUG
        if let demo = Demo.requested { return try await demo.services() }
        #endif
        var location = LibraryLocation.default
        if let path = UserDefaults.standard.string(forKey: "NibLibrary") {
            // Created and standardized up front: ImageLibrary's folder guard compares standardized paths,
            // and standardizing drops /private only from paths that exist.
            let folder = URL(filePath: (path as NSString).expandingTildeInPath, directoryHint: .isDirectory)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            location = LibraryLocation(folder: folder.standardizedFileURL)
        } else if let id = Bundle.main.bundleIdentifier {
            try JournalRename.moveLibrary(in: .applicationSupportDirectory)
            JournalRename.copySettings(into: id)
        }
        let imports = UserDefaults.standard.string(forKey: "NibImport").map { [URL(filePath: ($0 as NSString).expandingTildeInPath)] } ?? []
        return AppServices(store: try SQLiteStore(url: location.database), location: location, locator: { ReaderSettings.locator() },
                           readers: { ReaderSettings.readers(available: $0) }, usesLiveAccounts: true, launchImports: imports)
    }
}

/// The main and second reader for one page.
struct Readers: Sendable {
    var main: any Reader
    var second: (any Reader)?
    var mainProvider: Provider
    var secondProvider: Provider?
}

enum Provider: String, CaseIterable, Sendable {
    case claude, codex, ollama, openRouter

    var title: String {
        switch self {
        case .claude: "Claude"
        case .codex: "Codex"
        case .ollama: "Ollama"
        case .openRouter: "OpenRouter"
        }
    }
}

/// Reader choices in UserDefaults; Settings binds the same keys with @AppStorage.
enum ReaderSettings {
    static let main = "reader.main"
    static let second = "reader.second"
    /// "subscription" (Claude Code CLI) or "apiKey".
    static let claudeMode = "reader.claudeMode"
    static let claudeModel = "reader.claudeModel"
    /// The subscription's model alias and thinking effort, so reads don't inherit Claude Code's own settings.
    static let claudeCLIModel = "reader.claudeCLIModel"
    static let claudeEffort = "reader.claudeEffort"
    static let claudeModels = ["opus", "sonnet", "fable"]
    static let claudeFallback = "reader.claudeFallback"
    /// Separate consent to send pages to a different provider if a cloud reader is unavailable.
    static let allowFallback = "reader.allowFallback"
    static let none = "none"
    static let defaultOllamaModel = "gemma4:31b-it-qat"
    /// The Ollama grounding model for word boxes, or `none` (Off).
    static let boxModel = "boxes.model"
    /// "Learn from my fixes": misreads, recent names and calibration for the main reader, examples by most corrected.
    static let learnFromFixes = "learnFromFixes"

    static func locator() -> (any BoxLocator)? {
        let model = UserDefaults.standard.string(forKey: boxModel) ?? WordLocator.defaultModel
        return model == none ? nil : WordLocator(model: model)
    }

    static func ollamaModel(_ role: ReaderRole) -> String { "reader.\(role.rawValue).ollamaModel" }
    static func openRouterModel(_ role: ReaderRole) -> String { "reader.\(role.rawValue).openRouterModel" }

    static var usesClaudeKey: Bool { UserDefaults.standard.string(forKey: claudeMode) == "apiKey" }

    private static func reader(_ provider: Provider, role: ReaderRole, defaults d: UserDefaults) -> any Reader {
        switch provider {
        case .claude:
            guard d.string(forKey: claudeMode) == "apiKey" else {
                return ClaudeCLIReader(model: d.string(forKey: claudeCLIModel) ?? ClaudeCLIReader.defaultModel,
                                       effort: d.string(forKey: claudeEffort) ?? ClaudeCLIReader.defaultEffort)
            }
            return AnthropicAPIReader(model: d.string(forKey: claudeModel).flatMap { $0.isEmpty ? nil : $0 } ?? AnthropicAPIReader.defaultModel,
                                      serverSideFallback: d.bool(forKey: claudeFallback))
        case .codex: return CodexCLIReader()
        // A fallback reader takes the model set for the other role when its own role has none.
        case .ollama: return OllamaReader(model: model(ollamaModel, role, defaults: d) ?? defaultOllamaModel)
        case .openRouter: return OpenRouterReader(model: model(openRouterModel, role, defaults: d) ?? "")
        }
    }

    /// "xhigh" → "Extra high".
    static func effortTitle(_ effort: String) -> String {
        ["low": "Low", "medium": "Medium", "high": "High", "xhigh": "Extra high", "max": "Max"][effort] ?? effort.capitalized
    }

    private static func model(_ key: (ReaderRole) -> String, _ role: ReaderRole, defaults: UserDefaults) -> String? {
        [role, role == .main ? .second : .main].compactMap { defaults.string(forKey: key($0)) }.first { !$0.isEmpty }
    }

    /// Settings and Import show the same choices as the reading queue. An OpenRouter key alone is insufficient.
    static func pick(main: Provider, second: Provider?, allowFallback: Bool, openRouterConfigured: Bool,
                     available: (Provider) -> Bool) -> (main: Provider, second: Provider?)? {
        ReaderPick.choose(main: main, second: second, fallbacks: [.codex, .claude, .openRouter], allowFallback: allowFallback,
                          available: { available($0) && ($0 != .openRouter || openRouterConfigured) }, isLocal: { $0 == .ollama })
    }

    static func readers(defaults d: UserDefaults = .standard, available: (Provider) -> Bool) -> Readers? {
        guard let pick = pick(main: d.string(forKey: main).flatMap(Provider.init) ?? .claude,
                              second: d.string(forKey: second).flatMap(Provider.init), allowFallback: d.bool(forKey: allowFallback),
                              openRouterConfigured: model(openRouterModel, .main, defaults: d) != nil, available: available)
        else { return nil }
        return Readers(main: reader(pick.main, role: .main, defaults: d), second: pick.second.map { reader($0, role: .second, defaults: d) },
                       mainProvider: pick.main, secondProvider: pick.second)
    }
}

#if DEBUG
/// `-NibDemo sample|empty|error|slow|import` opens an in-memory library seeded with invented pages.
enum Demo: String {
    case sample, empty, error, slow, `import`

    struct LoadError: LocalizedError {
        var errorDescription: String? { "The library could not be opened." }
    }

    /// A snapshot run without `-NibDemo` walks the sample library.
    static var requested: Demo? {
        let d = UserDefaults.standard
        guard let raw = d.string(forKey: "NibDemo") ?? (d.string(forKey: "NibSnapshot") == nil ? nil : "sample") else { return nil }
        return Demo(rawValue: raw) ?? .sample
    }

    func services() async throws -> AppServices {
        switch self {
        case .error: throw LoadError()
        case .slow: try await Task.sleep(for: .seconds(4))
        default: break
        }
        let location = LibraryLocation(folder: FileManager.default.temporaryDirectory.appending(path: "NibSample", directoryHint: .isDirectory))
        try FileManager.default.createDirectory(at: location.images, withIntermediateDirectories: true)

        let store = InMemoryPageStore()
        var boxes: [String: [WordBox]] = [:]
        var imports: [URL] = []
        if self != .empty {
            boxes = try await Sample.seed(store, location: location)
            // Both go through Import: the sample's two desk photos show Prepare's rounds and a held page.
            imports = self == .import ? try await Sample.seedImport(store, location: location) : try Sample.deskPhotos(location: location)
        }
        // Import is slow on purpose, so each step shows: the second reader starts offline for one read (the offline
        // state and Retry), and the main reader fails its third read (Couldn't read).
        let slow = self == .import
        let main = FakeReader(name: "Claude", delay: .seconds(slow ? 8 : 1.5), failures: 0, failingRead: slow ? 3 : nil,
                              reasoning: Sample.reasoning) { _ in Sample.genericMain }
        let second = FakeReader(name: "Gemma", delay: .seconds(slow ? 6 : 2.5), failures: slow ? 1 : 0) { _ in Sample.genericSecond }
        let locator = FakeLocator(boxes: boxes, delay: .seconds(slow ? 2.5 : 0.8))
        return AppServices(store: store, location: location, locator: { locator },
                           readers: { _ in Readers(main: main, second: second, mainProvider: .claude, secondProvider: .ollama) },
                           launchImports: imports, launchImportsAreTemporary: true)
    }
}

/// A reader that answers from canned synthetic text, optionally offline for its first reads or failing one read. With
/// `reasoning` it reports progress as Claude does: thinking a few words at a time, then writing, then made-up numbers.
/// Prepare rounds get `Sample.prepReply`.
actor FakeReader: Reader {
    nonisolated let name: String
    private let delay: Duration
    private var failures: Int
    /// This read (1-based) fails with an error that is not "offline".
    private let failingRead: Int?
    private var reads = 0
    /// Pages prepared so far.
    private var preps = 0
    private let reasoning: String
    private let text: @Sendable (String) -> String

    init(name: String, delay: Duration, failures: Int, failingRead: Int? = nil, reasoning: String = "",
         text: @escaping @Sendable (String) -> String) {
        self.name = name
        self.delay = delay
        self.failures = failures
        self.failingRead = failingRead
        self.reasoning = reasoning
        self.text = text
    }

    func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
        try await read(image: image, prompt: prompt, attachments: attachments) { _ in }
    }

    func read(image: URL, prompt: String, attachments: [URL], progress: @escaping @Sendable (ReadProgress) -> Void) async throws -> String {
        if prompt.hasPrefix("You are preparing") {
            try await Task.sleep(for: min(delay, .seconds(2)))
            let round = prompt.firstMatch(of: /This is round (\d+) of/).flatMap { Int($0.1) } ?? 1
            if round == 1 { preps += 1 }
            return Sample.prepReply(conversation: preps, round: round)
        }
        if reasoning.isEmpty {
            try await Task.sleep(for: delay)
        } else {
            let words = reasoning.split(separator: " ")
            let chunks = stride(from: 0, to: words.count, by: 3).map { i in
                words[i..<min(i + 3, words.count)].joined(separator: " ") + (i + 3 < words.count ? " " : "")
            }
            for chunk in chunks {
                try await Task.sleep(for: delay * 0.7 / chunks.count)
                progress(.thinking(chunk))
            }
            progress(.writing)
            try await Task.sleep(for: delay * 0.3)
            progress(.finished(ReadStats(model: "claude-opus-4-8", effort: ClaudeCLIReader.defaultEffort, durationMs: Int(delay / .milliseconds(1)),
                                         ttftMs: 1_200, inputTokens: 15_120, outputTokens: 1_904)))
        }
        reads += 1
        if failures > 0 {
            failures -= 1
            throw ReaderError.unavailable("\(name) is offline")
        }
        if reads == failingRead { throw ReaderFailure("The page came back empty.") }
        return text(image.lastPathComponent)
    }
}

/// Boxes from the words recorded when the placeholder pages were drawn, keyed by file name; none for other images.
/// A drawn line's first words are its marks, then one box per transcript token.
struct FakeLocator: BoxLocator {
    var boxes: [String: [WordBox]]
    var delay: Duration = .seconds(0.8)
    func boxes(for flags: [DoubtFlag], page: ParsedPage, image: URL, lines: [Int: NormalizedRect],
               progress: @escaping @Sendable (Int) -> Void) async throws -> LocatedBoxes {
        let drawn = boxes.first { image.lastPathComponent.hasSuffix($0.key) }?.value ?? []
        func union(_ rects: [NormalizedRect]) -> NormalizedRect? {
            guard let x0 = rects.map(\.x).min(), let y0 = rects.map(\.y).min(),
                  let x1 = rects.map({ $0.x + $0.width }).max(), let y1 = rects.map({ $0.y + $0.height }).max() else { return nil }
            return NormalizedRect(x: x0, y: y0, width: x1 - x0, height: y1 - y0)
        }
        // Slow enough to show "Placing boxes" and "Finding on page…".
        for i in flags.indices {
            try await Task.sleep(for: delay)
            progress(i + 1)
        }
        var out = LocatedBoxes()
        for i in page.lines.indices { out.lines[i] = union(drawn.filter { $0.line == i }.map(\.rect)) }
        out.doubts = flags.map { flag in
            guard page.lines.indices.contains(flag.line) else { return nil }
            let line = page.lines[flag.line], rects = drawn.filter { $0.line == flag.line }.map(\.rect)
            let marks = line.modifiers.count + (line.signifier == nil ? 0 : 1), words = Array(rects.dropFirst(marks))
            let span = flag.tokens.clamped(to: 0..<min(words.count, line.tokens.count))
            return span.isEmpty ? union(Array(rects.prefix(marks))) : union(Array(words[span]))
        }
        return out
    }
}
#endif
