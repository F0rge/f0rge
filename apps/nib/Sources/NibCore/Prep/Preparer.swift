import CoreGraphics
import Foundation

/// Prepares a page crop for the readers: automatic tools, then (with "Prepare with AI") rounds in which the main reader's
/// model looks at the page, applies one tool, and looks again until every line is readable or the photo needs a retake.
public struct Preparer: Sendable {
    public var reader: any Reader
    /// Model calls at most (less than 1 counts as 1); the rounds then stop with no outcome.
    public var maxRounds: Int

    /// Long edge of the reference image the model sets corners on.
    // ponytail: 1200 px shows the paper's edges well enough for corners and costs about a third of a 2000 px image.
    static let referenceEdge = 1200

    public init(reader: any Reader, maxRounds: Int = 6) {
        self.reader = reader
        self.maxRounds = maxRounds
    }

    /// The steps that need no model. Today the page outline, when Vision finds a plausible one; the crop is already upright.
    public static func automaticSteps(_ crop: CGImage) -> [PrepStep] {
        PrepImaging.outline(crop).map { [PrepStep(.corners($0))] } ?? []
    }

    /// AI rounds after `steps` (usually `automaticSteps`). Returns `steps` plus one step per round, and how the rounds ended:
    /// nil after `maxRounds` calls or when a read failed (the steps so far are kept). A reply with no usable action costs its
    /// round, and the next round asks again for one JSON object.
    /// - Parameter progress: after each usable reply, the round (from 1) and what it did, as stored (a rotate in turns of the
    ///   crop); called on the caller's task.
    /// - Throws: `CancellationError` when the task is cancelled (never `unavailable` then), else `ReaderError.unavailable`
    ///   (prepare with the automatic steps only).
    public func rounds(crop: CGImage, steps: [PrepStep],
                       progress: @Sendable (_ round: Int, _ reply: PrepReply) -> Void = { _, _ in }) async throws
        -> (steps: [PrepStep], outcome: PrepOutcome?) {
        var steps = steps, unusable = false
        let limit = max(1, maxRounds)
        for round in 1...limit {
            try Task.checkCancellation()
            let settings = PrepSettings(steps)
            let prompt = PrepPrompt.build(steps: steps, round: round, of: limit, lastReplyUnusable: unusable)
            let text: String
            do {
                text = try await CLIRunner.withScratchDirectory { dir in
                    let page = dir.appending(path: "page.jpg"), reference = dir.appending(path: "reference.jpg")
                    let prepared = PrepImaging.render(crop, steps, maxEdge: ReaderImages.maxEdge)
                    try CLIRunner.writePrivate(PageImaging.readerJPEG(prepared, quality: 0.95), to: page)
                    let turned = PageImaging.rotated(PageImaging.scaled(crop, maxEdge: Self.referenceEdge), quarterTurns: settings.quarterTurns)
                    try CLIRunner.writePrivate(PageImaging.readerJPEG(PrepImaging.outlined(turned, settings.corners), quality: 0.95), to: reference)
                    return try await reader.read(image: page, prompt: prompt, attachments: [reference])
                }
            } catch {
                // Cancelled first: a reader stopped by cancellation can report itself offline.
                try Task.checkCancellation()
                if error is CancellationError || error is ReaderError { throw error }
                // ponytail: any other failure ends the rounds, so the caller keeps the steps so far.
                return (steps, nil)
            }
            try Task.checkCancellation()
            guard var reply = PrepReply.parse(text) else {
                unusable = true
                continue
            }
            unusable = false
            switch reply {
            case .end(let outcome):
                progress(round, reply)
                return (steps, outcome)
            case .step(var step):
                // The model turns the page from how it sees it; steps store turns of the crop.
                if case .rotate(let turns) = step.tool { step.tool = .rotate(quarterTurns: (settings.quarterTurns + turns) % 4) }
                reply = .step(step)
                steps.append(step)
                progress(round, reply)
            }
        }
        return (steps, nil)
    }
}

/// One model reply: a step, or the end of the rounds. A parsed `rotate` holds turns from how the page looks now, 1...3.
public enum PrepReply: Sendable, Hashable {
    case step(PrepStep)
    case end(PrepOutcome)

    /// The first valid action among the JSON objects in `text` (prose and code fences around them are ignored); nil when
    /// there is none. Strengths are clamped to 0...1; corners must lie inside the image (2% slack) and outline a plausible
    /// page; `why` is cleaned by `reason`.
    public static func parse(_ text: String) -> PrepReply? {
        jsonObjects(in: text).lazy.compactMap { o in (o["tool"] as? String).flatMap { action($0, o) } }.first
    }

    /// The model's reason as stored and shown: control and format characters (Cc, Cf) dropped, whitespace runs collapsed
    /// to one space, at most 160 Unicode scalars.
    // ponytail: the prompt asks for 8 words; the cap only stops a runaway reply.
    static func reason(_ raw: Any?) -> String {
        let kept = (raw as? String ?? "").unicodeScalars.filter {
            $0.properties.isWhitespace || ![.control, .format].contains($0.properties.generalCategory)
        }
        let words = String(kept).split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return String(String.UnicodeScalarView(words.unicodeScalars.prefix(160)))
    }

    private static func action(_ tool: String, _ o: [String: Any]) -> PrepReply? {
        let why = reason(o["why"])
        let unit = { (key: String) in (o[key] as? Double).map { min(max($0, 0), 1) } }
        switch tool {
        case "done": return .end(.done(why))
        case "retake": return .end(.retake(why))
        case "even_light": return unit("strength").map { .step(PrepStep(.evenLight($0), why: why)) }
        case "ink_contrast": return unit("amount").map { .step(PrepStep(.inkContrast($0), why: why)) }
        case "sharpen": return unit("amount").map { .step(PrepStep(.sharpen($0), why: why)) }
        case "rotate":
            guard let n = o["quarter_turns"] as? Int, ((n % 4) + 4) % 4 != 0 else { return nil }
            return .step(PrepStep(.rotate(quarterTurns: ((n % 4) + 4) % 4), why: why))
        case "set_corners":
            guard let raw = o["corners"] as? [[Double]], raw.count == 4, raw.allSatisfy({ $0.count == 2 }),
                  raw.joined().allSatisfy({ (-0.02...1.02).contains($0) }) else { return nil }
            let quad = Quad(any: raw.map { NormalizedPoint(x: min(max($0[0], 0), 1), y: min(max($0[1], 0), 1)) })
            return quad.isPlausiblePage ? .step(PrepStep(.corners(quad), why: why)) : nil
        default: return nil
        }
    }

    /// Every balanced `{…}` in `text` that decodes as a JSON object, in order (braces inside strings are skipped).
    private static func jsonObjects(in text: String) -> [[String: Any]] {
        let chars = Array(text.utf8)
        var found: [[String: Any]] = [], start: Int?, depth = 0, inString = false, escaped = false
        for (i, c) in chars.enumerated() {
            if inString {
                if escaped { escaped = false } else if c == UInt8(ascii: "\\") { escaped = true } else if c == UInt8(ascii: "\"") { inString = false }
                continue
            }
            switch c {
            case UInt8(ascii: "\""): inString = depth > 0
            case UInt8(ascii: "{"):
                if depth == 0 { start = i }
                depth += 1
            case UInt8(ascii: "}") where depth > 0:
                depth -= 1
                if depth == 0, let s = start,
                   let o = try? JSONSerialization.jsonObject(with: Data(chars[s...i])) as? [String: Any] { found.append(o) }
            default: break
            }
        }
        return found
    }
}

/// The instructions for one round. Model-agnostic: any reader can answer it.
public enum PrepPrompt {
    public static func build(steps: [PrepStep], round: Int, of maxRounds: Int, lastReplyUnusable: Bool = false) -> String {
        let retry = lastReplyUnusable
            ? "\nYour last reply could not be used. Reply with exactly one JSON object from the list above and nothing else.\n"
            : ""
        return """
        You are preparing a photo of one handwritten journal page so that it can be transcribed later. Do not transcribe it.

        Image 1 is the page as prepared now: what the transcriber will see.
        Image 2 is the page crop image 1 is made from (cut from the photo, turned the same way as image 1), not the \
        original photo. Drawn on it in magenta:
        - the current page outline, with a circle on each corner (none drawn: no outline is set);
        - ticks along all four edges at every tenth of its width and height; the longer ticks mark the middle.

        Reply with exactly one JSON object and nothing else, choosing one action:
        {"tool":"set_corners","corners":[[<x>,<y>],[<x>,<y>],[<x>,<y>],[<x>,<y>]],"why":"<reason>"}
          The page's corners in image 2, in the order top-left, top-right, bottom-right, bottom-left. <x> and <y> are \
        fractions (0 to 1) of image 2's width and height, measured from its top-left corner. Image 1 becomes what is \
        inside, straightened. If unsure, put the corners slightly outside the paper; never cut through writing.
        {"tool":"rotate","quarter_turns":<1, 2 or 3>,"why":"<reason>"}
          Turns the page clockwise by that many quarter turns from how it looks now. The outline turns with it.
        {"tool":"even_light","strength":<0..1>,"why":"<reason>"}
          Evens out shadows and uneven light, and takes a colour cast off the paper.
        {"tool":"ink_contrast","amount":<0..1>,"why":"<reason>"}
          Darkens faint strokes. Only once the paper is already near white (after even_light if the light is uneven): \
        it darkens grey paper too.
        {"tool":"sharpen","amount":<0..1>,"why":"<reason>"}
          Crisps slightly soft strokes; it cannot fix a blurred photo.
        {"tool":"done","why":"<reason>"}
          Every line of handwriting in image 1 is legible.
        {"tool":"retake","why":"<reason>"}
          No adjustment can help: a finger or object over the writing, the photo out of focus, or part of the page cut off.

        A new value replaces the earlier one for that tool; 0 turns it off.

        The goal is the handwriting as legible as possible for transcription: the page upright, filling the frame with all \
        of its writing inside and no desk, hand or facing page, and the light even.

        Rules:
        - Prefer few rounds. Reply done as soon as every line is legible; leave alone what is already fine.
        - <reason> is at most 8 words and describes the photo. Never quote or paraphrase the handwriting.
        - Retake only when adjusting cannot help.

        Rounds so far (corners as they lie on image 2 now):
        \(history(steps))
        \(retry)
        This is round \(round) of at most \(maxRounds).
        """
    }

    /// Each step as the action that made it: rotations as turns from the page before them, corners turned into the current
    /// frame of image 2 (never the frame they were set in).
    static func history(_ steps: [PrepStep]) -> String {
        guard !steps.isEmpty else { return "none" }
        let now = PrepSettings(steps).quarterTurns
        var turns = 0
        return steps.enumerated().map { i, step in
            let action: String
            switch step.tool {
            case .rotate(let t):
                let t = ((t % 4) + 4) % 4
                action = #"{"tool":"rotate","quarter_turns":\#(((t - turns) % 4 + 4) % 4)}"#
                turns = t
            case .corners(let q):
                let corners = q.turned(now - turns).points.map { "[\(fraction($0.x)),\(fraction($0.y))]" }.joined(separator: ",")
                action = #"{"tool":"set_corners","corners":[\#(corners)]}"#
            case .evenLight(let v): action = #"{"tool":"even_light","strength":\#(fraction(v))}"#
            case .inkContrast(let v): action = #"{"tool":"ink_contrast","amount":\#(fraction(v))}"#
            case .sharpen(let v): action = #"{"tool":"sharpen","amount":\#(fraction(v))}"#
            }
            return "\(i + 1). \(action) " + (step.why.map { "why: \($0)" } ?? "(automatic)")
        }.joined(separator: "\n")
    }

    private static func fraction(_ v: Double) -> String { String(format: "%.3g", v) }
}
