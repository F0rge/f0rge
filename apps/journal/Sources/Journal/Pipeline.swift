import Foundation
import JournalCore
import OSLog
import UniformTypeIdentifiers

/// Pipeline stages only: never reader text or reader error messages, which can quote the journal.
let log = Logger(subsystem: "com.f0rge.journal", category: "pipeline")

/// Import (photo → pages), reading (two readers per page, doubts, word boxes) and reader accounts.
extension AppModel {
    var readOnImport: Bool { UserDefaults.standard.object(forKey: "readOnImport") as? Bool ?? true }
    var keepOriginals: Bool { UserDefaults.standard.object(forKey: "keepOriginals") as? Bool ?? true }

    // MARK: Import

    /// Folders, photos and drops. `temporary` files are deleted once copied into the library.
    func importFiles(_ urls: [URL], temporary: Bool = false) {
        log.info("Importing \(urls.count) item(s)")
        let photos = urls.flatMap { url -> [URL] in
            if (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true {
                let files = (try? FileManager.default.contentsOfDirectory(at: url, includingPropertiesForKeys: nil)) ?? []
                return files.filter(Self.isImage).sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }
            }
            return Self.isImage(url) ? [url] : []
        }
        guard !photos.isEmpty else { return }
        importing += photos.count
        Task {
            for url in photos {
                await importPhoto(url)
                importing -= 1
                if temporary { try? FileManager.default.removeItem(at: url) }
            }
        }
    }

    /// Continuity Camera and dragged image data.
    func importImageData(_ data: Data, type: UTType) {
        let folder = FileManager.default.temporaryDirectory.appending(path: "JournalIncoming", directoryHint: .isDirectory)
        let url = folder.appending(path: "\(UUID().uuidString).\(type.preferredFilenameExtension ?? "jpg")")
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try data.write(to: url)
            importFiles([url], temporary: true)
        } catch {
            self.error = Self.message(error)
        }
    }

    private static func isImage(_ url: URL) -> Bool {
        UTType(filenameExtension: url.pathExtension)?.conforms(to: .image) == true
    }

    /// Copies, straightens and splits one photo into pages of the current notebook, then queues them.
    private func importPhoto(_ url: URL) async {
        guard let services else { return }
        let images = services.images, keep = keepOriginals
        do {
            let result = try await Task.detached { try PhotoImport.run(url, library: images, keepOriginal: keep) }.value
            var order = pages.map(\.order).max() ?? 0
            let new = result.pages.map { file in
                order += 1
                return PageRecord(notebookID: currentNotebookID, order: order, imageFile: file)
            }
            pages += new
            for page in new { try await services.store.save(page) }
            log.info("Imported a photo as \(new.count) page(s), split: \(result.split.map { String(format: "%.3f", $0) } ?? "none", privacy: .public)")
            let source = result.original.flatMap { original in
                result.split.map { ImportItem.Source(original: original, quarterTurns: result.quarterTurns, split: $0, pages: new.map(\.id)) }
            }
            for page in new.reversed() {
                queue.insert(ImportItem(id: page.id, status: readOnImport ? .queued : .waiting, source: source), at: 0)
            }
            pump()
        } catch {
            log.error("Import failed: \(Self.message(error), privacy: .public)")
            self.error = "\(url.lastPathComponent): \(Self.message(error))"
        }
    }

    /// Cuts both pages of a spread again and reads them afresh.
    func adjustSplit(_ id: PageID, to split: Double) {
        guard let services, let source = queue.first(where: { $0.id == id })?.source else { return }
        let images = services.images
        Task {
            do {
                try await Task.detached {
                    try PhotoImport.resplit(original: source.original, quarterTurns: source.quarterTurns, split: split, library: images)
                }.value
            } catch {
                self.error = Self.message(error)
                return
            }
            for pid in source.pages {
                outputs[pid] = []
                boxCache[pid] = nil
                if session?.page.id == pid { selectedPageID = nil; select(page: nil) }
                if var page = page(pid) {
                    page.status = .queued
                    replace(page)
                }
                if let i = queue.firstIndex(where: { $0.id == pid }) {
                    queue[i].source?.split = split
                    queue[i].revision += 1
                    queue[i].status = readOnImport ? .queued : .waiting
                }
            }
            if let current = session, source.pages.contains(current.page.id) { selectedPageID = reviewPages.first?.id }
            pump()
        }
    }

    /// Unread pages from an earlier launch go back on the queue.
    func requeue() {
        for page in pages where page.status == .queued && !queue.contains(where: { $0.id == page.id }) {
            queue.append(ImportItem(id: page.id, status: readOnImport ? .queued : .waiting))
        }
        pump()
    }

    func retry(_ id: ImportItem.ID) {
        guard let i = queue.firstIndex(where: { $0.id == id }) else { return }
        queue[i].status = .queued
        pump()
    }

    func retryOffline() {
        for i in queue.indices where queue[i].status.isOffline { queue[i].status = .queued }
        pump()
    }

    // MARK: Reading

    /// Reads queued pages one at a time, in journal order.
    func pump() {
        guard !pumping else { return }
        pumping = true
        Task {
            while let id = queue.filter({ $0.status == .queued }).compactMap({ page($0.id) }).min(by: { $0.order < $1.order })?.id {
                await read(id)
            }
            pumping = false
        }
    }

    private func setItem(_ id: PageID, _ status: ImportItem.Status) {
        if let i = queue.firstIndex(where: { $0.id == id }) { queue[i].status = status }
    }

    /// Both readers at once, then doubts and word boxes. A reader that is offline leaves the page queued for a retry.
    private func read(_ id: PageID) async {
        guard let services, let page = page(id), let photo = imageURL(page) else { setItem(id, .failed("The page photo is missing.")); return }
        setItem(id, .reading)
        let readers = services.readers()
        // Readers get the library page file itself; they re-encode it for sending.
        let image = photo
        do {
            let input = promptInput(excluding: id)

            let jobs = [(ReaderRole.main, readers.main as (any Reader)?), (.second, readers.second)]
                .compactMap { role, reader in reader.map { (role, $0) } }
                .filter { output(id, $0.0) == nil }
            var offline: String?, failure: String?
            for (role, name, result) in await Self.readAll(jobs, image: image, prompt: input.prompt, attachments: input.examples + input.crops) {
                let provider = role == .main ? readers.mainProvider : readers.secondProvider
                switch result {
                case let .success(text):
                    log.info("Page \(page.order): \(role.rawValue, privacy: .public) reader \(name, privacy: .public) answered")
                    let out = ReaderOutput(pageID: id, role: role, readerName: name, text: text)
                    outputs[id, default: []].removeAll { $0.role == role }
                    outputs[id, default: []].append(out)
                    try await services.store.save(out)
                    if let provider { setOnline(provider) }
                case let .failure(error):
                    log.info("Page \(page.order): \(role.rawValue, privacy: .public) reader \(name, privacy: .public) \(error is ReaderError ? "offline" : "failed", privacy: .public)")
                    if case let ReaderError.unavailable(reason) = error {
                        offline = name
                        if let provider { accounts[account(provider)] = .offline(reason) }
                    } else {
                        failure = "\(name): \(Self.message(error))"
                    }
                }
            }
            if let offline { setItem(id, .offline(offline)); scheduleOfflineRetry(); return }
            if let failure { setItem(id, .failed(failure)); return }
            guard let main = output(id, .main) else { setItem(id, .failed("No reading")); return }

            let build = makeReview(page: page, main: main, second: readers.second == nil ? nil : output(id, .second))
            let boxes = await Self.locate(build.items, page: build.parsed, detector: services.detector, reader: readers.main, image: image)
            try await services.store.saveWordBoxes(boxes, for: id)
            boxCache[id] = boxes
            log.info("Page \(page.order): \(build.items.count) doubt(s), \(boxes.count) box(es) saved")
            guard var current = self.page(id), current.status == .queued else { return }
            current.status = .toReview
            replace(current)
            setItem(id, .ready)
            if selectedPageID == nil { select(page: id) }
        } catch {
            setItem(id, .failed(Self.message(error)))
        }
    }

    nonisolated private static func readAll(_ jobs: [(ReaderRole, any Reader)], image: URL, prompt: String,
                                            attachments: [URL]) async -> [(ReaderRole, String, Result<String, any Error>)] {
        await withTaskGroup(of: (ReaderRole, String, Result<String, any Error>).self) { group in
            for (role, reader) in jobs {
                group.addTask {
                    do { return (role, reader.name, .success(try await reader.read(image: image, prompt: prompt, attachments: attachments))) }
                    catch { return (role, reader.name, .failure(error)) }
                }
            }
            return await group.reduce(into: []) { $0.append($1) }
        }
    }

    /// The prompt with the last corrected pages as examples (their images in the same order), then the signifier crops.
    private func promptInput(excluding id: PageID) -> (prompt: String, examples: [URL], crops: [URL]) {
        let count = UserDefaults.standard.object(forKey: "examplePages") as? Int ?? 3
        let useGlossary = UserDefaults.standard.object(forKey: "useGlossary") as? Bool ?? true
        var examples: [ParsedPage] = [], images: [URL] = []
        for page in pages.filter({ $0.status == .reviewed && $0.id != id }).suffix(count) {
            guard let url = imageURL(page), FileManager.default.fileExists(atPath: url.path) else { continue }
            images.append(url)
            examples.append(ParsedPage(parsing: page.transcript ?? "", profile: profile))
        }
        let crops = profile.signifiers.flatMap(\.exampleCropIDs).compactMap { try? services?.images.cropURL(for: $0) }
            .filter { FileManager.default.fileExists(atPath: $0.path) }
        return (ReaderPrompt.build(profile: profile, glossary: useGlossary ? glossary : [], examples: examples), images, crops)
    }

    /// Offline pages retry every minute until their reader is back.
    private func scheduleOfflineRetry() {
        guard !retryScheduled else { return }
        retryScheduled = true
        Task {
            try? await Task.sleep(for: .seconds(60))
            retryScheduled = false
            retryOffline()
        }
    }

    // MARK: Accounts

    func account(_ provider: Provider) -> Account {
        switch provider {
        case .claude: ReaderSettings.usesClaudeKey ? .claudeKey : .claudeSubscription
        case .codex: .codex
        case .ollama: .ollama
        case .openRouter: .openRouter
        }
    }

    private func setOnline(_ provider: Provider) {
        if case .offline = accounts[account(provider)] { accounts[account(provider)] = nil }
    }

    /// Probes every provider; run when Settings opens.
    func refreshAccounts() async {
        async let claude = ClaudeCLIReader().status()
        async let codex = CodexCLIReader().status()
        async let ollama = OllamaReader().status()
        async let models = (try? OllamaReader().models()) ?? []
        let waiting = accounts[.claudeSubscription] == .waitingForBrowser
        let probed: [Account: ReaderStatus] = [
            .claudeSubscription: await claude, .claudeKey: AnthropicAPIReader().status(), .codex: await codex,
            .ollama: await ollama, .openRouter: OpenRouterReader(model: "").status(),
        ]
        accounts = probed
        if waiting { accounts[.claudeSubscription] = .waitingForBrowser }
        ollamaModels = await models
    }

    /// Settings › Readers › Claude › Subscription: the CLI opens the browser; status is probed again after.
    func signInClaude() {
        UserDefaults.standard.set("subscription", forKey: ReaderSettings.claudeMode)
        guard accounts[.claudeSubscription]?.isReady != true, accounts[.claudeSubscription] != .waitingForBrowser else { return }
        accounts[.claudeSubscription] = .waitingForBrowser
        Task {
            do { try await ClaudeCLIReader().signIn() } catch { self.error = Self.message(error) }
            accounts[.claudeSubscription] = await ClaudeCLIReader().status()
        }
    }

    /// Keys go to the Keychain only; the app never shows a stored key.
    func saveKey(_ key: String, for account: Account) {
        do {
            try Keychain().save(key, account: account == .openRouter ? Keychain.openRouter : Keychain.anthropic)
            if account == .claudeKey { UserDefaults.standard.set("apiKey", forKey: ReaderSettings.claudeMode) }
            accounts[account] = .signedIn
        } catch {
            self.error = Self.message(error)
        }
    }
}
