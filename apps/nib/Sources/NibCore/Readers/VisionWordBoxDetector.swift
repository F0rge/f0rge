import CoreGraphics
import Foundation
import Vision

/// Apple Vision text recognition, on the Mac and free. Accurate mode, no language correction (it "fixes" names).
public struct VisionWordBoxDetector: WordBoxDetector {
    public init() {}

    public func detect(image: URL) async throws -> [WordBox] {
        try await Task.detached(priority: .userInitiated) {
            let request = VNRecognizeTextRequest()
            request.recognitionLevel = .accurate
            request.usesLanguageCorrection = false
            try VNImageRequestHandler(url: image).perform([request])
            return Self.words(request.results ?? [])
        }.value
    }

    /// Lines in reading order (top to bottom), each split into whitespace-separated words with their own boxes.
    // ponytail: sorts by line centre only; a two-column page would interleave its columns.
    static func words(_ observations: [VNRecognizedTextObservation]) -> [WordBox] {
        let lines = observations.sorted { $0.boundingBox.midY > $1.boundingBox.midY }
        var out: [WordBox] = []
        for (index, obs) in lines.enumerated() {
            guard let candidate = obs.topCandidates(1).first else { continue }
            let text = candidate.string
            for word in text.split(whereSeparator: \.isWhitespace) {
                let range = word.startIndex..<word.endIndex
                guard let box = try? candidate.boundingBox(for: range)?.boundingBox else { continue }
                out.append(WordBox(text: String(word), rect: topLeft(box), line: index))
            }
        }
        return out
    }

    /// Vision's normalized rects have a bottom-left origin; the app uses top-left.
    static func topLeft(_ r: CGRect) -> NormalizedRect {
        NormalizedRect(x: Double(r.minX), y: Double(1 - r.maxY), width: Double(r.width), height: Double(r.height))
    }
}
