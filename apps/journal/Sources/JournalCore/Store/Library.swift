import Foundation

/// Where the library lives: `journal.sqlite`, `Images/` and `Crops/` in one folder.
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
    /// Signifier example crops.
    public var crops: URL { folder.appending(path: "Crops", directoryHint: .isDirectory) }

    /// Bytes allocated on disk for the whole folder (database, WAL, images and crops), for Settings › Storage.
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
/// Folders it creates, the library folder included when it does not exist yet, are owner-only (0700).
public struct ImageLibrary: Sendable {
    public var location: LibraryLocation

    public init(location: LibraryLocation) {
        self.location = location
    }

    /// Copies the file byte for byte under a new, stable name and returns that name. The original is left alone.
    public func importFile(_ source: URL) throws -> String {
        try FileManager.default.createDirectory(at: location.images, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let ext = source.pathExtension.lowercased()
        let name = "Images/" + UUID().uuidString + (ext.isEmpty ? "" : ".\(ext)")
        try FileManager.default.copyItem(at: source, to: try url(for: name))
        return name
    }

    public func url(for name: String) throws -> URL {
        try Self.resolve(name, in: location.folder, under: location.images)
    }

    /// Saves a signifier example crop as `Crops/<UUID>.png` and returns the file name (`<UUID>.png`),
    /// which is what `Signifier.exampleCropIDs` stores.
    public func importCrop(pngData: Data) throws -> String {
        try FileManager.default.createDirectory(at: location.crops, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let id = UUID().uuidString + ".png"
        try pngData.write(to: try cropURL(for: id), options: .withoutOverwriting)
        return id
    }

    /// The file for a crop ID; refuses an ID that resolves outside `Crops/`.
    public func cropURL(for id: String) throws -> URL {
        try Self.resolve(id, in: location.crops, under: location.crops)
    }

    private static func resolve(_ name: String, in base: URL, under folder: URL) throws -> URL {
        let url = base.appending(path: name).standardizedFileURL
        guard url.path.hasPrefix(folder.standardizedFileURL.path + "/") else {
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
