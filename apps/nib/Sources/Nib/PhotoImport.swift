import CoreGraphics
import Foundation
import ImageIO
import NibCore
import UniformTypeIdentifiers

/// Photo → page crops in the library, and the image cuts readers and signifiers need. Runs off the main actor;
/// the original photo is only ever read.
enum PhotoImport {
    /// One imported photo: its original in the library (nil when originals are not kept) and its page crops, left page first.
    struct Result: Sendable {
        var original: String?
        var pages: [String]
        var quarterTurns: Int
        /// Where a spread was cut, as a fraction of the upright width; nil for a single page.
        var split: Double?
    }

    /// Copies the photo into the library, turns it upright and cuts a spread into two pages
    /// (`Images/<photo>-1.jpg`, `-2.jpg`) at full resolution.
    static func run(_ source: URL, library: ImageLibrary, keepOriginal: Bool) throws -> Result {
        // Header only: a file that is no photo is turned away by its own name, before it is copied.
        guard let header = CGImageSourceCreateWithURL(source as CFURL, nil), CGImageSourceCopyPropertiesAtIndex(header, 0, nil) != nil else {
            throw ReaderFailure("Not a photo Nib can open.")
        }
        let original = try library.importFile(source)
        do {
            let image = try PageImaging.load(try library.url(for: original))
            let turns = PageImaging.suggestedQuarterTurns(image)
            let upright = PageImaging.rotated(image, quarterTurns: turns)
            let split = PageImaging.looksLikeSpread(upright) ? PageImaging.gutter(upright) : nil
            let pages = try writePages(upright, split: split, original: original, library: library)
            if !keepOriginal { try library.delete(original) }
            return Result(original: keepOriginal ? original : nil, pages: pages, quarterTurns: turns, split: split)
        } catch {
            try? library.delete(original)
            throw error
        }
    }

    /// Write to fresh paths. A failed cut or store transaction must leave both old files usable.
    static func resplit(original: String, quarterTurns: Int, from previous: Double, to split: Double, library: ImageLibrary) throws -> [String] {
        let upright = PageImaging.rotated(try PageImaging.load(try library.url(for: original)), quarterTurns: quarterTurns)
        let width = Double(upright.width)
        guard (previous * width).rounded() != (split * width).rounded() else { return [] }
        return try writePages(upright, split: split, original: "Images/\(UUID().uuidString).jpg", library: library)
    }

    /// The upright original, small, for the Adjust Split sheet.
    static func preview(original: String, quarterTurns: Int, library: ImageLibrary) throws -> Data {
        try PageImaging.jpeg(PageImaging.rotated(try PageImaging.load(try library.url(for: original), maxEdge: 1400), quarterTurns: quarterTurns))
    }

    private static func writePages(_ image: CGImage, split: Double?, original: String, library: ImageLibrary) throws -> [String] {
        let parts = split.map { let s = PageImaging.split(image, at: $0); return [s.left, s.right] } ?? [image]
        let base = (original as NSString).deletingPathExtension
        var files: [String] = []
        do {
            for (i, part) in parts.enumerated() {
                let name = "\(base)-\(i + 1).jpg"
                try PageImaging.jpeg(part).write(to: try library.url(for: name), options: .atomic)
                files.append(name)
            }
            return files
        } catch {
            for file in files { try? library.delete(file) }
            throw error
        }
    }

    /// A grounded mark box with half its size of paper around it, for a signifier example crop.
    static func markCrop(_ mark: NormalizedRect) -> NormalizedRect {
        let x = max(0, mark.x - mark.width / 2), y = max(0, mark.y - mark.height / 2)
        return NormalizedRect(x: x, y: y, width: min(1, mark.x + mark.width * 1.5) - x, height: min(1, mark.y + mark.height * 1.5) - y)
    }

    /// `rect` (normalized, top-left origin) cut from the page image as PNG, for a signifier example crop.
    static func cropPNG(_ image: URL, rect: NormalizedRect) throws -> Data {
        let cg = try PageImaging.load(image)
        let w = Double(cg.width), h = Double(cg.height)
        let r = CGRect(x: rect.x * w, y: rect.y * h, width: rect.width * w, height: rect.height * h).integral
            .intersection(CGRect(x: 0, y: 0, width: w, height: h))
        guard !r.isEmpty, let cut = cg.cropping(to: r) else { throw ReaderFailure("Nothing to crop") }
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil) else { throw ReaderFailure("PNG encoder unavailable") }
        CGImageDestinationAddImage(dest, cut, nil)
        guard CGImageDestinationFinalize(dest) else { throw ReaderFailure("Could not encode PNG") }
        return data as Data
    }
}
