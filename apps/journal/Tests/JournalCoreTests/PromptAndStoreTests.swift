import Foundation
import JournalCore
import Testing

@Suite struct PromptTests {
    @Test func promptCarriesProfileGlossaryAndExamples() {
        let profile = JournalProfile.default
        let example = ParsedPage(parsing: "02/02/2026\n· Mend the net\nPage 9", profile: profile)
        let prompt = ReaderPrompt.build(
            profile: profile,
            glossary: [
                GlossaryEntry(term: "Brindle Works", kind: .project, note: "the workshop"),
                GlossaryEntry(term: "11", kind: .quirk, misreads: ["77", "17"]),
            ],
            examples: [example])

        #expect(prompt.contains("DD/MM/YYYY"))
        #expect(prompt.contains("△  Reflection (note)"))
        #expect(prompt.contains(">  Moved (task, moved)"))
        #expect(prompt.contains("¿"))
        #expect(prompt.contains("[?]"))
        #expect(prompt.contains("- Brindle Works (project). the workshop"))
        #expect(prompt.contains("- 11 can look like 77 or 17"))
        #expect(prompt.contains("--- Example 1 ---\n02/02/2026\n· Mend the net\nPage 9"))
    }
}

@Suite struct InMemoryStoreTests {
    @Test func storeKeepsLatestOutputPerRoleAndSupportsUndo() async throws {
        let store: any PageStore = InMemoryPageStore()
        let page = PageRecord(order: 1, imageFile: "pages/0001.jpg")
        try await store.save(page)
        try await store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "old"))
        try await store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "new"))
        try await store.save(ReaderOutput(pageID: page.id, role: .second, readerName: "B", text: "other"))
        #expect(try await store.readerOutputs(for: page.id).map(\.text).sorted() == ["new", "other"])

        let c = CorrectionRecord(pageID: page.id, line: 0, tokens: 0..<1, mainReading: "a", final: "b", resolution: .typed)
        try await store.save(c)
        try await store.deleteCorrection(id: c.id)
        #expect(try await store.corrections().isEmpty)
        #expect(try await store.profile() == .default)
    }
}
