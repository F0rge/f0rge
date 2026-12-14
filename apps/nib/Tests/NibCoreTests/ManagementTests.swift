import Foundation
import NibCore
import Testing

@Suite struct ManagementTests {
    @Test(arguments: StoreKind.allCases) func removingANotebookKeepsSharedPhotosAndDayNotes(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let other = try await store.createNotebook(name: "Travel")
            let left = PageRecord(order: 1, imageFile: "Images/left.jpg", status: .reviewed,
                                  transcript: "02/11/2026\n- Harbour", sourceImage: "Images/spread.jpg")
            let waiting = PageRecord(order: 2, imageFile: "Images/waiting.jpg", sourceImage: "Images/original.jpg",
                                     prep: PagePrep(file: "Images/waiting-prepared.jpg", steps: [], outcome: .done("Legible")))
            let right = PageRecord(notebookID: other.id, order: 3, imageFile: "Images/right.jpg", status: .reviewed,
                                   transcript: "03/11/2026\n- Ferry", sourceImage: "Images/spread.jpg")
            for page in [left, waiting, right] {
                try await store.save(page)
                try await store.save(Comment(anchor: .line(page: page.id, line: 0), text: "Check"))
                try await store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "Test"))
                try await store.save(CorrectionRecord(pageID: page.id, line: 0, tokens: 0..<1, mainReading: "a", final: "b", resolution: .typed))
            }
            let day = Comment(anchor: .day(JournalDate(year: 2026, month: 11, day: 2), notebookID: Notebook.defaultID), text: "Windy")
            try await store.save(day)
            try await store.replaceDays(JournalDocument.days(from: [left, waiting, right], profile: .default))

            let removed = try await store.removeFromLibrary(notebookID: Notebook.defaultID, expectedPages: [left.id, waiting.id])
            #expect(removed.unusedImages == [left.imageFile, waiting.imageFile, "Images/original.jpg", "Images/waiting-prepared.jpg"])
            #expect(removed.notebooks == [other])
            let reopened = kind == .sqlite ? try kind.make(in: dir) : store
            #expect(try await reopened.notebooks() == [other])
            #expect(try await reopened.pages() == [right])
            #expect(try await reopened.days() == JournalDocument.days(from: [right], profile: .default))
            #expect(try await reopened.comments().map(\.anchor) == [.line(page: right.id, line: 0), day.anchor])
            #expect(try await reopened.corrections().map(\.pageID) == [right.id])
            #expect(try await reopened.readerOutputs(for: left.id).isEmpty)
            #expect(try await reopened.readerOutputs(for: waiting.id).isEmpty)
            #expect(try await reopened.readerOutputs(for: right.id).count == 1)

            let last = try await reopened.removeFromLibrary(notebookID: nil, expectedPages: [right.id])
            #expect(last.unusedImages == [right.imageFile, "Images/spread.jpg"])
            #expect(last.notebooks == [other])
            #expect(try await reopened.days().isEmpty)
            #expect(try await reopened.comments() == [day])
        }
    }

    @Test(arguments: StoreKind.allCases) func pageRemovalProtectsBothKindsOfImageReference(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let first = PageRecord(order: 1, imageFile: "Images/a.jpg", sourceImage: "Images/b.jpg")
            let second = PageRecord(order: 2, imageFile: "Images/b.jpg", sourceImage: "Images/a.jpg")
            try await store.save(first)
            try await store.save(second)
            let result = try await store.removeFromLibrary(notebookID: nil, expectedPages: [first.id])
            #expect(result.unusedImages.isEmpty)
            #expect(try await store.pages() == [second])
        }
    }

    @Test(arguments: StoreKind.allCases) func deletingLastNotebookLeavesAnImportTarget(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let result = try await store.removeFromLibrary(notebookID: Notebook.defaultID, expectedPages: [])
            #expect(result.unusedImages.isEmpty)
            #expect(result.notebooks.map(\.name) == ["Notebook 1"])
            let replacement = try #require(result.notebooks.first)
            #expect(replacement.id != Notebook.defaultID)
            #expect(try await store.notebooks() == result.notebooks)
            let page = PageRecord(notebookID: replacement.id, order: 1, imageFile: "Images/new.jpg")
            try await store.save(page)
            #expect(try await store.pages() == [page])
        }
    }

    @Test(arguments: StoreKind.allCases) func staleConfirmationsCannotRemoveDifferentPages(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let first = PageRecord(order: 1, imageFile: "Images/1.jpg")
            let extra = PageRecord(order: 2, imageFile: "Images/2.jpg")
            try await store.save(first)
            try await store.save(extra)
            let notebooks = try await store.notebooks()
            let attempts: [(UUID?, Set<PageID>)] = [
                (Notebook.defaultID, [first.id]), (Notebook.defaultID, [first.id, UUID()]), (UUID(), []),
                (nil, []), (nil, [UUID()]), (nil, [first.id, extra.id]),
            ]
            for (notebook, pages) in attempts {
                await #expect(throws: PageOrderError.staleOrder) {
                    try await store.removeFromLibrary(notebookID: notebook, expectedPages: pages)
                }
            }
            #expect(try await store.notebooks() == notebooks)
            #expect(try await store.pages() == [first, extra])
        }
    }

    @Test(arguments: StoreKind.allCases) func moveAppendsAndRetainsPageData(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let travel = try await store.createNotebook(name: "Travel")
            let page = PageRecord(order: 1, imageFile: "Images/1.jpg", status: .reviewed, transcript: "- Walked", sourceImage: "Images/shared.jpg")
            let other = PageRecord(notebookID: travel.id, order: 7, imageFile: "Images/2.jpg", status: .reviewed, transcript: "02/11/2026\n- Station")
            try await store.save(page)
            try await store.save(other)
            let note = Comment(anchor: .line(page: page.id, line: 0), text: "Sunny")
            try await store.save(note)
            let output = ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "Test")
            try await store.save(output)

            let moved = try await store.movePage(id: page.id, from: Notebook.defaultID, to: travel.id)
            var expected = page
            expected.notebookID = travel.id
            expected.order = 8
            #expect(moved == expected)
            for (from, to) in [(Notebook.defaultID, travel.id), (travel.id, travel.id), (travel.id, UUID())] {
                await #expect(throws: PageOrderError.staleOrder) {
                    try await store.movePage(id: page.id, from: from, to: to)
                }
            }
            let reopened = kind == .sqlite ? try kind.make(in: dir) : store
            #expect(try await reopened.pages() == [other, expected])
            #expect(try await reopened.days() == JournalDocument.days(from: [other, expected], profile: .default))
            #expect(try await reopened.comments() == [note])
            #expect(try await reopened.readerOutputs(for: page.id) == [output])
        }
    }
}
