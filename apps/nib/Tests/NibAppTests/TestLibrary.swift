import Foundation
@testable import Nib
import NibCore

/// A fresh on-disk library, with no account probes, network calls or real photos.
@MainActor
struct TestLibrary {
    let location: LibraryLocation
    let store: SQLiteStore

    init() throws {
        location = LibraryLocation(folder: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory))
        store = try SQLiteStore(url: location.database)
    }

    func remove() throws { try FileManager.default.removeItem(at: location.folder) }

    func open(reader: (any Reader)? = nil) async throws -> AppModel {
        let services = AppServices(store: try SQLiteStore(url: location.database), location: location, locator: { nil }, readers: { _ in
            reader.map { Readers(main: $0, second: nil, mainProvider: .codex, secondProvider: nil) }
        })
        let model = AppModel { services }
        await model.reload()
        await model.prepareTask?.value
        await model.readingTask?.value
        return model
    }
}
