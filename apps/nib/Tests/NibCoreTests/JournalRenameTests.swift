import Foundation
@testable import NibCore
import Testing

@Suite struct JournalRenameTests {
    let parent = FileManager.default.temporaryDirectory.appending(path: "nib-rename-\(UUID().uuidString)", directoryHint: .isDirectory)
    var old: URL { parent.appending(path: "Journal") }
    var new: URL { parent.appending(path: "Nib") }

    func make(_ folder: URL, marker: String) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data(marker.utf8).write(to: folder.appending(path: "journal.sqlite"))
    }

    func marker(_ folder: URL) throws -> String {
        String(decoding: try Data(contentsOf: folder.appending(path: "journal.sqlite")), as: UTF8.self)
    }

    @Test func movesWhenOnlyOldExists() throws {
        defer { try? FileManager.default.removeItem(at: parent) }
        try make(old, marker: "old")
        #expect(try JournalRename.moveLibrary(in: parent))
        #expect(try marker(new) == "old")
        #expect(!FileManager.default.fileExists(atPath: old.path))
    }

    @Test func leavesBothWhenNewExists() throws {
        defer { try? FileManager.default.removeItem(at: parent) }
        try make(old, marker: "old")
        try make(new, marker: "new")
        #expect(try !JournalRename.moveLibrary(in: parent))
        #expect(try marker(old) == "old")
        #expect(try marker(new) == "new")
    }

    @Test func noOpWhenNeitherExists() throws {
        defer { try? FileManager.default.removeItem(at: parent) }
        try FileManager.default.createDirectory(at: parent, withIntermediateDirectories: true)
        #expect(try !JournalRename.moveLibrary(in: parent))
        #expect(!FileManager.default.fileExists(atPath: new.path))
    }

    @Test func copiesSettingsOnceKeepingNewValues() {
        let d = UserDefaults.standard, oldDomain = "nib-test-old-\(UUID().uuidString)", newDomain = "nib-test-new-\(UUID().uuidString)"
        defer { d.removePersistentDomain(forName: oldDomain); d.removePersistentDomain(forName: newDomain) }
        d.setPersistentDomain(["reader.main": "codex", "reader.second": "none"], forName: oldDomain)
        d.setPersistentDomain(["reader.second": "ollama"], forName: newDomain)
        #expect(JournalRename.copySettings(into: newDomain, from: oldDomain, defaults: d))
        let copied = d.persistentDomain(forName: newDomain) ?? [:]
        #expect(copied["reader.main"] as? String == "codex")
        #expect(copied["reader.second"] as? String == "ollama")
        #expect(d.persistentDomain(forName: oldDomain) != nil)
        d.setPersistentDomain(copied.merging(["reader.main": "claude"]) { $1 }, forName: newDomain)
        #expect(!JournalRename.copySettings(into: newDomain, from: oldDomain, defaults: d))
        #expect(d.persistentDomain(forName: newDomain)?["reader.main"] as? String == "claude")
    }
}
