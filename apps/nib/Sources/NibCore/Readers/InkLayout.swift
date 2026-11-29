import Accelerate
import CoreGraphics
import Foundation

/// Pen strokes found from the page photo itself, for lines Vision could not read: rows of handwriting and the
/// words in a row. Faint bleed-through, the dot grid and anything touching the crop's edge are dropped first.
public struct InkLayout: Sendable {
    public let width: Int, height: Int
    /// true where a pen stroke is, row-major from the top-left.
    public let ink: [Bool]

    /// A row of handwriting, in working pixels: its vertical extent, the height where it is densest, its ink's horizontal extent.
    public struct Row: Sendable, Hashable {
        public var top, bottom, peak, left, right: Int
    }

    /// What the ink says about one transcript line: its row, and a box per token when the word gaps are clear.
    public struct Line: Sendable, Hashable {
        public var band: NormalizedRect
        public var tokens: [NormalizedRect]?
    }

    /// Pixels darker than this fraction of the paper around them are ink. Measured on a real page: pen strokes
    /// sit at 0.1–0.6 of the paper, dot grid and bleed-through at 0.65–0.9.
    static let inkLevel: Float = 0.6
    /// The page is measured at this long edge.
    static let workingEdge = 1600

    public init(width: Int, height: Int, ink: [Bool]) {
        self.width = width
        self.height = height
        self.ink = ink
    }

    public init(image: CGImage) {
        let (w, h, level) = Self.relativeLevel(image)
        self.init(width: w, height: h, ink: Self.onlyThisPage(Self.withoutSpecksAndEdges(level.map { $0 < Self.inkLevel }, width: w, height: h), width: w))
    }

    /// The mask with the facing page's text removed. A page crop can catch the other page beside the gutter; its
    /// lines would join this page's rows. Columns split into blocks at ink-free strips over 1 % of the width wide
    /// (measured on a real page: the gutter strip 1.3 %, strips inside the writing 0.2–0.6 %); the block with most ink is
    /// this page's text. When ink reaches a side of the crop (within 2 % of the width) beyond that block, the facing
    /// page is there: everything past the widest strip between them (the gutter) goes. A narrower strip, like the one
    /// after a column of marks, stays. No ink at a side, no cut.
    static func onlyThisPage(_ mask: [Bool], width w: Int) -> [Bool] {
        guard w > 0, !mask.isEmpty else { return mask }
        let h = mask.count / w
        var columns = [Int](repeating: 0, count: w)
        for y in 0..<h { for x in 0..<w where mask[y * w + x] { columns[x] += 1 } }
        let empty = max(1, h / 500) // a column with a few stray pixels is still a gutter
        var blocks: [(range: ClosedRange<Int>, ink: Int)] = []
        var x = 0
        while x < w {
            guard columns[x] > empty else { x += 1; continue }
            let start = x
            while x < w, columns[x] > empty { x += 1 }
            let ink = columns[start..<x].reduce(0, +)
            // Strips under 1 % of the width are gaps between letters or words that line up down the page.
            if let last = blocks.last, start - last.range.upperBound <= w / 100 {
                blocks[blocks.count - 1] = (last.range.lowerBound...(x - 1), last.ink + ink)
            } else {
                blocks.append((start...(x - 1), ink))
            }
        }
        guard let main = blocks.indices.max(by: { blocks[$0].ink < blocks[$1].ink }) else { return mask }
        let side = max(1, w / 50)
        // The gutter: the widest strip between the facing page's edge block and the main block (strip i follows block i).
        func strip(_ i: Int) -> Int { blocks[i + 1].range.lowerBound - blocks[i].range.upperBound }
        func gutter(_ between: ClosedRange<Int>) -> Int { between.dropLast().max { strip($0) < strip($1) }! }
        var left = 0, right = w - 1
        if main > 0, blocks[0].range.lowerBound <= side { left = blocks[gutter(0...main)].range.upperBound + 1 }
        if main < blocks.count - 1, blocks[blocks.count - 1].range.upperBound >= w - 1 - side {
            right = blocks[gutter(main...(blocks.count - 1)) + 1].range.lowerBound - 1
        }
        guard left > 0 || right < w - 1 else { return mask }
        var out = mask
        for y in 0..<h { for x in 0..<w where x < left || x > right { out[y * w + x] = false } }
        return out
    }

    // MARK: - Transcript lines

    /// The ink row and word boxes of each transcript line, where the page's rows can be matched to its lines;
    /// nil elsewhere. Lines Vision placed (`visionBands`) are fixed points: the rows between two of them map to the
    /// lines between them only when the counts are equal, and likewise above the first and below the last
    /// (counting only rows that are not cut off by a gap wider than a few rows, like a page number).
    /// Word boxes must also agree with any words Vision boxed on that line.
    public func lines(page: ParsedPage, visionBands: [NormalizedRect?], tokenBoxes: [[NormalizedRect?]]) -> [Line?] {
        let rows = rows()
        var anchors: [(line: Int, row: Int)] = []
        for (l, band) in visionBands.enumerated() {
            guard let band else { continue }
            let y = Int((band.y + band.height / 2) * Double(height))
            guard let r = rows.firstIndex(where: { $0.top <= y && y <= $0.bottom }), r > (anchors.last?.row ?? -1) else { continue }
            anchors.append((l, r))
        }
        let map = Self.mapRows(lineCount: page.lines.count, rows: rows, anchors: anchors)
        return page.lines.indices.map { l in
            guard let r = map[l] else { return nil }
            let row = rows[r], line = page.lines[l]
            // The line's marks lead the row, unless the speck filter took them (a bullet "·" is dot-sized). A split
            // counting them is kept only when each piece it drops is mark-sized, else a pen lift inside a word could
            // stand in for a missing bullet and shift every word box one word left.
            let marks = (line.signifier == nil ? 0 : 1) + line.modifiers.count
            var pieces: [ClosedRange<Int>]?
            if marks > 0, let split = words(in: row, count: line.tokens.count + marks),
               split.prefix(marks).allSatisfy({ $0.count <= row.bottom - row.top + 1 }) {
                pieces = Array(split.suffix(line.tokens.count))
            } else {
                pieces = words(in: row, count: line.tokens.count)
            }
            var tokens = pieces.map { $0.map { rect(x: $0, row: row) } }
            // A word Vision boxed must sit in its own ink word, else the split is off.
            if let t = tokens, zip(t, tokenBoxes[l]).contains(where: { ink, vision in
                vision.map { v in !(ink.x...(ink.x + ink.width)).contains(v.x + v.width / 2) } ?? false
            }) { tokens = nil }
            return Line(band: rect(x: row.left...row.right, row: row), tokens: tokens)
        }
    }

    /// Transcript line → row index. Anchors are (line, row) pairs in increasing order of both.
    /// A stretch holding a row over 1.6× the typical height is not mapped: two lines merged into one row there could
    /// cancel out a line wrapped onto two rows elsewhere and leave the counts equal but every line between them off by one.
    static func mapRows(lineCount: Int, rows: [Row], anchors: [(line: Int, row: Int)]) -> [Int?] {
        var out = [Int?](repeating: nil, count: lineCount)
        guard !rows.isEmpty else { return out }
        let typical = Double(rows.map { $0.bottom - $0.top }.sorted()[rows.count / 2])
        func even(_ r: ClosedRange<Int>) -> Bool { rows[r].allSatisfy { Double($0.bottom - $0.top) <= 1.6 * typical } }
        guard let first = anchors.first, let last = anchors.last else {
            return rows.count == lineCount && even(0...(rows.count - 1)) ? rows.indices.map { $0 } : out
        }
        for a in anchors { out[a.line] = a.row }
        for (a, b) in zip(anchors, anchors.dropFirst()) where b.row - a.row == b.line - a.line && even(a.row...b.row) {
            for k in 0..<(b.line - a.line) { out[a.line + k] = a.row + k }
        }
        let gap = 2.5 * typical
        var top = first.row
        while top > 0, Double(rows[top].top - rows[top - 1].bottom) <= gap { top -= 1 }
        if first.row - top == first.line, even(top...first.row) { for k in 0..<first.line { out[k] = top + k } }
        var bottom = last.row
        while bottom < rows.count - 1, Double(rows[bottom + 1].top - rows[bottom].bottom) <= gap { bottom += 1 }
        if bottom - last.row == lineCount - 1 - last.line, even(last.row...bottom) {
            for k in 0..<(lineCount - last.line) { out[last.line + k] = last.row + k }
        }
        return out
    }

    // MARK: - Rows and words

    /// Rows of handwriting, top to bottom: peaks of the smoothed horizontal ink profile, kept apart by a clear
    /// valley, cut at the lowest point between neighbours.
    public func rows() -> [Row] {
        var profile = [Double](repeating: 0, count: height)
        for y in 0..<height { for x in 0..<width where ink[y * width + x] { profile[y] += 1 } }
        let k = max(1, height / 200)
        let smooth = (0..<height).map { y in profile[max(0, y - k)...min(height - 1, y + k)].reduce(0, +) / Double(2 * k + 1) }
        let minDistance = max(3, height * 12 / 1000)
        var peaks: [Int] = []
        for y in (1..<max(1, height - 1)).filter({ smooth[$0] > 0 && smooth[$0] >= smooth[$0 - 1] && smooth[$0] > smooth[$0 + 1] })
            .sorted(by: { smooth[$0] > smooth[$1] }) where peaks.allSatisfy({ abs($0 - y) >= minDistance }) {
            peaks.append(y)
        }
        peaks.sort()
        // Neighbouring peaks without a clear valley between them are one row (ascenders, a tall capital).
        var merged = true
        while merged {
            merged = false
            for i in peaks.indices.dropLast() {
                let a = peaks[i], b = peaks[i + 1]
                if smooth[a...b].min()! > 0.5 * min(smooth[a], smooth[b]) {
                    peaks.remove(at: smooth[a] < smooth[b] ? i : i + 1)
                    merged = true
                    break
                }
            }
        }
        guard !peaks.isEmpty else { return [] }
        let typical = peaks.map { smooth[$0] }.sorted()[peaks.count / 2]
        peaks.removeAll { smooth[$0] < 0.15 * typical }
        return peaks.indices.compactMap { i in
            let p = peaks[i]
            let lo = i > 0 ? (peaks[i - 1]...p).min { smooth[$0] < smooth[$1] }! : 0
            let hi = i < peaks.count - 1 ? (p...peaks[i + 1]).min { smooth[$0] < smooth[$1] }! : height - 1
            var top = p, bottom = p
            while top > lo, smooth[top - 1] > 0.05 * smooth[p] { top -= 1 }
            while bottom < hi, smooth[bottom + 1] > 0.05 * smooth[p] { bottom += 1 }
            let columns = (0..<width).filter { x in (top...bottom).contains { ink[$0 * width + x] } }
            guard let left = columns.first, let right = columns.last else { return nil }
            return Row(top: top, bottom: bottom, peak: p, left: left, right: right)
        }
    }

    /// The row's ink cut into `count` words at its widest gaps, as column ranges; nil unless those gaps clearly
    /// stand out: each at least 1.5× any gap left inside a word, none left inside a word as wide as a word gap, and
    /// each at least 0.15 of the row's height. When every gap is cut there is no gap inside a word to compare with,
    /// so each cut must then be a quarter of the row's height, wider than a pen lift: on a real page, gaps inside
    /// words measured 0.02–0.16 of the row height and word gaps 0.27–0.85.
    // ponytail: gaps are measured in the middle 60 % of the row, so ascenders and descenders reaching into the
    // gap do not close it; cursive joined across a word gap reads as one word and the line keeps its band.
    public func words(in row: Row, count: Int) -> [ClosedRange<Int>]? {
        guard count >= 1 else { return nil }
        let h = row.bottom - row.top + 1
        let core = (row.top + h / 5)...(row.bottom - h / 5)
        let used = (0..<width).map { x in core.contains { ink[$0 * width + x] } }
        guard let first = used.firstIndex(of: true), let last = used.lastIndex(of: true) else { return nil }
        var gaps: [ClosedRange<Int>] = []
        var x = first
        while x <= last {
            guard !used[x] else { x += 1; continue }
            let start = x
            while !used[x] { x += 1 }
            gaps.append(start...(x - 1))
        }
        let byWidth = gaps.sorted { $0.count > $1.count }
        guard byWidth.count >= count - 1 else { return nil }
        let narrowestCut = byWidth.prefix(count - 1).last?.count ?? .max
        let widestKept = byWidth.dropFirst(count - 1).first?.count ?? 0
        guard Double(narrowestCut) >= 1.5 * Double(widestKept), Double(widestKept) < 0.6 * Double(h),
              count == 1 || Double(narrowestCut) >= (widestKept == 0 ? 0.25 : 0.15) * Double(h) else { return nil }
        var out: [ClosedRange<Int>] = [], start = first
        for cut in byWidth.prefix(count - 1).sorted(by: { $0.lowerBound < $1.lowerBound }) {
            out.append(start...(cut.lowerBound - 1))
            start = cut.upperBound + 1
        }
        out.append(start...last)
        return out
    }

    func rect(x: ClosedRange<Int>, row: Row) -> NormalizedRect {
        NormalizedRect(x: Double(x.lowerBound) / Double(width), y: Double(row.top) / Double(height),
                       width: Double(x.count) / Double(width), height: Double(row.bottom - row.top + 1) / Double(height))
    }

    // MARK: - Ink

    /// Each pixel's brightness relative to the paper around it (1 = paper, 0 = black), at `workingEdge`.
    /// The paper's brightness is the brightest pixel in a window wider than any stroke, smoothed, so shading
    /// across a phone photo does not matter.
    static func relativeLevel(_ image: CGImage) -> (width: Int, height: Int, level: [Float]) {
        let s = min(1, Double(workingEdge) / Double(max(image.width, image.height)))
        let w = max(1, Int(Double(image.width) * s)), h = max(1, Int(Double(image.height) * s))
        var gray = [UInt8](repeating: 255, count: w * h)
        gray.withUnsafeMutableBytes { buf in
            let ctx = CGContext(data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w,
                                space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)!
            ctx.interpolationQuality = .high
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        }
        var paper = [UInt8](repeating: 0, count: w * h), smooth = [UInt8](repeating: 0, count: w * h)
        gray.withUnsafeMutableBytes { g in
            paper.withUnsafeMutableBytes { p in
                smooth.withUnsafeMutableBytes { o in
                    var src = vImage_Buffer(data: g.baseAddress, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: w)
                    var max = vImage_Buffer(data: p.baseAddress, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: w)
                    var out = vImage_Buffer(data: o.baseAddress, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: w)
                    _ = vImageMax_Planar8(&src, &max, nil, 0, 0, 21, 21, vImage_Flags(kvImageEdgeExtend))
                    _ = vImageBoxConvolve_Planar8(&max, &out, nil, 0, 0, 41, 41, 0, vImage_Flags(kvImageEdgeExtend))
                }
            }
        }
        return (w, h, zip(gray, smooth).map { Float($0) / Float(max($1, 1)) })
    }

    /// The mask without dots (connected specks no larger than a dot-grid dot; i-dots and full stops go too, which no
    /// row or word depends on) and without ink touching the crop's edge (the page edge, the gutter's shadow, the desk).
    static func withoutSpecksAndEdges(_ mask: [Bool], width w: Int, height h: Int) -> [Bool] {
        let dot = max(2, Int(0.006 * Double(max(w, h)))) // a dot-grid dot is under 0.6 % of the page's long edge
        var out = mask, seen = [Bool](repeating: false, count: mask.count), stack: [Int] = []
        for start in mask.indices where mask[start] && !seen[start] {
            var minX = w, maxX = 0, minY = h, maxY = 0, pixels: [Int] = []
            seen[start] = true
            stack.append(start)
            while let i = stack.popLast() {
                pixels.append(i)
                let x = i % w, y = i / w
                minX = min(minX, x); maxX = max(maxX, x); minY = min(minY, y); maxY = max(maxY, y)
                for dy in -1...1 { for dx in -1...1 {
                    let nx = x + dx, ny = y + dy
                    guard nx >= 0, ny >= 0, nx < w, ny < h else { continue }
                    let j = ny * w + nx
                    if mask[j], !seen[j] { seen[j] = true; stack.append(j) }
                } }
            }
            let isDot = maxX - minX < dot && maxY - minY < dot
            let atEdge = minX == 0 || minY == 0 || maxX == w - 1 || maxY == h - 1
            if isDot || atEdge { for i in pixels { out[i] = false } }
        }
        return out
    }
}
