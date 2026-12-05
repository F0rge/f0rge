import NibCore
import SwiftUI

/// One page's read this launch, for Import's live line and Show Reasoning…. Memory only: the reasoning quotes the
/// page, so it is shown and never logged or stored.
@Observable @MainActor
final class ReadTrace {
    enum Phase { case reading, thinking, writing, done }

    /// The reader that reports progress; until one does, the first reader asked.
    private(set) var reader: String
    private(set) var phase = Phase.reading
    let startedAt = Date()
    private(set) var thinkingAt: Date?
    private(set) var writingAt: Date?
    private(set) var doneAt: Date?
    private(set) var reasoning = ""
    private(set) var stats: ReadStats?

    init(reader: String) { self.reader = reader }

    /// Progress in the order the reader sent it.
    // ponytail: the first reader to report owns the trace; a second one reporting too is ignored (only Claude reports).
    func apply(_ progress: ReadProgress, from name: String) {
        guard phase != .done else { return }
        if phase == .reading { reader = name } else if name != reader { return }
        switch progress {
        case let .thinking(chunk):
            if thinkingAt == nil { thinkingAt = .now }
            if phase == .reading { phase = .thinking }
            reasoning += chunk
        case .writing:
            writingAt = .now
            phase = .writing
        case let .finished(stats):
            self.stats = stats
            finish()
        }
    }

    /// The read returned or threw; `.finished` may already have ended it.
    func finish() {
        guard phase != .done else { return }
        doneAt = .now
        phase = .done
    }

    /// "Thinking", "Writing", or "Reading with Claude" before the reader reports anything.
    var phaseTitle: String {
        switch phase {
        case .reading: "Reading with \(reader)"
        case .thinking: "Thinking"
        case .writing: "Writing"
        case .done: "Read with \(reader)"
        }
    }

    /// The reasoning's latest sentence, still arriving perhaps, without markdown stars: Import's one line.
    var latestSentence: String? {
        guard let line = reasoning.split(whereSeparator: \.isNewline).last(where: { $0.contains { !$0.isWhitespace } }) else { return nil }
        let text = line.replacingOccurrences(of: "**", with: "")
        var last: String?
        text.enumerateSubstrings(in: text.startIndex..., options: .bySentences) { s, _, _, _ in
            if let s, s.contains(where: { !$0.isWhitespace }) { last = s }
        }
        return (last ?? text).trimmingCharacters(in: .whitespaces)
    }

    /// "Opus 4.8 · Medium · thought 0:17 · wrote 0:04 · 1,904 tokens out"; a reader that reported nothing: "Gemma · read 0:42".
    var summary: String {
        func time(_ from: Date?, _ to: Date?) -> String? {
            guard let from, let to else { return nil }
            return Duration.seconds(max(to.timeIntervalSince(from), 0)).formatted(.time(pattern: .minuteSecond))
        }
        var parts = [stats?.model.map(Self.modelTitle) ?? reader, stats?.effort.map(ReaderSettings.effortTitle)].compactMap { $0 }
        if thinkingAt != nil || writingAt != nil {
            parts += [time(thinkingAt, writingAt ?? doneAt).map { "thought " + $0 }, time(writingAt, doneAt).map { "wrote " + $0 }].compactMap { $0 }
        } else if let read = time(startedAt, doneAt) {
            parts.append("read " + read)
        }
        if let out = stats?.outputTokens { parts.append("\(out.formatted()) tokens out") }
        return parts.joined(separator: " · ")
    }

    /// "claude-opus-4-8[1m]" → "Opus 4.8"; other ids as they are.
    nonisolated static func modelTitle(_ id: String) -> String {
        let parts = id.prefix { $0 != "[" }.split(separator: "-")
        guard parts.count > 1, parts[0] == "claude" else { return id }
        let version = parts.dropFirst(2).prefix { $0.count <= 2 && $0.allSatisfy(\.isNumber) }
        return ([parts[1].capitalized] + (version.isEmpty ? [] : [version.joined(separator: ".")])).joined(separator: " ")
    }
}

extension ReadStats {
    /// Numbers only, for the log: never reasoning or transcript text.
    var logLine: String {
        func seconds(_ ms: Int?) -> String { ms.map { String(format: "%.1f s", Double($0) / 1000) } ?? "?" }
        func count(_ n: Int?) -> String { n.map(String.init) ?? "?" }
        return "model \(model ?? "?"), effort \(effort ?? "default"), \(seconds(durationMs)), ttft \(seconds(ttftMs)), "
            + "\(count(inputTokens)) in / \(count(outputTokens)) out tokens"
    }
}

/// Show Reasoning…: what the reader thought while reading a page, following the end while it streams, and its numbers.
/// Phase and timing only when the reader sent no reasoning.
struct ReasoningSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let pageID: PageID

    var body: some View {
        let trace = model.readTraces[pageID]
        VStack(alignment: .leading, spacing: 12) {
            Text("Reasoning · " + (model.page(pageID).map { "Page \(model.pageNumber($0))" } ?? "Page")).font(Primer.bodyStrong)
            if let trace, !trace.reasoning.isEmpty {
                ScrollViewReader { proxy in
                    ScrollView {
                        VStack(spacing: 0) {
                            Text(Self.styled(trace.reasoning))
                                .font(Primer.small).foregroundStyle(Primer.fgDefault).lineSpacing(3)
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(12)
                            Color.clear.frame(height: 1).id("end")
                        }
                    }
                    .frame(height: 320)
                    .background(Primer.canvasSubtle)
                    .primerBox()
                    .onAppear { proxy.scrollTo("end", anchor: .bottom) }
                    .onChange(of: trace.reasoning) { proxy.scrollTo("end", anchor: .bottom) }
                }
            }
            HStack {
                Group {
                    if let trace, trace.phase != .done {
                        Text(trace.phaseTitle + " · ") + Text(trace.startedAt, style: .timer)
                    } else {
                        Text(trace?.summary ?? "Not read since Nib opened")
                    }
                }
                .font(Primer.small).foregroundStyle(Primer.fgMuted).monospacedDigit()
                Spacer()
                Button("Done") { dismiss() }.buttonStyle(.primer).keyboardShortcut(.cancelAction)
            }
        }
        .padding(18)
        .frame(width: 520)
    }

    /// Bold headings and the like; plain text if it does not parse.
    private static func styled(_ text: String) -> AttributedString {
        (try? AttributedString(markdown: text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(text)
    }
}
