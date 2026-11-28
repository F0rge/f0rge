import CoreGraphics
import CoreText
import Foundation
import ImageIO
@testable import JournalCore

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

    static func temporaryFile(_ name: String) -> URL {
        FileManager.default.temporaryDirectory.appending(path: "journal-test-\(UUID().uuidString)-\(name)")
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
