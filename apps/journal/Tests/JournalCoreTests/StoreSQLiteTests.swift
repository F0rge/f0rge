import Foundation
@testable import JournalCore
import Testing

@Suite struct StoreSQLiteTests {
    @Test func migrationsRunOnceAndDataSurvivesReopen() async throws {
        try await withTempDir { dir in
            let url = LibraryLocation(folder: dir.appending(path: "Nested")).database
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg")
            do {
                let store = try SQLiteStore(url: url)
                #expect(store.appliedMigrations == Schema.latestVersion)
                try await store.save(page)
            }
            let reopened = try SQLiteStore(url: url)
            #expect(reopened.appliedMigrations == 0)
            #expect(!FileManager.default.fileExists(atPath: SQLiteStore.backupURL(for: url).path), "a new library has nothing to back up")
            #expect(try await reopened.pages().map(\.id) == [page.id])

            let db = try Database(url: url)
            #expect(try db.query("PRAGMA user_version") { $0.int(0) } == [Schema.latestVersion])
            #expect(try db.query("PRAGMA journal_mode") { $0.text(0) } == ["wal"])
        }
    }

    @Test func version1UpgradesWithPagesInTheDefaultNotebook() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let ids = [UUID(), UUID()]
            do {
                let v1 = try Database(url: url)
                try v1.execute("PRAGMA foreign_keys = ON;")
                try v1.execute(Schema.migrations[0])
                try v1.execute("PRAGMA user_version = 1")
                for (i, id) in ids.enumerated() {
                    try v1.run("INSERT INTO pages (id, sort_order, image_file, type, status, transcript, imported_at) VALUES (?, ?, ?, 'daily', 'reviewed', ?, ?)",
                               [id, i + 1, "Images/\(i).jpg", "· Mend the net \(i)", Date(timeIntervalSinceReferenceDate: 800_000_000)])
                }
                try v1.run("INSERT INTO line_edits (id, page_id, line, before, after, timestamp) VALUES (?, ?, 0, 'a', 'b', 0)", [UUID(), ids[0]])
            }
            let stale = dir.appending(path: "journal.sqlite.before-v1")
            try Data("older backup".utf8).write(to: stale)

            let store = try SQLiteStore(url: url)
            #expect(store.appliedMigrations == Schema.latestVersion - 1)

            let backup = SQLiteStore.backupURL(for: url)
            #expect(backup.lastPathComponent == "journal.sqlite.before-v\(Schema.latestVersion)")
            let copy = try Database(url: backup)
            #expect(try copy.query("PRAGMA user_version") { $0.int(0) } == [1], "the copy is the database before migrating")
            #expect(try copy.query("SELECT id FROM pages ORDER BY sort_order") { try $0.uuid(0) } == ids)
            #expect(try permissions(backup) == 0o600)
            #expect(!FileManager.default.fileExists(atPath: stale.path), "only the latest backup is kept")
            _ = try SQLiteStore(url: url)
            #expect(try FileManager.default.contentsOfDirectory(atPath: dir.path).filter { $0.contains(".before-v") } == [backup.lastPathComponent])
            let pages = try await store.pages()
            #expect(pages.map(\.id) == ids)
            #expect(pages.map(\.transcript) == ["· Mend the net 0", "· Mend the net 1"])
            #expect(pages.allSatisfy { $0.notebookID == Notebook.defaultID })
            #expect(try await store.notebooks() == [Notebook(id: Notebook.defaultID, name: "Notebook 1")])
            #expect(try await store.lineEdits(for: ids[0]).count == 1, "children survive the upgrade")
            #expect(try await store.dismissedSuggestions().isEmpty)
        }
    }

    @Test func deletedTranscriptsLeaveNoTraceInTheFile() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let marker = "Synthetic secret about the harbour \(UUID().uuidString)"
            // Long enough to spill into overflow pages, which macOS's default (secure_delete = FAST) leaves on the freelist unzeroed.
            let long = String(repeating: "- Tide was low and cold\n", count: 800) + marker
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg", status: .reviewed, transcript: long)
            let kept = PageRecord(order: 2, imageFile: "Images/b.jpg", transcript: "· Mend the net")
            do {
                let store = try SQLiteStore(url: url)
                try await store.save(page)
                try await store.save(kept)
            } // closing checkpoints the WAL into the file
            #expect(try Data(contentsOf: url).range(of: Data(marker.utf8)) != nil, "the check can see the text")
            do { try await SQLiteStore(url: url).deletePage(id: page.id) }
            #expect(try Data(contentsOf: url).range(of: Data(marker.utf8)) == nil)
            #expect(try await SQLiteStore(url: url).pages() == [kept])
        }
    }

    @Test func libraryFolderAndDatabaseAreOwnerOnly() async throws {
        try await withTempDir { dir in
            let library = LibraryLocation(folder: dir.appending(path: "Journal"))
            let store = try SQLiteStore(url: library.database)
            try await store.save(PageRecord(order: 1, imageFile: "Images/a.jpg"))
            #expect(try permissions(library.folder) == 0o700)
            for file in [library.database.path, library.database.path + "-wal", library.database.path + "-shm"] {
                #expect(try permissions(URL(filePath: file)) == 0o600, "\(file)")
            }

            let older = dir.appending(path: "Older").appending(path: "journal.sqlite")
            try FileManager.default.createDirectory(at: older.deletingLastPathComponent(), withIntermediateDirectories: true)
            FileManager.default.createFile(atPath: older.path, contents: nil, attributes: [.posixPermissions: 0o644])
            _ = try SQLiteStore(url: older)
            #expect(try permissions(older) == 0o600, "an existing world-readable database is tightened")

            let photosFirst = LibraryLocation(folder: dir.appending(path: "Fresh"))
            let images = ImageLibrary(location: photosFirst)
            _ = try images.importCrop(pngData: Data("synthetic crop".utf8))
            let photo = dir.appending(path: "page.jpg")
            try Data("synthetic page".utf8).write(to: photo)
            _ = try images.importFile(photo)
            for folder in [photosFirst.folder, photosFirst.crops, photosFirst.images] { #expect(try permissions(folder) == 0o700, "\(folder.path)") }
        }
    }

    @Test func refusesANewerSchema() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            try Database(url: url).execute("PRAGMA user_version = \(Schema.latestVersion + 1)")
            #expect(throws: SQLiteError.newerSchema) { try SQLiteStore(url: url) }
            #expect(SQLiteError.newerSchema.localizedDescription == "This library was created by a newer version of Journal.")
        }
    }

    @Test func errorsReadAsSentences() async throws {
        #expect(SQLiteError.foreignKey.localizedDescription == "The page or notebook this belongs to no longer exists.")
        #expect(SQLiteError(code: 5, message: "database is locked").localizedDescription.contains("in use"))
        #expect(SQLiteError(code: 266, message: "disk I/O error").localizedDescription.contains("disk"), "extended code SQLITE_IOERR_READ")
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            try Data(repeating: 0x5A, count: 4096).write(to: url)
            #expect(throws: SQLiteError.self) { try SQLiteStore(url: url) }
            do { _ = try SQLiteStore(url: url) } catch {
                #expect(error.localizedDescription == "The library file is damaged or is not a Journal library.")
            }
        }
    }

    @Test func deletingAPageCascades() async throws {
        try await withTempDir { dir in
            let store = try SQLiteStore(url: dir.appending(path: "journal.sqlite"))
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg"), kept = PageRecord(order: 2, imageFile: "Images/b.jpg")
            try await store.save(page)
            try await store.save(kept)
            for p in [page, kept] {
                try await store.save(ReaderOutput(pageID: p.id, role: .main, readerName: "A", text: "t"))
                try await store.save(CorrectionRecord(pageID: p.id, line: 0, tokens: 0..<1, mainReading: "a", final: "b", resolution: .typed))
                try await store.save(LineEdit(pageID: p.id, line: 0, before: "a", after: "b"))
                try await store.saveWordBoxes([WordBox(text: "a", rect: NormalizedRect(x: 0, y: 0, width: 0.1, height: 0.1), line: 0)], for: p.id)
                try await store.save(Comment(anchor: .line(page: p.id, line: 0), text: "c"))
            }
            let dayComment = Comment(anchor: .day(JournalDate(year: 2026, month: 2, day: 2)), text: "day")
            try await store.save(dayComment)

            try await store.deletePage(id: page.id)

            #expect(try await store.pages().map(\.id) == [kept.id])
            #expect(try await store.readerOutputs(for: page.id).isEmpty)
            #expect(try await store.lineEdits(for: page.id).isEmpty)
            #expect(try await store.wordBoxes(for: page.id).isEmpty)
            #expect(try await store.corrections().map(\.pageID) == [kept.id])
            #expect(try await store.comments().count == 2, "the kept page's line comment and the day comment")
            #expect(try await store.readerOutputs(for: kept.id).count == 1)
            #expect(try await store.wordBoxes(for: kept.id).count == 1)
        }
    }

    @Test func imageLibraryCopiesByteForByte() async throws {
        try await withTempDir { dir in
            let library = LibraryLocation(folder: dir.appending(path: "Journal"))
            let images = ImageLibrary(location: library)
            let original = dir.appending(path: "IMG_0001.HEIC")
            let bytes = Data((0..<4096).map { UInt8($0 % 251) })
            try bytes.write(to: original)

            let name = try images.importFile(original)
            #expect(name.hasPrefix("Images/") && name.hasSuffix(".heic"))
            #expect(try Data(contentsOf: images.url(for: name)) == bytes)
            #expect(try Data(contentsOf: original) == bytes)
            #expect(try library.sizeOnDisk() >= bytes.count)

            try images.delete(name)
            #expect(!FileManager.default.fileExists(atPath: try images.url(for: name).path))
            try images.delete(name) // already gone
            #expect(throws: CocoaError.self) { try images.url(for: "Images/../journal.sqlite") }
        }
    }

    /// Foundation drops `/private` only from paths that exist, so an existing `Images/` and a new file under it once disagreed.
    @Test func imageLibraryWorksUnderPrivateAndSymlinkedFolders() throws {
        let fm = FileManager.default
        let real = URL(filePath: "/private/tmp/journal-tests-\(UUID().uuidString)", directoryHint: .isDirectory)
        let link = URL(filePath: "/tmp/journal-tests-link-\(UUID().uuidString)")
        try fm.createDirectory(at: real, withIntermediateDirectories: true)
        try fm.createSymbolicLink(at: link, withDestinationURL: real)
        defer { try? fm.removeItem(at: link); try? fm.removeItem(at: real) }
        let photo = real.appending(path: "page.jpg")
        try Data("synthetic page".utf8).write(to: photo)

        for folder in [real, link] {
            let images = ImageLibrary(location: LibraryLocation(folder: folder.appending(path: "Journal-\(folder == real ? "real" : "link")")))
            for _ in 0..<2 { // the second import runs with Images/ already present
                let name = try images.importFile(photo)
                #expect(try Data(contentsOf: images.url(for: name)) == Data("synthetic page".utf8), "\(folder.path)")
            }
            let crop = try images.importCrop(pngData: Data("synthetic crop".utf8))
            #expect(try Data(contentsOf: images.cropURL(for: crop)) == Data("synthetic crop".utf8))
            #expect(throws: CocoaError.self) { try images.url(for: "Images/../journal.sqlite") }
            #expect(throws: CocoaError.self) { try images.url(for: "Images") }
            #expect(throws: CocoaError.self) { try images.cropURL(for: "../Images/a.jpg") }
        }
    }

    @Test func cropsAreSavedUnderCropsAndStayInside() async throws {
        try await withTempDir { dir in
            let library = LibraryLocation(folder: dir.appending(path: "Journal"))
            let images = ImageLibrary(location: library)
            let png = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3])

            let id = try images.importCrop(pngData: png)
            #expect(id.hasSuffix(".png") && !id.contains("/"))
            let url = try images.cropURL(for: id)
            #expect(url.deletingLastPathComponent().standardizedFileURL == library.crops.standardizedFileURL)
            #expect(try Data(contentsOf: url) == png)
            for escape in ["../journal.sqlite", "../Images/a.jpg", "a/../../../x.png", ""] {
                #expect(throws: CocoaError.self) { try images.cropURL(for: escape) }
            }
        }
    }

    @Test func archiveIsAnOpenableLibrary() async throws {
        try await withTempDir { dir in
            let library = LibraryLocation(folder: dir.appending(path: "Journal"))
            let store = try SQLiteStore(url: library.database)
            let photo = dir.appending(path: "page.jpg")
            try Data("synthetic page".utf8).write(to: photo)
            let name = try ImageLibrary(location: library).importFile(photo)
            let crop = try ImageLibrary(location: library).importCrop(pngData: Data("synthetic crop".utf8))
            let page = PageRecord(order: 1, imageFile: name, status: .reviewed, transcript: "· Mend the net")
            try await store.save(page)
            try await store.saveWordBoxes([WordBox(text: "Mend", rect: NormalizedRect(x: 0.1, y: 0.1, width: 0.1, height: 0.05), line: 0)], for: page.id)

            let archive = dir.appending(path: "Journal Archive")
            try await store.archive(library: library, to: archive)
            #expect(try permissions(archive) == 0o700)
            #expect(try permissions(LibraryLocation(folder: archive).database) == 0o600)

            let copy = try SQLiteStore(url: LibraryLocation(folder: archive).database)
            #expect(try await copy.pages() == [page])
            #expect(try await copy.wordBoxes(for: page.id).count == 1)
            let copied = ImageLibrary(location: LibraryLocation(folder: archive))
            #expect(try Data(contentsOf: copied.url(for: name)) == Data("synthetic page".utf8))
            #expect(try Data(contentsOf: copied.cropURL(for: crop)) == Data("synthetic crop".utf8))
            await #expect(throws: (any Error).self) { try await store.archive(library: library, to: archive) }
        }
    }
}

/// The permission bits of a file or folder.
private func permissions(_ url: URL) throws -> Int {
    (try FileManager.default.attributesOfItem(atPath: url.path)[.posixPermissions] as? Int ?? -1) & 0o777
}
