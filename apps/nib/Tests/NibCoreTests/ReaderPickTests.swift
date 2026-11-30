import Testing
@testable import NibCore

struct ReaderPickTests {
    let fallbacks = ["codex", "claude", "openRouter"]

    func pick(_ main: String, _ second: String?, up: Set<String>) -> (main: String, second: String?)? {
        ReaderPick.choose(main: main, second: second, fallbacks: fallbacks, available: up.contains, isLocal: { $0.hasPrefix("ollama") })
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

    @Test func aLocalReaderNeverFallsBackToTheCloud() {
        // Main chosen local: pages never leave the Mac because Ollama is down.
        #expect(pick("ollama", nil, up: ["claude", "codex", "openRouter"]) == nil)
        #expect(pick("ollama", "claude", up: ["claude"]) == nil, "not even to the chosen cloud second")
        let local = pick("ollama", "ollama-b", up: ["ollama-b", "claude"])
        #expect(local?.main == "ollama-b" && local?.second == nil, "another chosen local model is fine")
        // Second chosen local: it waits for a local model too.
        let p = pick("claude", "ollama", up: ["claude", "codex"])
        #expect(p?.main == "claude" && p?.second == nil)
        // A cloud reader may still fall back to a local one that was chosen.
        #expect(pick("claude", "ollama", up: ["ollama"])?.main == "ollama")
        let both = pick("ollama", "codex", up: ["ollama", "claude"])
        #expect(both?.main == "ollama" && both?.second == "claude", "a cloud second still falls back among cloud readers")
    }

    @Test func secondReaderOffStaysOff() {
        #expect(pick("claude", nil, up: ["claude", "codex"])?.second == nil)
    }

    @Test func noReaderAvailable() {
        #expect(pick("claude", "ollama", up: []) == nil)
    }
}
