import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers
import Vision

/// Photo → page crops. The stored original file is only ever read; every result is a new image.
public enum PageImaging {
    /// Decodes a HEIC/JPEG/PNG upright (EXIF orientation applied), optionally scaled so its long edge is at most `maxEdge`.
    public static func load(_ url: URL, maxEdge: Int? = nil) throws -> CGImage {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
              let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = props[kCGImagePropertyPixelWidth] as? Int, let height = props[kCGImagePropertyPixelHeight] as? Int
        else { throw ReaderFailure("Not an image: \(url.lastPathComponent)") }
        let edge = min(max(width, height), maxEdge ?? .max)
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: edge,
            kCGImageSourceShouldCacheImmediately: true,
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
            throw ReaderFailure("Could not decode \(url.lastPathComponent)")
        }
        return image
    }

    /// Turns the image clockwise by `quarterTurns` × 90°.
    public static func rotated(_ image: CGImage, quarterTurns: Int) -> CGImage {
        let turns = ((quarterTurns % 4) + 4) % 4
        guard turns != 0 else { return image }
        let w = image.width, h = image.height
        let (nw, nh) = turns == 2 ? (w, h) : (h, w)
        guard let ctx = bitmap(width: nw, height: nh) else { return image }
        ctx.translateBy(x: CGFloat(nw) / 2, y: CGFloat(nh) / 2)
        ctx.rotate(by: -CGFloat(turns) * .pi / 2) // negative = clockwise in Core Graphics' y-up space
        ctx.draw(image, in: CGRect(x: -CGFloat(w) / 2, y: -CGFloat(h) / 2, width: CGFloat(w), height: CGFloat(h)))
        return ctx.makeImage() ?? image
    }

    /// Clockwise quarter turns that make the text upright, for sideways or upside-down photos.
    // ponytail: one accurate Vision pass on a ~1000 px copy (about 0.2 s). Accurate recognition reads rotated text
    // and its corner points give each line's reading direction; the summed direction picks the turn.
    // A page with almost no text gives no signal (returns 0); the manual rotate covers that.
    public static func suggestedQuarterTurns(_ image: CGImage) -> Int {
        let small = scaled(image, maxEdge: 1000)
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = false
        try? VNImageRequestHandler(cgImage: small).perform([request])
        var dx = 0.0, dy = 0.0 // Vision space: normalized, y up
        for line in request.results ?? [] {
            dx += Double(line.topRight.x - line.topLeft.x) * Double(small.width)
            dy += Double(line.topRight.y - line.topLeft.y) * Double(small.height)
        }
        if abs(dx) >= abs(dy) { return dx >= 0 ? 0 : 2 }
        return dy < 0 ? 3 : 1 // text running down the page was turned clockwise
    }

    /// A landscape photo is probably an open spread.
    public static func looksLikeSpread(_ image: CGImage) -> Bool { Double(image.width) > 1.2 * Double(image.height) }

    /// Suggested split as a fraction of the width: the darkest column in the middle 30 % (the gutter's shadow).
    // ponytail: column-mean luminance on a 400 px wide grey copy. A bright gutter or a dark middle drawing fools it;
    // the split is adjustable in the UI.
    public static func gutter(_ image: CGImage) -> Double {
        let w = 400, h = max(1, Int(Double(image.height) * 400 / Double(max(1, image.width))))
        var pixels = [UInt8](repeating: 0, count: w * h)
        let drawn = pixels.withUnsafeMutableBytes { buf -> Bool in
            guard let ctx = CGContext(data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w,
                                      space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
            else { return false }
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
            return true
        }
        guard drawn else { return 0.5 }
        let column = (0..<w).map { x in (0..<h).reduce(0) { $0 + Int(pixels[$1 * w + x]) } }
        let lo = Int(Double(w) * 0.35), hi = Int(Double(w) * 0.65)
        let smooth = { (x: Int) in (x - 2...x + 2).reduce(0) { $0 + column[min(max($1, 0), w - 1)] } }
        let darkest = (lo...hi).min { smooth($0) < smooth($1) } ?? w / 2
        return (Double(darkest) + 0.5) / Double(w)
    }

    /// Left and right pages, split at `fraction` of the width (clamped to 0.1...0.9).
    public static func split(_ image: CGImage, at fraction: Double = 0.5) -> (left: CGImage, right: CGImage) {
        let x = Int((Double(image.width) * min(max(fraction, 0.1), 0.9)).rounded())
        let left = image.cropping(to: CGRect(x: 0, y: 0, width: x, height: image.height)) ?? image
        let right = image.cropping(to: CGRect(x: x, y: 0, width: image.width - x, height: image.height)) ?? image
        return (left, right)
    }

    /// The copy readers get: long edge at most `maxEdge`, JPEG with no Exif or XMP block.
    public static func readerJPEG(_ image: CGImage, maxEdge: Int = 2000, quality: Double = 0.85) throws -> Data {
        try withoutAPP1(jpeg(scaled(image, maxEdge: maxEdge), quality: quality))
    }

    /// The JPEG without its APP1 segments (Exif, XMP). A decoded `CGImage` carries no metadata, but ImageIO still writes
    /// a small Exif block (colour space, pixel size); the ICC profile is in APP2 and stays.
    static func withoutAPP1(_ data: Data) -> Data {
        let b = [UInt8](data)
        guard b.count > 4, b[0] == 0xFF, b[1] == 0xD8 else { return data }
        var out: [UInt8] = [0xFF, 0xD8]
        var i = 2
        while i + 4 <= b.count, b[i] == 0xFF, b[i + 1] != 0xDA { // up to start-of-scan; the rest is image data
            let end = i + 2 + (Int(b[i + 2]) << 8 | Int(b[i + 3]))
            guard end > i + 3, end <= b.count else { return data }
            if b[i + 1] != 0xE1 { out += b[i..<end] }
            i = end
        }
        return Data(out + b[i...])
    }

    public static func jpeg(_ image: CGImage, quality: Double = 0.9) throws -> Data {
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil) else {
            throw ReaderFailure("JPEG encoder unavailable")
        }
        CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { throw ReaderFailure("Could not encode JPEG") }
        return data as Data
    }

    static func scaled(_ image: CGImage, maxEdge: Int) -> CGImage {
        let long = max(image.width, image.height)
        guard long > maxEdge else { return image }
        let s = Double(maxEdge) / Double(long)
        let w = max(1, Int(Double(image.width) * s)), h = max(1, Int(Double(image.height) * s))
        guard let ctx = bitmap(width: w, height: h) else { return image }
        ctx.interpolationQuality = .high
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        return ctx.makeImage() ?? image
    }

    private static func bitmap(width: Int, height: Int) -> CGContext? {
        CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                  space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    }
}
