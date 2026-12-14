import NibCore
import SwiftUI

/// Keep the transcript quiet until the pointer reaches the mark column. A continuation has
/// the same target as an entry, so a mark missed by both readers can be added here too.
struct LineMark: View {
    @Environment(AppModel.self) private var model
    let session: ReviewSession
    let line: Int
    @State private var hovering = false

    var body: some View {
        let marks = session.marksText(line)
        let active = hovering || session.markLine == line
        Button { session.openMark(line: line) } label: {
            Group {
                if marks.isEmpty {
                    Image(systemName: "plus.circle").font(Primer.small)
                } else {
                    Text(marks).font(Primer.signifier).lineLimit(1)
                }
            }
            .foregroundStyle(active ? Primer.accentFg : Primer.fgMuted)
            .frame(minWidth: 24, minHeight: 24)
            .background(RoundedRectangle(cornerRadius: Primer.radius).fill(active ? Primer.accentSubtle : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help(marks.isEmpty ? "Add mark" : "Change mark · \(model.profile.markName(marks))")
        .accessibilityLabel("Change mark on line \(line + 1)")
        .accessibilityValue(model.profile.markName(marks))
        .popover(isPresented: Binding(get: { session.markLine == line },
                                      set: { if !$0, session.markLine == line { session.markLine = nil } }),
                 arrowEdge: .trailing) {
            VStack(alignment: .leading, spacing: 10) {
                Text(marks.isEmpty ? "Add mark" : "Change mark").font(Primer.bodyStrong)
                MarkPicker(session: session, line: line, marks: marks) { choice in
                    guard model.session === session, session.markLine == line else { return }
                    session.markLine = nil
                    model.changeMark(line: line, to: choice)
                }
            }
            .padding(12)
            .frame(width: MarkPicker.width)
            .presentationBackground(Primer.canvasOverlay)
        }
    }
}

/// The same profile-backed choices for a yellow mark and an ordinary one. Choosing is
/// immediate, like using the second reading. Only the open popover owns the shortcuts.
struct MarkPicker: View {
    static let width: CGFloat = 362
    @Environment(AppModel.self) private var model
    let session: ReviewSession
    let line: Int
    let marks: String
    let choose: (String) -> Void

    var body: some View {
        let options = model.profile.signifiers
        let symbols = marks.split(whereSeparator: \.isWhitespace)
        let rows = (options.count + 2) / 2
        if options.isEmpty {
            Text("Add marks in Settings → Journal.").font(Primer.small).foregroundStyle(Primer.fgMuted)
        }
        ScrollView {
            LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 6) {
                ForEach(Array(options.enumerated()), id: \.element.id) { index, signifier in
                    choice(signifier, selected: symbols.contains(Substring(signifier.symbol)), number: index + 1)
                }
                choice(nil, selected: marks.isEmpty, number: 0)
            }
        }
        .frame(height: CGFloat(min(rows, 5) * 38 - 6))
        .scrollBounceBehavior(.basedOnSize)
        if !session.canUseMark("", line: line, profile: model.profile) {
            Text("Keep a mark so Nib saves this line as written.")
                .font(Primer.small).foregroundStyle(Primer.fgMuted)
        }
    }

    private func choice(_ signifier: Signifier?, selected: Bool, number: Int) -> some View {
        let symbol = signifier?.symbol ?? ""
        let name = model.profile.markName(symbol)
        let result = signifier.map { model.profile.choosing($0, in: marks) } ?? ""
        let allowed = session.canUseMark(result, line: line, profile: model.profile)
        let shape = RoundedRectangle(cornerRadius: Primer.radius)
        let button = Button { choose(result) } label: {
            HStack(spacing: 5) {
                if signifier != nil {
                    Text(symbol).font(Primer.signifier).frame(minWidth: 18)
                } else {
                    Image(systemName: "nosign").font(Primer.small).frame(width: 18)
                }
                Text(name).font(Primer.smallStrong).lineLimit(1)
                Spacer(minLength: 0)
                if selected { Image(systemName: "checkmark").font(Primer.smallStrong) }
                if number < 10 { KeyCap(key: "⌥⌘\(number)") }
            }
            .padding(.horizontal, 7)
            .frame(height: 32)
            .foregroundStyle(selected ? Primer.accentFg : Primer.fgDefault)
            .background(shape.fill(selected ? Primer.accentSubtle : Primer.canvasDefault))
            .overlay(shape.strokeBorder(selected ? Primer.accentFg : Primer.borderDefault))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(!allowed)
        .help(allowed ? name : "This would change how Nib reads the start of the line.")
        .accessibilityLabel(name)
        .accessibilityAddTraits(selected ? .isSelected : [])
        return Group {
            if number < 10 {
                button.keyboardShortcut(KeyEquivalent(Character(String(number))), modifiers: [.option, .command])
            } else {
                button
            }
        }
    }
}
