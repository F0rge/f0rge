import CoreGraphics
import CoreImage
import CoreImage.CIFilterBuiltins
import Foundation
import Vision

/// One setting per tool, folded from steps in order: a later step of the same kind replaces an earlier one, and `rotate`
/// turns an earlier outline with the page, so `corners` is always in the frame of the turned crop. Values are clamped to
/// 0...1; 0 is off.
public struct PrepSettings: Sendable, Hashable {
    /// Clockwise quarter turns of the page crop, 0...3.
    public var quarterTurns = 0
    public var corners: Quad?
    public var evenLight = 0.0
    public var inkContrast = 0.0
    public var sharpen = 0.0

    public init(_ steps: some Sequence<PrepStep>) {
        let unit = { (v: Double) in min(max(v, 0), 1) }
        for step in steps {
            switch step.tool {
            case .rotate(let turns):
                let new = ((turns % 4) + 4) % 4
                corners = corners?.turned(new - quarterTurns)
                quarterTurns = new
            case .corners(let q): corners = q
            case .evenLight(let v): evenLight = unit(v)
            case .inkContrast(let v): inkContrast = unit(v)
            case .sharpen(let v): sharpen = unit(v)
            }
        }
    }
}

/// Renders prepared pages with Core Image, in a fixed order: rotate, corners, even light, ink contrast, sharpen.
/// Nothing is ever binarized: vision-model readers can do worse on thresholded pages.
public enum PrepImaging {
    /// Long edge of the prepared file.
    public static let maxEdge = 3000

    /// The page crop after `steps`, long edge at most `maxEdge`. For a round's thumbnail, pass `steps.prefix(k)` and a small
    /// `maxEdge`: the crop is scaled down first, and every filter size is a fraction of the output's long edge, so it looks
    /// like the full render.
    public static func render(_ crop: CGImage, _ steps: some Sequence<PrepStep>, maxEdge: Int = PrepImaging.maxEdge) -> CGImage {
        let s = PrepSettings(steps)
        let source = PageImaging.rotated(PageImaging.scaled(crop, maxEdge: 2 * maxEdge), quarterTurns: s.quarterTurns)
        var image = CIImage(cgImage: source)
        if let q = s.corners { image = straightened(image, q) }
        image = fitted(image, maxEdge: maxEdge)
        if s.evenLight > 0 { image = evenLight(image, s.evenLight) }
        if s.inkContrast > 0 {
            // ponytail: a plain power curve; paper at 1 and ink at 0 stay put, mid-tones darken. 1 → power 2.5.
            let f = CIFilter.gammaAdjust()
            f.inputImage = image
            f.power = Float(1 + 1.5 * s.inkContrast)
            image = f.outputImage ?? image
        }
        if s.sharpen > 0 {
            let f = CIFilter.unsharpMask()
            f.inputImage = image.clampedToExtent()
            // ponytail: ~1.8 px at 3000, about a pen stroke's edge; wider radii put visible halos round thin strokes.
            f.radius = Float(0.0006 * long(image))
            f.intensity = Float(s.sharpen)
            image = f.outputImage?.cropped(to: image.extent) ?? image
        }
        return context.createCGImage(image, from: image.extent, format: .RGBA8, colorSpace: sRGB) ?? source
    }

    /// The prepared file: the crop at `url` after `steps`, as JPEG (quality 0.95: readers re-encode it once more).
    public static func preparedJPEG(crop url: URL, _ steps: [PrepStep]) throws -> Data {
        try PageImaging.jpeg(render(try PageImaging.load(url), steps), quality: 0.95)
    }

    /// The page's outline in `image`, from Vision's document segmentation, or nil when no plausible page is found or the page
    /// already fills the frame.
    // ponytail: confidence >= 0.7 (blank paper comes back as the whole frame at ~0.54 on synthetic tests), area >= 0.25 and
    // convex (`Quad.isPlausiblePage`). Thresholds come from synthetic pages only; calibrate on real notebook photos.
    public static func outline(_ image: CGImage) -> Quad? {
        let request = VNDetectDocumentSegmentationRequest()
        try? VNImageRequestHandler(cgImage: PageImaging.scaled(image, maxEdge: 1024)).perform([request])
        guard let o = request.results?.max(by: { $0.confidence < $1.confidence }), o.confidence >= 0.7 else { return nil }
        let p = { (v: CGPoint) in NormalizedPoint(x: Double(v.x), y: 1 - Double(v.y)) } // Vision: y up
        let q = Quad(topLeft: p(o.topLeft), topRight: p(o.topRight), bottomRight: p(o.bottomRight), bottomLeft: p(o.bottomLeft))
        return q.isPlausiblePage && !q.fillsFrame ? q : nil
    }

    /// `image` with `quad` drawn on it, and ticks every tenth along the edges: the reference image the model sets corners on.
    public static func outlined(_ image: CGImage, _ quad: Quad?) -> CGImage {
        let w = CGFloat(image.width), h = CGFloat(image.height), line = max(2, 0.004 * max(w, h))
        guard let ctx = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return image }
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        ctx.setStrokeColor(CGColor(srgbRed: 1, green: 0, blue: 0.8, alpha: 1))
        ctx.setLineWidth(line)
        for i in 1...9 {
            let t = CGFloat(i) / 10, tick = (i == 5 ? 3 : 1.5) * line * 4
            ctx.strokeLineSegments(between: [CGPoint(x: t * w, y: 0), CGPoint(x: t * w, y: tick),
                                             CGPoint(x: t * w, y: h), CGPoint(x: t * w, y: h - tick),
                                             CGPoint(x: 0, y: t * h), CGPoint(x: tick, y: t * h),
                                             CGPoint(x: w, y: t * h), CGPoint(x: w - tick, y: t * h)])
        }
        if let quad {
            let points = quad.points.map { CGPoint(x: $0.x * w, y: (1 - $0.y) * h) } // CG: y up
            ctx.addLines(between: points)
            ctx.closePath()
            ctx.strokePath()
            for p in points { ctx.strokeEllipse(in: CGRect(x: p.x - 4 * line, y: p.y - 4 * line, width: 8 * line, height: 8 * line)) }
        }
        return ctx.makeImage() ?? image
    }

    // MARK: - Filters

    /// The quad (normalized, top-left origin) straightened to fill the output.
    static func straightened(_ image: CIImage, _ q: Quad) -> CIImage {
        let e = image.extent
        let p = { (n: NormalizedPoint) in CGPoint(x: e.minX + n.x * e.width, y: e.minY + (1 - n.y) * e.height) } // CI: y up
        let f = CIFilter.perspectiveCorrection()
        f.inputImage = image
        f.topLeft = p(q.topLeft)
        f.topRight = p(q.topRight)
        f.bottomRight = p(q.bottomRight)
        f.bottomLeft = p(q.bottomLeft)
        return f.outputImage ?? image
    }

    /// Scaled (Lanczos) so the long edge is at most `maxEdge`, with its origin at zero and a whole-pixel size.
    static func fitted(_ image: CIImage, maxEdge: Int) -> CIImage {
        let moved = image.transformed(by: CGAffineTransform(translationX: -image.extent.minX, y: -image.extent.minY))
        let scale = min(1, Double(maxEdge) / long(moved))
        var out = moved.clampedToExtent()
        if scale < 1 {
            let f = CIFilter.lanczosScaleTransform()
            f.inputImage = out
            f.scale = Float(scale)
            f.aspectRatio = 1
            out = f.outputImage ?? out
        }
        let size = { (v: CGFloat) in max(1, (v * scale).rounded()) }
        return out.cropped(to: CGRect(x: 0, y: 0, width: size(moved.extent.width), height: size(moved.extent.height)))
    }

    /// Divides out the paper's light: the background is the image with ink removed (a max filter on a small copy, which keeps
    /// the paper between strokes and lines) then blurred wide. Per channel, so a colour cast on the paper goes too while
    /// coloured pens and highlighters keep their colour; then mixed with the original by `strength`.
    // ponytail: max radius 2% and blur 4% of the long edge, on a copy of at most 400 px. On synthetic pages a highlighter
    // band up to ~7% of the long edge keeps its colour, and ink keeps its darkness; a filled-in area much wider is taken
    // for shadow and lightened (17%: nearly white). The two fractions are the knobs if that shows up on real pages.
    static func evenLight(_ image: CIImage, _ strength: Double) -> CIImage {
        let extent = image.extent, small = min(400, long(image)), scale = small / long(image)
        let down = CIFilter.lanczosScaleTransform()
        down.inputImage = image.clampedToExtent()
        down.scale = Float(scale)
        down.aspectRatio = 1
        let noInk = CIFilter.morphologyMaximum()
        noInk.inputImage = down.outputImage
        noInk.radius = Float(0.02 * small)
        let blur = CIFilter.gaussianBlur()
        blur.inputImage = noInk.outputImage?.clampedToExtent()
        blur.radius = Float(0.04 * small)
        guard let smallBackground = blur.outputImage else { return image }
        let background = smallBackground.clampedToExtent().transformed(by: CGAffineTransform(scaleX: 1 / scale, y: 1 / scale))
            .cropped(to: extent)

        let divide = CIFilter.divideBlendMode() // background ÷ input (checked: 0.4 ÷ 0.8 gives 0.5 in linear light)
        divide.inputImage = background
        divide.backgroundImage = image
        let clamp = CIFilter.colorClamp()
        clamp.inputImage = divide.outputImage
        clamp.minComponents = CIVector(x: 0, y: 0, z: 0, w: 0)
        clamp.maxComponents = CIVector(x: 1, y: 1, z: 1, w: 1)
        let mix = CIFilter.dissolveTransition()
        mix.inputImage = image
        mix.targetImage = clamp.outputImage
        mix.time = Float(strength)
        return mix.outputImage?.cropped(to: extent) ?? image
    }

    private static func long(_ image: CIImage) -> Double { Double(max(image.extent.width, image.extent.height)) }

    private static let sRGB = CGColorSpace(name: CGColorSpace.sRGB)!
    /// Shared: a CIContext is thread-safe and costly to create.
    private static let context = CIContext(options: [.cacheIntermediates: false])
}

extension Quad {
    /// Top-left, top-right, bottom-right, bottom-left.
    public var points: [NormalizedPoint] { [topLeft, topRight, bottomRight, bottomLeft] }

    /// Four points in any order, as a quad: sorted clockwise around their centre, starting from the one nearest the top-left.
    public init(any points: [NormalizedPoint]) {
        precondition(points.count == 4)
        let cx = points.map(\.x).reduce(0, +) / 4, cy = points.map(\.y).reduce(0, +) / 4
        let around = points.sorted { atan2($0.y - cy, $0.x - cx) < atan2($1.y - cy, $1.x - cx) } // y down: clockwise
        let start = around.indices.min { around[$0].x + around[$0].y < around[$1].x + around[$1].y }!
        let p = (0..<4).map { around[(start + $0) % 4] }
        self.init(topLeft: p[0], topRight: p[1], bottomRight: p[2], bottomLeft: p[3])
    }

    /// The same paper after the image is turned clockwise by `quarterTurns` × 90° ((x, y) → (1 − y, x) per turn), re-sorted
    /// so its corners are named for the new frame.
    public func turned(_ quarterTurns: Int) -> Quad {
        let turns = ((quarterTurns % 4) + 4) % 4
        guard turns != 0 else { return self }
        var p = points
        for _ in 0..<turns { p = p.map { NormalizedPoint(x: 1 - $0.y, y: $0.x) } }
        return Quad(any: p)
    }

    /// Fraction of the image inside the quad.
    public var area: Double {
        let p = points
        return abs((0..<4).reduce(0.0) { $0 + p[$1].x * p[($1 + 1) % 4].y - p[($1 + 1) % 4].x * p[$1].y }) / 2
    }

    /// Strictly convex with the corners in order (clockwise on screen).
    public var isConvex: Bool {
        let p = points
        return (0..<4).allSatisfy { i in
            let a = p[i], b = p[(i + 1) % 4], c = p[(i + 2) % 4]
            return (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x) > 0
        }
    }

    /// Inside the image, convex and at least a quarter of it: what a page in a page crop looks like.
    // ponytail: 0.25 area floor; a page crop is one page, so a smaller outline is a card, a sticker or a wrong guess.
    public var isPlausiblePage: Bool {
        points.allSatisfy { (0...1).contains($0.x) && (0...1).contains($0.y) } && isConvex && area >= 0.25
    }

    /// Every corner within 2% of the frame's: straightening would change nothing worth a resample.
    var fillsFrame: Bool {
        let frame = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        return zip(points, frame).allSatisfy { abs($0.x - $1.0) <= 0.02 && abs($0.y - $1.1) <= 0.02 }
    }
}
