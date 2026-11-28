import Foundation

/// The instruction text for a reader. Images (the page, example pages, signifier crops) are passed separately.
public enum ReaderPrompt {
    /// - Parameter examples: the last corrected pages, oldest first; their images go in the same order.
    public static func build(profile: JournalProfile, glossary: [GlossaryEntry], examples: [ParsedPage]) -> String {
        var out = """
        Transcribe the handwritten bullet journal page in the image. Write plain text only, no markdown.
        - Write one output line per handwritten line, keeping the line breaks.
        - Start an entry line with its signifier symbol and a space. Continuation lines have no signifier.
        - If a line starts with a mark you do not recognise, write \(JournalProfile.unknownSymbol) in its place.
        - Put [?] straight after any word you are unsure of, for example: word[?]
        - A date heading is a line holding only the date, written as \(profile.dateFormat.rawValue).
        - If the page number is written, make the last line: Page N

        Signifiers:
        """
        for s in profile.signifiers {
            out += "\n\(s.symbol)  \(s.name) (\(describe(s.meaning)))"
        }
        if profile.signifiers.contains(where: { !$0.exampleCropIDs.isEmpty }) {
            out += "\nCrops of some handwritten signifiers are attached after the page."
        }

        let words = glossary.filter { $0.kind != .quirk }
        if !words.isEmpty {
            out += "\n\nRecurring words, spelled exactly like this:"
            for g in words { out += "\n- \(g.term) (\(g.kind.rawValue))\(misreads(g))\(g.note.map { ". \($0)" } ?? "")" }
        }
        let quirks = glossary.filter { $0.kind == .quirk }
        if !quirks.isEmpty {
            out += "\n\nHandwriting quirks:"
            for g in quirks {
                let looks = g.misreads.isEmpty ? "" : " can look like \(g.misreads.joined(separator: " or "))"
                out += "\n- \(g.term)\(looks)\(g.note.map { ". \($0)" } ?? "")"
            }
        }

        if !examples.isEmpty {
            out += "\n\nCorrected transcripts of earlier pages, with their images attached in the same order:"
            for (i, page) in examples.enumerated() {
                out += "\n\n--- Example \(i + 1) ---\n\(page.text)"
            }
            out += "\n--- End of examples ---"
        }
        return out
    }

    private static func describe(_ meaning: SignifierMeaning) -> String {
        switch meaning {
        case let .task(state): "task, \(state.rawValue)"
        case .note: "note"
        case .modifier: "modifier, written before another signifier"
        case .subItem: "sub-item of the line above"
        }
    }

    private static func misreads(_ g: GlossaryEntry) -> String {
        g.misreads.isEmpty ? "" : ", not " + g.misreads.joined(separator: " or ")
    }
}
