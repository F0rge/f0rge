import Foundation
import Testing
@testable import JournalCore

struct KeychainTests {
    @Test func roundTrip() throws {
        let keychain = Keychain(service: "com.f0rge.journal.test.\(UUID().uuidString)")
        defer { try? keychain.delete(account: "provider") }
        #expect(try keychain.read(account: "provider") == nil)
        try keychain.save("  first-test-value \n", account: "provider")
        #expect(try keychain.read(account: "provider") == "first-test-value")
        try keychain.save("second-test-value", account: "provider")
        #expect(try keychain.read(account: "provider") == "second-test-value")
        try keychain.delete(account: "provider")
        #expect(try keychain.read(account: "provider") == nil)
        try keychain.delete(account: "provider")
        #expect(throws: KeychainError.self) { try keychain.save("   ", account: "provider") }
    }
}
