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
            #expect(try await reopened.pages().map(\.id) == [page.id])

            let db = try Database(url: url)
            #expect(try db.query("PRAGMA user_version") { $0.int(0) } == [Schema.latestVersion])
            #expect(try db.query("PRAGMA journal_mode") { $0.text(0) } == ["wal"])
        }
    }

    @Test func refusesANewerSchema() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            try Database(url: url).execute("PRAGMA user_version = \(Schema.latestVersion + 1)")
            #expect(throws: SQLiteError.self) { try SQLiteStore(url: url) }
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

    @Test func rejectsChildrenOfAMissingPage() async throws {
        try await withTempDir { dir in
            let store = try SQLiteStore(url: dir.appending(path: "journal.sqlite"))
            await #expect(throws: SQLiteError.self) {
                try await store.save(ReaderOutput(pageID: UUID(), role: .main, readerName: "A", text: "t"))
            }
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

    @Test func archiveIsAnOpenableLibrary() async throws {
        try await withTempDir { dir in
            let library = LibraryLocation(folder: dir.appending(path: "Journal"))
            let store = try SQLiteStore(url: library.database)
            let photo = dir.appending(path: "page.jpg")
            try Data("synthetic page".utf8).write(to: photo)
            let name = try ImageLibrary(location: library).importFile(photo)
            let page = PageRecord(order: 1, imageFile: name, status: .reviewed, transcript: "· Mend the net")
            try await store.save(page)
            try await store.saveWordBoxes([WordBox(text: "Mend", rect: NormalizedRect(x: 0.1, y: 0.1, width: 0.1, height: 0.05), line: 0)], for: page.id)

            let archive = dir.appending(path: "Journal Archive")
            try await store.archive(library: library, to: archive)

            let copy = try SQLiteStore(url: LibraryLocation(folder: archive).database)
            #expect(try await copy.pages() == [page])
            #expect(try await copy.wordBoxes(for: page.id).count == 1)
            #expect(try Data(contentsOf: ImageLibrary(location: LibraryLocation(folder: archive)).url(for: name)) == Data("synthetic page".utf8))
            await #expect(throws: (any Error).self) { try await store.archive(library: library, to: archive) }
        }
    }
}
