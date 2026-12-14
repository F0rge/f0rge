import Foundation
@testable import Nib
import NibCore
import Testing

struct ReaderPrivacyTests {
    @Test func switchingProvidersRequiresSeparateConsent() throws {
        let suite = "NibTests.\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(Provider.claude.rawValue, forKey: ReaderSettings.main)
        defaults.set(true, forKey: ReaderSettings.claudeFallback)
        let codexOnly: (Provider) -> Bool = { $0 == .codex }

        #expect(ReaderSettings.readers(defaults: defaults, available: codexOnly) == nil)
        defaults.set(true, forKey: ReaderSettings.allowFallback)
        #expect(ReaderSettings.readers(defaults: defaults, available: codexOnly)?.mainProvider == .codex)
        defaults.set(Provider.ollama.rawValue, forKey: ReaderSettings.main)
        #expect(ReaderSettings.readers(defaults: defaults, available: codexOnly) == nil)
    }

    @Test func openRouterRequiresAModelAsWellAsAnAccount() throws {
        let suite = "NibTests.\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(Provider.claude.rawValue, forKey: ReaderSettings.main)
        defaults.set(Provider.openRouter.rawValue, forKey: ReaderSettings.second)
        let both: (Provider) -> Bool = { $0 == .openRouter || $0 == .claude }

        #expect(ReaderSettings.readers(defaults: defaults, available: both)?.secondProvider == nil)
        defaults.set("example/model", forKey: ReaderSettings.openRouterModel(.second))
        #expect(ReaderSettings.readers(defaults: defaults, available: both)?.secondProvider == .openRouter)
    }
}
