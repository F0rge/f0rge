import Foundation

/// How a page photo was prepared for the readers: automatic tools first, then one step per AI round, and how the rounds
/// ended. The page crop (`PageRecord.imageFile`) is never changed; readers, word boxes and Review use `file`.
public struct PagePrep: Sendable, Hashable, Codable {
    /// The prepared image, relative to the library folder.
    public var file: String
    /// In the order they were applied. Automatic steps have no `why`.
    public var steps: [PrepStep]
    /// How the AI rounds ended; nil when only the automatic tools ran or the rounds stopped without an answer.
    public var outcome: PrepOutcome?

    public init(file: String, steps: [PrepStep], outcome: PrepOutcome? = nil) {
        self.file = file
        self.steps = steps
        self.outcome = outcome
    }

    /// Model calls: one per AI step, plus the one that ended the rounds.
    public var rounds: Int { steps.filter { $0.why != nil }.count + (outcome == nil ? 0 : 1) }
}

/// One tool applied to the page, with the model's short reason; `why` is nil for an automatic step.
public struct PrepStep: Sendable, Hashable, Codable {
    public var tool: PrepTool
    public var why: String?

    public init(_ tool: PrepTool, why: String? = nil) {
        self.tool = tool
        self.why = why
    }
}

/// What a step does. Steps fold into one setting per tool (a later step of the same kind replaces an earlier one) and
/// render in a fixed order: rotate, corners, even light, ink contrast, sharpen.
public enum PrepTool: Sendable, Hashable, Codable {
    /// Clockwise quarter turns of the page crop. Clears an earlier outline, whose corners were in the old frame.
    case rotate(quarterTurns: Int)
    /// The page's outline on the (rotated) page crop.
    case corners(Quad)
    /// 0...1: flattens uneven light and takes out a colour cast; 0 is off.
    case evenLight(Double)
    /// 0...1: darkens thin strokes while the paper stays white; 0 is off.
    case inkContrast(Double)
    /// 0...1; 0 is off.
    case sharpen(Double)
}

/// Four corners, normalized to the image (0...1) with a top-left origin.
public struct Quad: Sendable, Hashable, Codable {
    public var topLeft: NormalizedPoint
    public var topRight: NormalizedPoint
    public var bottomRight: NormalizedPoint
    public var bottomLeft: NormalizedPoint

    public init(topLeft: NormalizedPoint, topRight: NormalizedPoint, bottomRight: NormalizedPoint, bottomLeft: NormalizedPoint) {
        self.topLeft = topLeft
        self.topRight = topRight
        self.bottomRight = bottomRight
        self.bottomLeft = bottomLeft
    }
}

public struct NormalizedPoint: Sendable, Hashable, Codable {
    public var x: Double
    public var y: Double

    public init(x: Double, y: Double) {
        self.x = x
        self.y = y
    }
}

/// How the AI rounds ended, with the model's short reason.
public enum PrepOutcome: Sendable, Hashable, Codable {
    /// Every line is readable.
    case done(String)
    /// Adjusting won't help (a finger over the page, blur, the page cut off): hold the page for a retake.
    case retake(String)
}
