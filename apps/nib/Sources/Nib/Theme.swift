import AppKit
import SwiftUI

/// Primer design tokens (light and dark palettes) as SwiftUI colours and fonts. System font in place of Primer's stack.
enum Primer {
    static let fgDefault = dynamic(0x1f2328, 0xf0f6fc)
    static let fgMuted = dynamic(0x59636e, 0x9198a1)
    static let fgSubtle = dynamic(0x818b98, 0x656c76)
    static let fgOnEmphasis = Color.white
    static let canvasDefault = dynamic(0xffffff, 0x0d1117)
    static let canvasSubtle = dynamic(0xf6f8fa, 0x151b23)
    static let borderDefault = dynamic(0xd1d9e0, 0x3d444d)
    static let borderMuted = dynamic(0xd1d9e0, 0x3d444d, lightAlpha: 0.7, darkAlpha: 0.7)
    static let borderEmphasis = dynamic(0x818b98, 0x656c76)
    /// Popovers and menus (`overlay-bgColor`).
    static let canvasOverlay = dynamic(0xffffff, 0x151b23)
    /// Not a Primer token: the page's paper, behind a crop of the handwriting. Light in both modes, like the photo.
    static let paper = Color(red: 0xf4 / 255, green: 0xf0 / 255, blue: 0xe8 / 255)
    static let neutralMuted = dynamic(0x818b98, 0x656c76, lightAlpha: 0.15, darkAlpha: 0.2)
    static let neutralCounter = dynamic(0x818b98, 0x656c76, lightAlpha: 0.2, darkAlpha: 0.3)
    static let controlPressed = dynamic(0xe6eaef, 0x262c36)

    static let accentFg = dynamic(0x0969da, 0x4493f8)
    static let accentSubtle = dynamic(0xddf4ff, 0x388bfd, lightAlpha: 1, darkAlpha: 0.15)
    static let accentMuted = dynamic(0x0969da, 0x4493f8, lightAlpha: 0.4, darkAlpha: 0.4)

    static let successEmphasis = dynamic(0x1f883d, 0x238636)
    static let successPressed = dynamic(0x197935, 0x2ea043)
    static let successDisabled = dynamic(0x94d3a2, 0x105823)
    static let successFg = dynamic(0x1a7f37, 0x3fb950)
    static let successSubtle = dynamic(0xdafbe1, 0x2ea043, lightAlpha: 1, darkAlpha: 0.15)
    static let successMuted = dynamic(0x1a7f37, 0x2ea043, lightAlpha: 0.4, darkAlpha: 0.4)

    static let attentionFg = dynamic(0x9a6700, 0xd29922)
    static let attentionText = dynamic(0x7d4e00, 0xd29922)
    static let attentionEmphasis = dynamic(0xd4a72c, 0x9e6a03)
    static let attentionSubtle = dynamic(0xfff8c5, 0xbb8009, lightAlpha: 1, darkAlpha: 0.15)
    static let attentionStrong = dynamic(0xffe58a, 0xbb8009, lightAlpha: 1, darkAlpha: 0.35)
    static let attentionMuted = dynamic(0xd4a72c, 0xbb8009, lightAlpha: 0.6, darkAlpha: 0.4)
    static let attentionDot = dynamic(0xbf8700, 0xd29922)

    static let dangerFg = dynamic(0xd1242f, 0xf85149)
    static let dangerSubtle = dynamic(0xffebe9, 0xf85149, lightAlpha: 1, darkAlpha: 0.1)
    static let dangerMuted = dynamic(0xd1242f, 0xf85149, lightAlpha: 0.4, darkAlpha: 0.4)

    // Type: Primer's 14/12/20 scale with SF.
    static let body = Font.system(size: 14)
    static let bodyStrong = Font.system(size: 14, weight: .semibold)
    static let small = Font.system(size: 12)
    static let smallStrong = Font.system(size: 12, weight: .semibold)
    static let title = Font.system(size: 20, weight: .semibold)
    static let transcript = Font.system(size: 15)
    static let heading = Font.system(size: 16, weight: .semibold)
    static let mono = Font.system(size: 12, design: .monospaced)
    static let signifier = Font.system(size: 15, design: .monospaced)

    static let radius: CGFloat = 6

    private static func dynamic(_ light: UInt32, _ dark: UInt32, lightAlpha: CGFloat = 1, darkAlpha: CGFloat = 1) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            return rgb(isDark ? dark : light, isDark ? darkAlpha : lightAlpha)
        })
    }

    private static func rgb(_ hex: UInt32, _ alpha: CGFloat) -> NSColor {
        NSColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255, blue: CGFloat(hex & 0xff) / 255, alpha: alpha)
    }
}

// MARK: - Controls

/// Primer button: default (grey), primary (green), danger (red text), invisible (icon buttons). `capsule` rounds
/// the ends, for toolbar buttons.
struct PrimerButtonStyle: ButtonStyle {
    enum Kind { case `default`, primary, danger, invisible }
    var kind: Kind = .default
    var height: CGFloat = 28
    var capsule = false
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        let pressed = configuration.isPressed
        let shape = RoundedRectangle(cornerRadius: capsule ? height / 2 : Primer.radius)
        configuration.label
            .font(.system(size: 14, weight: .medium))
            .lineLimit(1)
            .padding(.horizontal, kind == .invisible ? 6 : 10)
            .frame(minWidth: height, minHeight: height)
            .foregroundStyle(foreground)
            .background(shape.fill(background(pressed)))
            .overlay {
                if kind != .invisible {
                    shape.strokeBorder(kind == .primary ? Color.black.opacity(0.15) : Primer.borderDefault)
                }
            }
            .contentShape(shape)
            .opacity(isEnabled || kind == .primary ? 1 : 0.5)
    }

    private var foreground: Color {
        switch kind {
        case .primary: Primer.fgOnEmphasis
        case .danger: Primer.dangerFg
        case .default: Primer.fgDefault
        case .invisible: Primer.fgMuted
        }
    }

    private func background(_ pressed: Bool) -> Color {
        switch kind {
        case .primary: !isEnabled ? Primer.successDisabled : pressed ? Primer.successPressed : Primer.successEmphasis
        case .default, .danger: pressed ? Primer.controlPressed : Primer.canvasSubtle
        case .invisible: pressed ? Primer.controlPressed : .clear
        }
    }
}

extension ButtonStyle where Self == PrimerButtonStyle {
    static var primer: PrimerButtonStyle { PrimerButtonStyle() }
    static var primerPrimary: PrimerButtonStyle { PrimerButtonStyle(kind: .primary) }
    static var primerDanger: PrimerButtonStyle { PrimerButtonStyle(kind: .danger) }
    static var primerInvisible: PrimerButtonStyle { PrimerButtonStyle(kind: .invisible) }
}

/// Primer Label: a small bordered pill.
struct PrimerLabel: View {
    enum Tone { case neutral, attention, success, accent, danger }
    var text: String
    var tone: Tone = .neutral

    var body: some View {
        Text(text)
            .font(.system(size: 12, weight: .medium))
            .lineLimit(1)
            .padding(.horizontal, 7)
            .frame(height: 20)
            .foregroundStyle(fg)
            .background(Capsule().fill(bg))
            .overlay(Capsule().strokeBorder(border))
    }

    private var fg: Color {
        switch tone {
        case .neutral: Primer.fgMuted
        case .attention: Primer.attentionText
        case .success: Primer.successFg
        case .accent: Primer.accentFg
        case .danger: Primer.dangerFg
        }
    }

    private var bg: Color {
        switch tone {
        case .neutral: .clear
        case .attention: Primer.attentionSubtle
        case .success: Primer.successSubtle
        case .accent: Primer.accentSubtle
        case .danger: Primer.dangerSubtle
        }
    }

    private var border: Color {
        switch tone {
        case .neutral: Primer.borderDefault
        case .attention: Primer.attentionEmphasis
        case .success: Primer.successMuted
        case .accent: Primer.accentMuted
        case .danger: Primer.dangerMuted
        }
    }
}

/// Primer CounterLabel.
struct Counter: View {
    var value: Int
    var body: some View {
        Text("\(value)")
            .font(.system(size: 12, weight: .medium))
            .foregroundStyle(Primer.fgDefault)
            .padding(.horizontal, 6)
            .frame(minHeight: 18)
            .background(Capsule().fill(Primer.neutralCounter))
    }
}

/// Primer SegmentedControl over any set of values. With `icon`, a segment shows that SF Symbol and keeps its
/// title as help and VoiceOver label (Primer's icon-only segments), for narrow columns.
struct Segmented<Value: Hashable>: View {
    var label: String
    var options: [(value: Value, title: String)]
    @Binding var selection: Value
    var fill = false
    var icon: ((Value) -> String?)? = nil

    var body: some View {
        HStack(spacing: 0) {
            ForEach(options, id: \.value) { option in
                let on = option.value == selection
                let symbol = icon?(option.value)
                Button { selection = option.value } label: {
                    Group {
                        if let symbol { Image(systemName: symbol) } else { Text(option.title) }
                    }
                    .font(.system(size: fill ? 12 : 13, weight: .medium))
                    .foregroundStyle(on ? Primer.fgDefault : Primer.fgMuted)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                    .padding(.horizontal, fill ? 4 : 12)
                    .frame(maxWidth: fill ? .infinity : nil, minHeight: 26)
                    .background {
                        if on {
                            RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.canvasDefault)
                                .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.borderDefault))
                        }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(symbol == nil ? "" : option.title)
                .accessibilityLabel(option.title)
                .accessibilityAddTraits(on ? [.isSelected] : [])
            }
        }
        .background(RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.canvasSubtle))
        .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.borderDefault))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(label)
    }
}

/// A settings row with the label left and the system switch, in Primer's accent, right. The system control
/// keeps keyboard focus, Space to toggle and VoiceOver.
struct PrimerSwitchStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack {
            configuration.label.accessibilityHidden(true)
            Spacer(minLength: 8)
            Toggle(isOn: configuration.$isOn) { configuration.label }
                .labelsHidden()
                .toggleStyle(.switch)
                .tint(Primer.accentFg)
        }
    }
}

/// Primer text input look for plain SwiftUI text fields.
struct PrimerFieldStyle: ViewModifier {
    var focused = false
    func body(content: Content) -> some View {
        content
            .textFieldStyle(.plain)
            .font(Primer.body)
            .padding(.horizontal, 12)
            .frame(minHeight: 30)
            .background(RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.canvasDefault))
            .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(focused ? Primer.accentFg : Primer.borderDefault, lineWidth: focused ? 2 : 1))
    }
}

extension View {
    func primerField(focused: Bool = false) -> some View { modifier(PrimerFieldStyle(focused: focused)) }

    /// Bordered Primer box (Box component).
    func primerBox() -> some View {
        clipShape(RoundedRectangle(cornerRadius: Primer.radius))
            .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.borderDefault))
    }
}

/// Keyboard focus on a selected row: a 2pt accent ring inside its bounds, never a side bar.
struct FocusRing: View {
    var body: some View {
        RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.accentFg, lineWidth: 2).accessibilityHidden(true)
    }
}

extension EnvironmentValues {
    /// True inside the selected row of a `SelectList`.
    @Entry var listRowSelected = false
}

/// A list row's title: semibold when the row is selected, so selection does not rest on colour alone.
struct RowTitle: View {
    var text: String
    @Environment(\.listRowSelected) private var selected
    var body: some View { Text(text).font(selected ? Primer.bodyStrong : Primer.body) }
}

/// A small-caps group header: sidebar groups, Days months.
struct GroupHeader: View {
    var title: String
    var body: some View {
        Text(title.uppercased())
            .font(.system(size: 11, weight: .semibold))
            .kerning(0.6)
            .foregroundStyle(Primer.fgMuted)
            .accessibilityLabel(title)
            .accessibilityAddTraits(.isHeader)
    }
}

/// Primer ProgressBar, thin: `value` from 0 to 1.
struct ProgressBar: View {
    var value: Double
    var body: some View {
        Capsule().fill(Primer.neutralMuted)
            .overlay(alignment: .leading) {
                GeometryReader { geo in Capsule().fill(Primer.accentFg).frame(width: geo.size.width * value.clamped(to: 0...1)) }
            }
            .frame(height: 4)
            .accessibilityHidden(true)
    }
}

struct StatusDot: View {
    var color: Color
    var body: some View { Circle().fill(color).frame(width: 8, height: 8).accessibilityHidden(true) }
}

/// Primer Flash/Banner.
struct Flash<Trailing: View>: View {
    enum Tone { case attention, success, danger, accent }
    var tone: Tone
    var icon: String?
    var text: String
    var detail: String?
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        HStack(spacing: 10) {
            if let icon { Image(systemName: icon).foregroundStyle(iconColor).accessibilityHidden(true) }
            Text(text).foregroundStyle(Primer.fgDefault)
            if let detail { Text(detail).foregroundStyle(Primer.fgMuted) }
            Spacer(minLength: 0)
            trailing()
        }
        .font(Primer.body)
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(RoundedRectangle(cornerRadius: Primer.radius).fill(bg))
        .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(border))
        .accessibilityElement(children: .combine)
    }

    private var bg: Color {
        switch tone {
        case .attention: Primer.attentionSubtle
        case .success: Primer.successSubtle
        case .danger: Primer.dangerSubtle
        case .accent: Primer.accentSubtle
        }
    }

    private var border: Color {
        switch tone {
        case .attention: Primer.attentionMuted
        case .success: Primer.successMuted
        case .danger: Primer.dangerMuted
        case .accent: Primer.accentMuted
        }
    }

    private var iconColor: Color {
        switch tone {
        case .attention: Primer.attentionFg
        case .success: Primer.successFg
        case .danger: Primer.dangerFg
        case .accent: Primer.accentFg
        }
    }
}

extension Flash where Trailing == EmptyView {
    init(tone: Tone, icon: String? = nil, text: String, detail: String? = nil) {
        self.init(tone: tone, icon: icon, text: text, detail: detail) { EmptyView() }
    }
}

/// Loading, empty and error states shared by every screen (P-009).
struct StateView: View {
    enum Kind { case loading(String), empty(String, String), error(String, retry: (() -> Void)?) }
    var kind: Kind

    var body: some View {
        VStack(spacing: 10) {
            switch kind {
            case let .loading(text):
                ProgressView().controlSize(.small)
                Text(text).foregroundStyle(Primer.fgMuted)
            case let .empty(icon, text):
                Image(systemName: icon).font(.system(size: 28, weight: .light)).foregroundStyle(Primer.fgMuted).accessibilityHidden(true)
                Text(text).foregroundStyle(Primer.fgMuted)
            case let .error(text, retry):
                Image(systemName: "exclamationmark.triangle").font(.system(size: 24)).foregroundStyle(Primer.dangerFg).accessibilityHidden(true)
                Text(text).foregroundStyle(Primer.fgDefault)
                if let retry { Button("Retry", action: retry).buttonStyle(.primer) }
            }
        }
        .font(Primer.body)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(24)
    }
}

/// A list with Primer grey selection (no accent bar), a focus ring while it has focus, and arrow-key movement.
/// `scrolls: false` lays the rows out at their natural height inside an outer scroll view. `section` puts a group
/// header above an item whose section differs from the one before (Days' months).
struct SelectList<Item: Identifiable, Row: View>: View {
    var label: String
    var items: [Item]
    @Binding var selection: Item.ID?
    var separators = true
    var scrolls = true
    var section: ((Item) -> String?)? = nil
    @ViewBuilder var row: (Item) -> Row
    @FocusState private var focused: Bool
    /// Keyboard focus sits on the container, which has no press action; VoiceOver focus goes to the selected
    /// row's button instead, so VO-Space presses a row.
    @AccessibilityFocusState private var voiceOver: Item.ID?

    var body: some View {
        ScrollViewReader { proxy in
            Group {
                if scrolls { ScrollView { rows } } else { rows }
            }
            .focusable()
            .focused($focused)
            .focusEffectDisabled()
            .onMoveCommand { direction in
                guard !items.isEmpty else { return }
                let i = items.firstIndex { $0.id == selection } ?? -1
                let next = switch direction {
                case .up: max(i - 1, 0)
                case .down: min(i + 1, items.count - 1)
                default: i
                }
                guard next >= 0 else { return }
                selection = items[next].id
                voiceOver = items[next].id
                proxy.scrollTo(items[next].id)
            }
            .onChange(of: focused) { _, now in if now { voiceOver = selection } }
            // A selection made elsewhere (Freeflow's scroll, the arrows) stays in view.
            .onChange(of: selection) { _, id in if let id, !focused { proxy.scrollTo(id) } }
            .accessibilityLabel(label)
        }
    }

    private var rows: some View {
        LazyVStack(spacing: 0) {
            ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                let on = item.id == selection
                let header = section.flatMap { title in
                    title(item).flatMap { t in index > 0 && title(items[index - 1]) == t ? nil : t }
                }
                VStack(alignment: .leading, spacing: 0) {
                    if let header {
                        GroupHeader(title: header).frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 16).padding(.top, index == 0 ? 4 : 18).padding(.bottom, 6)
                    }
                    Button { selection = item.id; focused = true } label: {
                        row(item)
                            .environment(\.listRowSelected, on)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 16)
                            .padding(.vertical, 10)
                            .background(on ? Primer.neutralMuted : Color.clear)
                            .overlay { if on && focused { FocusRing().padding(2) } }
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .overlay(alignment: .top) { if separators && header == nil { Rectangle().fill(Primer.borderDefault).frame(height: 1) } }
                    .accessibilityFocused($voiceOver, equals: item.id)
                    .accessibilityAddTraits(on ? [.isSelected] : [])
                }
                .accessibilitySortPriority(Double(items.count - index))
                .id(item.id)
            }
        }
    }
}


/// Wraps words onto lines like text, so each word can be its own view (and anchor a popover).
struct FlowLayout: Layout {
    var spacing: CGFloat = 4
    var lineSpacing: CGFloat = 0

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(width: proposal.width ?? .infinity, subviews: subviews)
        return CGSize(width: proposal.width ?? rows.map(\.width).max() ?? 0, height: rows.last.map { $0.y + $0.height } ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for row in arrange(width: bounds.width, subviews: subviews) {
            for (index, x) in row.items {
                subviews[index].place(at: CGPoint(x: bounds.minX + x, y: bounds.minY + row.y), proposal: .unspecified)
            }
        }
    }

    private struct Row { var items: [(Int, CGFloat)] = []; var y: CGFloat = 0; var width: CGFloat = 0; var height: CGFloat = 0 }

    private func arrange(width: CGFloat, subviews: Subviews) -> [Row] {
        var rows: [Row] = [Row()]
        for (i, view) in subviews.enumerated() {
            let size = view.sizeThatFits(.unspecified)
            var row = rows[rows.count - 1]
            let x = row.items.isEmpty ? 0 : row.width + spacing
            if x + size.width > width, !row.items.isEmpty {
                rows.append(Row(y: row.y + row.height + lineSpacing))
                row = rows[rows.count - 1]
                row.items.append((i, 0))
                row.width = size.width
            } else {
                row.items.append((i, x))
                row.width = x + size.width
            }
            row.height = max(row.height, size.height)
            rows[rows.count - 1] = row
        }
        return rows
    }
}
