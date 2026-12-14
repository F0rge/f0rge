import Darwin
import Foundation

/// Where the library lives: `journal.sqlite`, `Images/` and `Crops/` in one folder.
public struct LibraryLocation: Sendable, Hashable {
    public var folder: URL

    public init(folder: URL) {
        self.folder = folder
    }

    /// `~/Library/Application Support/Nib/`.
    public static var `default`: LibraryLocation {
        LibraryLocation(folder: URL.applicationSupportDirectory.appending(path: "Nib", directoryHint: .isDirectory))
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

    /// `base/name`, refused unless it lies strictly inside `folder`.
    // ponytail: lexical `.`/`..` handling on both paths. `standardizedFileURL` drops `/private` only from paths that exist,
    // so an existing folder and a new file under it disagreed. A symlink inside the library is followed as before.
    private static func resolve(_ name: String, in base: URL, under folder: URL) throws -> URL {
        func components(_ path: String) -> [Substring] {
            path.split(separator: "/").reduce(into: []) { parts, part in
                switch part {
                case ".": break
                case "..": _ = parts.popLast()
                default: parts.append(part)
                }
            }
        }
        let candidate = components(base.path + "/" + name), root = components(folder.path)
        guard candidate.count > root.count, candidate.starts(with: root) else {
            throw CocoaError(.fileReadInvalidFileName, userInfo: [NSFilePathErrorKey: name])
        }
        return URL(filePath: "/" + candidate.joined(separator: "/"))
    }

    /// Delete one direct child only. Pin the Images directory without following a symlink.
    /// unlinkat never recurses into a directory or follows the final link to its target.
    public func delete(_ name: String) throws {
        let prefix = "Images/"
        let file = String(name.dropFirst(prefix.count))
        guard name.hasPrefix(prefix), !file.isEmpty, file != ".", file != "..",
              !file.utf8.contains(0), !file.utf8.contains(UInt8(ascii: "/")) else {
            throw CocoaError(.fileReadInvalidFileName)
        }
        let directory = open(location.images.path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
        guard directory >= 0 else {
            if errno == ENOENT { return }
            throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
        }
        defer { close(directory) }
        if unlinkat(directory, file, 0) != 0, errno != ENOENT {
            throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
        }
    }
}

/// One-time carry-over from the app's former name, Journal (bundle id `com.f0rge.journal`).
// ponytail: no Keychain carry-over; no items were ever stored under the `com.f0rge.journal` service.
public enum JournalRename {
    public struct MoveError: LocalizedError {
        public var underlying: any Error
        public var errorDescription: String? {
            "The Journal library could not be moved to Nib (\(underlying.localizedDescription)). Both folders are in ~/Library/Application Support."
        }
    }

    /// Renames `parent/Journal` to `parent/Nib` when only the old folder exists. Never merges or deletes.
    /// Throws rather than letting the store create an empty `Nib` that would hide the old library on later launches.
    @discardableResult
    public static func moveLibrary(in parent: URL) throws -> Bool {
        let fm = FileManager.default
        let old = parent.appending(path: "Journal", directoryHint: .isDirectory)
        let new = parent.appending(path: "Nib", directoryHint: .isDirectory)
        guard !fm.fileExists(atPath: new.path), fm.fileExists(atPath: old.path) else { return false }
        do {
            try fm.moveItem(at: old, to: new)
        } catch {
            throw MoveError(underlying: error)
        }
        return true
    }

    static let copiedKey = "copiedJournalSettings"

    /// Copies the old defaults domain into `domain` once, keeping any value already set there. The old domain stays.
    // ponytail: a marker key rather than "new domain is empty": AppKit writes window frames before the library loads.
    @discardableResult
    public static func copySettings(into domain: String, from old: String = "com.f0rge.journal", defaults: UserDefaults = .standard) -> Bool {
        let current = defaults.persistentDomain(forName: domain) ?? [:]
        guard current[copiedKey] == nil, let previous = defaults.persistentDomain(forName: old) else { return false }
        var merged = previous.merging(current) { _, kept in kept }
        merged[copiedKey] = true
        defaults.setPersistentDomain(merged, forName: domain)
        return true
    }
}
