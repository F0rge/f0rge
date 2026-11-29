import Foundation

/// What every reader sends instead of the stored files: upright JPEG copies, long edge at most 2000 px, with no
/// EXIF, GPS or other metadata (only pixels are re-encoded). Also turns HEIC, which the Claude API rejects, into JPEG.
enum ReaderImages {
    static let maxEdge = 2000

    /// Runs `body` in a fresh private scratch directory holding the copies of `image` then `attachments`, in order.
    /// The directory and the copies are deleted afterwards.
    static func withCopies<T>(of image: URL, _ attachments: [URL],
                              _ body: (_ directory: URL, _ images: [URL]) async throws -> T) async throws -> T {
        try await CLIRunner.withScratchDirectory { dir in
            let copies = try ([image] + attachments).enumerated().map { i, url in
                let copy = dir.appending(path: "image-\(i).jpg")
                try CLIRunner.writePrivate(PageImaging.readerJPEG(PageImaging.load(url, maxEdge: maxEdge), maxEdge: maxEdge), to: copy)
                return copy
            }
            return try await body(dir, copies)
        }
    }
}
