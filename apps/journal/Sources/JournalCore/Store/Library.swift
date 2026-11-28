import Foundation

/// Where the library lives: `journal.sqlite` and `Images/` in one folder.
public struct LibraryLocation: Sendable, Hashable {
    public var folder: URL

    public init(folder: URL) {
        self.folder = folder
    }

    /// `~/Library/Application Support/Journal/`.
    public static var `default`: LibraryLocation {
        LibraryLocation(folder: URL.applicationSupportDirectory.appending(path: "Journal", directoryHint: .isDirectory))
    }

    public var database: URL { folder.appending(path: "journal.sqlite") }
    public var images: URL { folder.appending(path: "Images", directoryHint: .isDirectory) }

    /// Bytes allocated on disk for the whole folder (database, WAL and images), for Settings › Storage.
    public func sizeOnDisk() throws -> Int {
        let keys: Set<URLResourceKey> = [.totalFileAllocatedSizeKey, .isRegularFileKey]
        guard let files = FileManager.default.enumerator(at: folder, includingPropertiesForKeys: Array(keys)) else { return 0 }
        var total = 0
        for case let url as URL in files {
            let values = try url.resourceValues(forKeys: keys)
            if values.isRegularFile == true { total += values.totalFileAllocatedSize ?? 0 }
        }
        return total
    }
}

/// Page photos inside the library. Names are relative to the library folder (`Images/<UUID>.jpg`),
/// which is what `PageRecord.imageFile` stores.
public struct ImageLibrary: Sendable {
    public var location: LibraryLocation

    public init(location: LibraryLocation) {
        self.location = location
    }

    /// Copies the file byte for byte under a new, stable name and returns that name. The original is left alone.
    public func importFile(_ source: URL) throws -> String {
        try FileManager.default.createDirectory(at: location.images, withIntermediateDirectories: true)
        let ext = source.pathExtension.lowercased()
        let name = "Images/" + UUID().uuidString + (ext.isEmpty ? "" : ".\(ext)")
        try FileManager.default.copyItem(at: source, to: try url(for: name))
        return name
    }

    public func url(for name: String) throws -> URL {
        let url = location.folder.appending(path: name).standardizedFileURL
        guard url.path.hasPrefix(location.images.standardizedFileURL.path + "/") else {
            throw CocoaError(.fileReadInvalidFileName, userInfo: [NSFilePathErrorKey: name])
        }
        return url
    }

    /// Removes the file; a missing file is not an error.
    public func delete(_ name: String) throws {
        do {
            try FileManager.default.removeItem(at: try url(for: name))
        } catch CocoaError.fileNoSuchFile {}
    }
}
