import Foundation
import NibCore
import Testing

@Suite struct PageMoveTests {
    func library(travel: UUID = UUID()) -> [PageRecord] {
        [
            PageRecord(order: 1, imageFile: "a", status: .reviewed),
            PageRecord(order: 2, imageFile: "b", status: .toReview),
            PageRecord(notebookID: travel, order: 3, imageFile: "c", status: .reviewed),
            PageRecord(order: 4, imageFile: "d", status: .reviewed),
            PageRecord(order: 5, imageFile: "e", status: .reviewed),
        ]
    }

    @Test func movingPutsThePageBeforeOrAfterTheTarget() throws {
        let pages = library()
        let (a, d, e) = (pages[0].id, pages[3].id, pages[4].id)
        let later = try #require(PageMove.moving(a, relativeTo: e, after: true, in: pages))
        #expect(later.expected == [a, d, e])
        #expect(later.ordered == [d, e, a])
        let earlier = try #require(PageMove.moving(e, relativeTo: a, after: false, in: pages))
        #expect(earlier.ordered == [e, a, d])
        // No change, another notebook, a page not reviewed, itself: no move.
        #expect(PageMove.moving(a, relativeTo: d, after: false, in: pages) == nil)
        #expect(PageMove.moving(a, relativeTo: pages[2].id, after: true, in: pages) == nil)
        #expect(PageMove.moving(pages[1].id, relativeTo: e, after: true, in: pages) == nil)
        #expect(PageMove.moving(a, relativeTo: a, after: true, in: pages) == nil)
    }

    /// The reviewed pages swap slots; other pages and notebooks keep theirs; the list stays in page order.
    @Test func appliedSwapsReviewedSlotsOnly() throws {
        let pages = library()
        let move = try #require(PageMove.moving(pages[0].id, relativeTo: pages[4].id, after: true, in: pages))
        let moved = try move.applied(to: pages)
        #expect(moved.map(\.imageFile) == ["d", "b", "c", "e", "a"])
        #expect(moved.map(\.order) == [1, 2, 3, 4, 5])
        #expect(try move.inverse.applied(to: moved) == pages)
        // A move worked out on an older order is stale.
        #expect(throws: PageOrderError.staleOrder) { try move.applied(to: moved) }
    }

    /// Two quick moves, each computed from the order after the one before, then undo and redo, with every store
    /// write queued in the order the moves were made: the store ends where memory is at each step.
    @Test(arguments: StoreKind.allCases) func queuedMovesAndUndoMatchTheStore(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let travel = try await store.createNotebook(name: "Travel")
            var memory = library(travel: travel.id)
            for p in memory { try await store.save(p) }
            #expect(try await store.pages() == memory)
            let ids = memory.map(\.id)
            let first = try #require(PageMove.moving(ids[0], relativeTo: ids[4], after: true, in: memory))
            memory = try first.applied(to: memory)
            let second = try #require(PageMove.moving(ids[4], relativeTo: ids[3], after: false, in: memory))
            memory = try second.applied(to: memory)
            var undo = [first, second]
            for move in [first, second] {
                try await store.reorderReviewedPages(notebookID: move.notebookID, expected: move.expected, ordered: move.ordered)
            }
            #expect(try await store.pages() == memory)
            // ⌘Z twice, then ⌘⇧Z once.
            var redo: [PageMove] = []
            for _ in 0..<2 {
                let move = undo.removeLast().inverse
                memory = try move.applied(to: memory)
                try await store.reorderReviewedPages(notebookID: move.notebookID, expected: move.expected, ordered: move.ordered)
                redo.append(move.inverse)
            }
            #expect(memory.map(\.imageFile) == ["a", "b", "c", "d", "e"])
            #expect(try await store.pages() == memory)
            let again = redo.removeLast()
            memory = try again.applied(to: memory)
            try await store.reorderReviewedPages(notebookID: again.notebookID, expected: again.expected, ordered: again.ordered)
            #expect(try await store.pages() == memory)
            #expect(memory.map(\.imageFile) == ["d", "b", "c", "e", "a"])
        }
    }
}
