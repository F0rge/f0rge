import Testing
@testable import NibCore

struct ReaderPickTests {
    let fallbacks = ["codex", "claude", "openRouter"]

    func pick(_ main: String, _ second: String?, up: Set<String>) -> (main: String, second: String?)? {
        ReaderPick.choose(main: main, second: second, fallbacks: fallbacks, available: up.contains)
    }

    @Test func chosenReadersWhenAvailable() {
        let p = pick("claude", "ollama", up: ["claude", "codex", "ollama"])
        #expect(p?.main == "claude" && p?.second == "ollama")
    }

    @Test func mainFallsBackToTheNextAvailable() {
        let p = pick("claude", nil, up: ["codex"])
        #expect(p?.main == "codex" && p?.second == nil)
    }

    @Test func secondNeverRepeatsTheMainActuallyUsed() {
        // Claude is signed out, so Codex reads as main; the chosen second (Codex) moves on to the next one.
        let p = pick("claude", "codex", up: ["codex", "openRouter"])
        #expect(p?.main == "codex" && p?.second == "openRouter")
        #expect(pick("claude", "codex", up: ["codex"])?.second == nil)
    }

    @Test func localModelOnlyWhenChosen() {
        #expect(pick("claude", nil, up: ["ollama"]) == nil)
        let p = pick("claude", "ollama", up: ["ollama"])
        #expect(p?.main == "ollama" && p?.second == nil)
    }

    @Test func secondReaderOffStaysOff() {
        #expect(pick("claude", nil, up: ["claude", "codex"])?.second == nil)
    }

    @Test func noReaderAvailable() {
        #expect(pick("claude", "ollama", up: []) == nil)
    }
}
