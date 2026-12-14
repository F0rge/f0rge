import CoreGraphics
import Foundation
@testable import Nib
import NibCore
import Testing

/// A fresh on-disk library, with no account probes, network calls or real photos.
@MainActor
struct TestLibrary {
    let location: LibraryLocation
    let store: SQLiteStore

    init() throws {
        location = LibraryLocation(folder: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory))
        store = try SQLiteStore(url: location.database)
    }

    func remove() throws { try FileManager.default.removeItem(at: location.folder) }

    var images: ImageLibrary { ImageLibrary(location: location) }

    /// `prepareWithAI`: Import › Prepare › Prepare with AI, independent of this process's defaults.
    func open(reader: (any Reader)? = nil, second: (any Reader)? = nil, prepareWithAI: Bool = true) async throws -> AppModel {
        var services = AppServices(store: try SQLiteStore(url: location.database), location: location, locator: { nil }, readers: { _ in
            reader.map { Readers(main: $0, second: second, mainProvider: .codex, secondProvider: second == nil ? nil : .ollama) }
        })
        services.prepareWithAI = { prepareWithAI }
        let composed = services
        let model = AppModel { composed }
        await model.reload()
        await model.prepareTask?.value
        await model.readingTask?.value
        return model
    }

    /// A flat grey photo outside the library, as a drop or the iPhone brings it; wider than 1.2 × its height is a spread.
    func photo(width: Int = 60, height: Int = 90) throws -> URL {
        let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                             space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(gray: 0.9, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let url = location.folder.deletingLastPathComponent().appending(path: "\(UUID().uuidString).jpg")
        try PageImaging.jpeg(try #require(context.makeImage())).write(to: url)
        return url
    }

    func exists(_ file: String?) throws -> Bool {
        guard let file else { return false }
        return FileManager.default.fileExists(atPath: try images.url(for: file).path)
    }
}

/// Waits for cutting, Prepare, replacements and reading to finish; fails the test if they have not within 10 s.
@MainActor
func settle(_ model: AppModel) async throws {
    func busy() -> Bool { model.cuttingID != nil || model.prepareTask != nil || model.readingTask != nil || !model.recutting.isEmpty }
    for _ in 0..<1000 where busy() { try await Task.sleep(for: .milliseconds(10)) }
    try #require(!busy(), "Import, Prepare or reading did not finish")
}

/// Answers Prepare rounds from a script (one per page prepared, by round; the last script repeats) and reads with plain
/// text, noting every Prepare call and the image each read got. `holdPrepare`/`holdReads` park those calls until `release`.
actor ScriptedReader: Reader {
    nonisolated let name = "Scripted"
    private let scripts: [[String]]
    private(set) var prepareCalls = 0
    private(set) var readImages: [String] = []
    private var pages = 0
    private var holdPrepare: Bool, holdReads: Bool
    private var parked: [CheckedContinuation<Void, Never>] = []
    var waiting: Int { parked.count }

    init(_ script: [String], then more: [[String]] = [], holdPrepare: Bool = false, holdReads: Bool = false) {
        scripts = [script] + more
        self.holdPrepare = holdPrepare
        self.holdReads = holdReads
    }

    func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
        if prompt.hasPrefix("You are preparing") {
            prepareCalls += 1
            let round = prompt.firstMatch(of: /This is round (\d+) of/).flatMap { Int($0.1) } ?? 1
            if round == 1 { pages += 1 }
            let script = scripts[min(pages, scripts.count) - 1]
            if holdPrepare { await withCheckedContinuation { parked.append($0) } }
            return script[min(round, script.count) - 1]
        }
        if holdReads { await withCheckedContinuation { parked.append($0) } }
        readImages.append(image.lastPathComponent)
        return "- Collect seeds"
    }

    func release() {
        holdPrepare = false
        holdReads = false
        parked.forEach { $0.resume() }
        parked = []
    }
}

/// Polls `condition` for up to 5 s.
@MainActor
func waitUntil(_ condition: () async -> Bool) async throws {
    for _ in 0..<500 { if await condition() { return }; try await Task.sleep(for: .milliseconds(10)) }
    Issue.record("Timed out waiting")
    throw CancellationError()
}

/// A second reader that fails its first `failures` reads (not offline: "Couldn't read"), then answers.
actor FlakyReader: Reader {
    nonisolated let name = "Flaky"
    private var failures: Int
    private(set) var reads = 0

    init(failures: Int) { self.failures = failures }

    func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
        reads += 1
        if failures > 0 {
            failures -= 1
            throw ReaderFailure("Synthetic failure")
        }
        return "- Collect seeds"
    }
}
