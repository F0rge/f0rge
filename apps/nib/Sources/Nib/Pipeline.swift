import Foundation
import NibCore
import OSLog
import UniformTypeIdentifiers

/// Pipeline stages only: never reader text or reader error messages, which can quote the journal.
let log = Logger(subsystem: "com.f0rge.nib", category: "pipeline")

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
        let folder = FileManager.default.temporaryDirectory.appending(path: "NibIncoming", directoryHint: .isDirectory)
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
            let new = result.pages.enumerated().map { i, file in
                order += 1
                return PageRecord(notebookID: currentNotebookID, order: order, imageFile: file, sourceImage: result.original,
                                  quarterTurns: result.quarterTurns, splitFraction: result.split, side: result.split == nil ? nil : i)
            }
            pages += new
            do {
                for page in new { try await services.store.save(page) }
            } catch {
                // Nothing half-imported stays behind.
                let ids = new.map(\.id)
                pages.removeAll { ids.contains($0.id) }
                for page in new {
                    try? await services.store.deletePage(id: page.id)
                    try? images.delete(page.imageFile)
                }
                if let original = result.original { try? images.delete(original) }
                throw error
            }
            log.info("Imported a photo as \(new.count) page(s), split: \(result.split.map { String(format: "%.3f", $0) } ?? "none", privacy: .public)")
            for page in new.reversed() {
                queue.insert(ImportItem(id: page.id, status: readOnImport ? .queued : .waiting), at: 0)
            }
            pump()
        } catch {
            log.error("Import failed: \(Self.message(error), privacy: .private)")
            self.error = "\(url.lastPathComponent): \(Self.message(error))"
        }
    }

    /// Both pages cut from the same photo as `page`, left first; empty unless it is a split spread.
    func spread(of page: PageRecord) -> [PageRecord] {
        guard let source = page.sourceImage, page.splitFraction != nil else { return [] }
        return pages.filter { $0.sourceImage == source }.sorted { ($0.side ?? 0) < ($1.side ?? 0) }
    }

    /// A spread whose original is kept can be cut again while none of its pages is reading or reviewed.
    func canAdjustSplit(_ id: PageID) -> Bool {
        guard let page = page(id) else { return false }
        let spread = spread(of: page)
        return !spread.isEmpty && !spread.contains { p in
            p.status == .reviewed || queue.contains { $0.id == p.id && $0.status == .reading }
        }
    }

    /// Cuts both pages of a spread again and reads them afresh. Their readings, corrections, line edits and
    /// word boxes are deleted with the old cut; line comments are kept.
    func adjustSplit(_ id: PageID, to split: Double) {
        guard let services, canAdjustSplit(id), let page = page(id), let original = page.sourceImage else { return }
        let spread = spread(of: page), ids = spread.map(\.id)
        let images = services.images, turns = page.quarterTurns
        // Held out of the reading queue while their files are rewritten.
        let held = queue.filter { ids.contains($0.id) }.map { ($0.id, $0.status) }
        for i in queue.indices where ids.contains(queue[i].id) { queue[i].status = .waiting }
        if let open = session?.page.id, ids.contains(open) {
            closeSession()
            select(page: reviewPages.first { !ids.contains($0.id) }?.id)
        }
        Task {
            do {
                try await Task.detached { try PhotoImport.resplit(original: original, quarterTurns: turns, split: split, library: images) }.value
            } catch {
                for (id, status) in held { setItem(id, status) }
                self.error = Self.message(error)
                return
            }
            for var p in spread {
                p.status = .queued
                p.transcript = nil
                p.splitFraction = split
                let lineComments = comments.filter { if case let .line(page, _) = $0.anchor { page == p.id } else { false } }
                outputs[p.id] = []
                boxCache[p.id] = nil
                boxesTried.remove(p.id)
                markRects[p.id] = nil
                marksTried[p.id] = nil
                corrections.removeAll { $0.pageID == p.id }
                if let i = pages.firstIndex(where: { $0.id == p.id }) { pages[i] = p }
                let saved = p
                write { store in
                    try await store.deletePage(id: saved.id)
                    try await store.save(saved)
                    for c in lineComments { try await store.save(c) }
                }
                if let i = queue.firstIndex(where: { $0.id == p.id }) {
                    queue[i].revision += 1
                    queue[i].status = readOnImport ? .queued : .waiting
                } else {
                    queue.insert(ImportItem(id: p.id, status: readOnImport ? .queued : .waiting), at: 0)
                }
            }
            log.info("Split adjusted to \(String(format: "%.3f", split), privacy: .public)")
            refreshDerived()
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

    /// Reads queued pages one at a time, in journal order, after probing which readers are available.
    func pump() {
        guard !pumping else { return }
        pumping = true
        Task {
            await refreshAccounts()
            while let id = queue.filter({ $0.status == .queued }).compactMap({ page($0.id) }).min(by: { $0.order < $1.order })?.id {
                await read(id)
            }
            pumping = false
        }
    }

    private func setItem(_ id: PageID, _ status: ImportItem.Status) {
        if let i = queue.firstIndex(where: { $0.id == id }) { queue[i].status = status }
    }

    /// Both readers at once, then doubts and word boxes. A reader that turns out offline is marked so and the page
    /// goes to the next available one; with none left, the page waits for a retry.
    private func read(_ id: PageID) async {
        guard let services, let page = page(id), let photo = imageURL(page) else { setItem(id, .failed("The page photo is missing.")); return }
        setItem(id, .reading)
        // Readers get the library page file itself; they re-encode it for sending.
        let image = photo
        do {
            let input = promptInput(excluding: id)
            var readers: Readers, tried: (Provider, Provider?)?, failure: String?
            while true {
                // A pick that does not change after a reader went offline (the demo's fixed readers) waits too.
                guard let pick = services.readers(isAvailable), tried.map({ $0 != (pick.mainProvider, pick.secondProvider) }) ?? true else {
                    setItem(id, .offline); scheduleOfflineRetry(); return
                }
                readers = pick
                tried = (pick.mainProvider, pick.secondProvider)
                // A reading from the same reader is kept; one from a reader no longer picked for that role is read again.
                let jobs = [(ReaderRole.main, readers.main as (any Reader)?), (.second, readers.second)]
                    .compactMap { role, reader in reader.map { (role, $0) } }
                    .filter { output(id, $0.0)?.readerName != $0.1.name }
                var offline = false
                failure = nil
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
                            offline = true
                            if let provider { accounts[account(provider)] = .offline(reason) }
                        } else {
                            failure = "\(name): \(Self.message(error))"
                        }
                    }
                }
                if !offline { break }
            }
            if let failure { setItem(id, .failed(failure)); return }
            guard let main = output(id, .main) else { setItem(id, .failed("No reading")); return }
            if readers.second == nil, output(id, .second) != nil {
                // A second reading from an earlier pick would show as this page's second reader.
                outputs[id] = [main]
                try await services.store.deleteReaderOutputs(for: id)
                try await services.store.save(main)
            }

            guard var current = self.page(id), current.status == .queued else {
                setItem(id, self.page(id) == nil ? .failed("The page was removed.") : .ready)
                return
            }

            current.status = .toReview
            replace(current)
            setItem(id, .ready)
            if selectedPageID == nil { select(page: id) }
            // Reviewable now; the boxes show when located.
            boxCache[id] = nil
            locateBoxes(id)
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

    // MARK: Word boxes

    /// Queues a page for the grounding model after reading (or reading again); no page restarts the queue. Pages are
    /// located one at a time, in the background; Ollama calls queue behind an Ollama reader's, so reading the next page
    /// waits for at most one. While Ollama is down the queue waits for the box timer.
    func locateBoxes(_ id: PageID? = nil) {
        if let id, !boxQueue.contains(id) { boxQueue.append(id) }
        guard boxTask == nil, !boxRetryScheduled, !boxModelMissing, services?.locator() != nil else { return }
        boxTask = Task {
            // Taken off before locating, so a page queued again meanwhile (its reading changed) is located again.
            while !boxQueue.isEmpty {
                let id = boxQueue.removeFirst()
                let next = await locate(id)
                if Task.isCancelled { return } // the setting changed; its own pass took over
                guard next else {
                    if !boxQueue.contains(id) { boxQueue.insert(id, at: 0) }
                    break
                }
            }
            boxTask = nil
        }
    }

    /// Pages to review with no line anchors stored: read before this code, or located while Ollama was down. Run at
    /// launch, when the Word boxes setting changes, and on the box timer while Ollama is down.
    // ponytail: a page the model cannot box at all stores nothing, so it is asked again once per launch.
    func locateMissingBoxes() {
        guard let services, services.locator() != nil, !boxModelMissing else { return }
        Task {
            for page in pages where page.status == .toReview && !boxesTried.contains(page.id) {
                if await storedBoxes(page.id).lines.isEmpty { locateBoxes(page.id) }
            }
            locateBoxes()
        }
    }

    /// Settings › Readers › Word boxes changed. Off drops the open page's boxes at once and any result still in flight;
    /// a model (again) shows the stored boxes and locates the pages missing them.
    func boxSettingChanged() {
        boxTask?.cancel()
        boxTask = nil
        boxQueue.removeAll()
        boxModelMissing = false
        if let session {
            if services?.locator() == nil {
                session.attach(PageBoxes())
            } else {
                Task {
                    let boxes = await storedBoxes(session.page.id)
                    if self.session === session, services?.locator() != nil { session.attach(boxes) }
                }
            }
        }
        locateMissingBoxes()
    }

    /// Locates and stores one page's boxes. False stops the queue: Ollama is down (kept for the box timer) or the model
    /// is missing. A page that fails is skipped until the next launch; one removed, or reached after the setting
    /// changed, is dropped; one whose reading changed meanwhile goes to the back of the queue.
    private func locate(_ id: PageID) async -> Bool {
        guard let services, let locator = services.locator(), let page = page(id), page.status == .toReview,
              let main = output(id, .main), let url = imageURL(page) else { return true }
        // Located since it was queued (a page can be queued twice while one is in flight).
        guard await storedBoxes(id).lines.isEmpty else { return true }
        let second = output(id, .second)
        let build = makeReview(page: page, main: main, second: second)
        do {
            let boxes = try await Self.locate(build.items, page: build.parsed, locator: locator, image: url)
            guard !Task.isCancelled, services.locator() != nil, self.page(id) != nil else { return true }
            // Its reading changed meanwhile (read again, or marks relabelled): located again from the new one.
            guard output(id, .main) == main, output(id, .second) == second else {
                if !boxQueue.contains(id) { boxQueue.append(id) }
                return true
            }
            boxesTried.insert(id)
            // Asked for, found or not: `markRect` does not ask for these marks again.
            marksTried[id, default: []].formUnion(build.items.filter { $0.kind == .mark }.map(\.line))
            log.info("Page \(page.order): \(build.items.count) doubt(s), \(boxes.lines.count) line anchor(s) and \(boxes.words.count) box(es) saved")
            boxCache[id] = boxes
            markRects[id] = nil
            // Queued with the other writes, so a split adjusted after this check deletes these rows with the page.
            write { store in
                try await store.saveWordBoxes(boxes.words, for: id)
                try await store.saveLineBoxes(boxes.lines, for: id) // last: line anchors mark the page as boxed
            }
            if let session, session.page.id == id { session.attach(boxes) }
            return true
        } catch {
            // A changed setting cancelled it: an old model's error says nothing about the new one.
            if Task.isCancelled || error is CancellationError { return true }
            switch error as? LocatorError {
            case .unavailable?:
                log.info("Page \(page.order): grounding model unavailable")
                scheduleBoxRetry()
                return false
            case .notInstalled?:
                log.info("Grounding model not installed")
                boxModelMissing = true
                return false
            default:
                log.info("Page \(page.order): word boxes failed")
                boxesTried.insert(id)
                return true
            }
        }
    }

    /// Its own retry, not the readers': that one probes every reader account, which is too much to run every minute for
    /// a Mac that never starts Ollama. With boxes Off it finds nothing to do and stops.
    func scheduleBoxRetry() {
        guard !boxRetryScheduled else { return }
        boxRetryScheduled = true
        Task {
            try? await Task.sleep(for: .seconds(60))
            boxRetryScheduled = false
            locateMissingBoxes()
        }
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

    /// Unknown counts as available: the read finds out, and marks the account offline.
    func isAvailable(_ provider: Provider) -> Bool { accounts[account(provider)]?.isReady ?? true }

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
        // Pulled since it was found missing: locate again without waiting for a relaunch.
        if boxModelMissing, ollamaModels.contains(where: { $0.name == boxModelSetting }) {
            boxModelMissing = false
            locateMissingBoxes()
        }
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

    func removeKey(for account: Account) {
        do {
            try Keychain().delete(account: account == .openRouter ? Keychain.openRouter : Keychain.anthropic)
            accounts[account] = .noKey
        } catch {
            self.error = Self.message(error)
        }
    }

}
