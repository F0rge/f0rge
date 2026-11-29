import CoreGraphics
import CoreText
import Foundation
import ImageIO
@testable import NibCore

/// Invented test images drawn with Core Graphics. No real journal content.
enum Synthetic {
    static func canvas(_ width: Int, _ height: Int, fill: CGColor = CGColor(gray: 1, alpha: 1)) -> CGContext {
        let ctx = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.setFillColor(fill)
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
        return ctx
    }

    /// Black Helvetica text, one string per line, from the top.
    static func page(_ lines: [String], width: Int = 1400, height: Int = 1000, fontSize: CGFloat = 64) -> CGImage {
        let ctx = canvas(width, height)
        let font = CTFontCreateWithName("Helvetica" as CFString, fontSize, nil)
        let attrs: [NSAttributedString.Key: Any] = [
            NSAttributedString.Key(kCTFontAttributeName as String): font,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): CGColor(gray: 0, alpha: 1),
        ]
        for (i, text) in lines.enumerated() {
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attrs))
            ctx.textPosition = CGPoint(x: 80, y: CGFloat(height) - 80 - fontSize * 1.8 * CGFloat(i + 1))
            CTLineDraw(line, ctx)
        }
        return ctx.makeImage()!
    }

    /// "Handwriting" as dark letter blocks: one array of word lengths (in letters) per row, 80 px apart, words 40 px
    /// apart, letters 14×36 px with 4 px between them. Optionally faint bleed-through blocks between the rows and a
    /// dark dot grid, and the facing page's line ends at the left edge, offset half a row, past a blank gutter
    /// (writing then starts at x = 140). Returns the image and each word's rect in pixels (top-left origin).
    static func inkPage(_ rows: [[Int]], ghost: Bool = false, dots: Bool = false, facing: Bool = false, width: Int = 900,
                        height: Int = 1200) -> (image: CGImage, words: [[CGRect]]) {
        let ctx = canvas(width, height)
        let flip = { (r: CGRect) in CGRect(x: r.minX, y: CGFloat(height) - r.maxY, width: r.width, height: r.height) }
        if dots {
            ctx.setFillColor(CGColor(gray: 0.3, alpha: 1))
            for y in stride(from: 12, to: height - 12, by: 25) { for x in stride(from: 12, to: width - 12, by: 25) { ctx.fill(flip(CGRect(x: x, y: y, width: 3, height: 3))) } }
        }
        if ghost {
            ctx.setFillColor(CGColor(gray: 0.82, alpha: 1))
            for i in rows.indices { for x in stride(from: 120, to: 620, by: 18) { ctx.fill(flip(CGRect(x: x, y: 100 + i * 80 + 42, width: 14, height: 30))) } }
        }
        ctx.setFillColor(CGColor(gray: 0.1, alpha: 1))
        if facing {
            for i in 0...rows.count { for x in [6, 24, 42] { ctx.fill(flip(CGRect(x: x, y: 60 + i * 80, width: 14, height: 36))) } }
        }
        var words: [[CGRect]] = []
        for (i, row) in rows.enumerated() {
            var x = facing ? 140 : 80, line: [CGRect] = []
            for letters in row {
                for k in 0..<letters { ctx.fill(flip(CGRect(x: x + k * 18, y: 100 + i * 80, width: 14, height: 36))) }
                line.append(CGRect(x: x, y: 100 + i * 80, width: letters * 18 - 4, height: 36))
                x += letters * 18 - 4 + 40
            }
            words.append(line)
        }
        return (ctx.makeImage()!, words)
    }

    static func temporaryFile(_ name: String) -> URL {
        FileManager.default.temporaryDirectory.appending(path: "nib-test-\(UUID().uuidString)-\(name)")
    }

    static func writeJPEG(_ image: CGImage, orientation: Int? = nil) throws -> URL {
        let url = temporaryFile("page.jpg")
        let dest = CGImageDestinationCreateWithURL(url as CFURL, "public.jpeg" as CFString, 1, nil)!
        var props: [CFString: Any] = [kCGImageDestinationLossyCompressionQuality: 0.9]
        if let orientation { props[kCGImagePropertyOrientation] = orientation }
        CGImageDestinationAddImage(dest, image, props as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { throw ReaderFailure("encode") }
        return url
    }

    /// A 3000×1500 JPEG carrying EXIF, TIFF and GPS metadata, like a phone photo. The location is invented.
    static func writePhotoWithLocation() throws -> URL {
        let url = temporaryFile("photo.jpg")
        let dest = CGImageDestinationCreateWithURL(url as CFURL, "public.jpeg" as CFString, 1, nil)!
        let props: [CFString: Any] = [
            kCGImagePropertyGPSDictionary: [kCGImagePropertyGPSLatitude: 12.5, kCGImagePropertyGPSLatitudeRef: "N",
                                            kCGImagePropertyGPSLongitude: 3.25, kCGImagePropertyGPSLongitudeRef: "E"],
            kCGImagePropertyExifDictionary: [kCGImagePropertyExifDateTimeOriginal: "2026:01:02 03:04:05",
                                             kCGImagePropertyExifUserComment: "synthetic"],
            kCGImagePropertyTIFFDictionary: [kCGImagePropertyTIFFMake: "Synthetic Camera"],
        ]
        CGImageDestinationAddImage(dest, page(["Water the plants"], width: 3000, height: 1500, fontSize: 120), props as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { throw ReaderFailure("encode") }
        return url
    }

    /// The image's metadata dictionaries (GPS, Exif, TIFF present?) and its long edge.
    static func inspect(_ data: Data) -> (gps: Bool, exif: Bool, tiff: Bool, longEdge: Int)? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let w = props[kCGImagePropertyPixelWidth] as? Int, let h = props[kCGImagePropertyPixelHeight] as? Int else { return nil }
        return (props[kCGImagePropertyGPSDictionary] != nil, props[kCGImagePropertyExifDictionary] != nil,
                props[kCGImagePropertyTIFFDictionary] != nil, max(w, h))
    }

    static func remove(_ urls: URL...) { urls.forEach { try? FileManager.default.removeItem(at: $0) } }

    /// RGBA at (x, y) with a top-left origin.
    static func pixel(_ image: CGImage, _ x: Int, _ y: Int) -> (r: UInt8, g: UInt8, b: UInt8) {
        let w = image.width, h = image.height
        var buf = [UInt8](repeating: 0, count: w * h * 4)
        buf.withUnsafeMutableBytes { raw in
            let ctx = CGContext(data: raw.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        }
        let i = (y * w + x) * 4
        return (buf[i], buf[i + 1], buf[i + 2])
    }
}
