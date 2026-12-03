import AppKit
import NibCore
import SwiftUI

/// Nib's resizable panes: sidebar | list | detail | photo, and under Days the page strip below all but the sidebar.
/// Native split dividers cannot be widened, so these are drawn here with a 13 pt hit area.
enum Pane: Equatable {
    case sidebar, list, photo, strip

    /// Width limits in points. The photo pane's come from `photoRange(in:)`, since it shares space with the detail.
    static let sidebarRange: ClosedRange<CGFloat> = 180...320, sidebarIdeal: CGFloat = 220
    static let listRange: ClosedRange<CGFloat> = 200...380, listIdeal: CGFloat = 250
    /// The photo pane's default share of the detail plus photo area.
    static let photoIdeal = 0.5
    static let detailMin = CGFloat(PaneFit.detailMin)
    /// The page strip's height under Days; the panes above keep at least `aboveStripMin`.
    static let stripRange: ClosedRange<CGFloat> = 112...260, stripIdeal: CGFloat = 140, aboveStripMin: CGFloat = 240

    /// Keep room for the transcript and stop at the width of a height-fitted photo in Review.
    static func photoRange(in area: CGFloat, maximumWidth: CGFloat? = nil) -> ClosedRange<CGFloat> {
        let minimum = min(320, area / 2)
        let maximum = max(minimum, min(area * 0.75, area - detailMin))
        let fitted = min(maximum, maximumWidth ?? maximum)
        return min(minimum, fitted)...fitted
    }

    /// A drag past half the minimum collapses the pane, as NSSplitView does.
    static func collapses(_ proposed: CGFloat, in range: ClosedRange<CGFloat>) -> Bool { proposed < range.lowerBound / 2 }
}

/// A ratio measured from the upright photo, keyed so a previously opened page cannot cap the new page's pane.
struct ReviewPhotoAspect: Equatable, Sendable {
    static let padding: CGFloat = 16
    let pageID: PageID
    let ratio: CGFloat

    func maximumPaneWidth(height: CGFloat) -> CGFloat {
        max(0, height - 2 * Self.padding) * ratio + 2 * Self.padding
    }
}

struct ReviewPhotoAspectKey: PreferenceKey {
    static let defaultValue: ReviewPhotoAspect? = nil

    static func reduce(value: inout ReviewPhotoAspect?, nextValue: () -> ReviewPhotoAspect?) {
        value = nextValue() ?? value
    }
}

extension Comparable {
    func clamped(to range: ClosedRange<Self>) -> Self { min(max(self, range.lowerBound), range.upperBound) }
}

/// The line between two panes: a 1 pt hairline at rest. Hovering its 13 pt hit area brightens the line and fades in a
/// small grip tab at the pointer; dragging turns both accent blue, the tab following the pointer. Double-click
/// restores the default size. VoiceOver adjusts it in 20 pt steps. `axis: .horizontal` is the line above a bottom pane.
struct PaneDivider: View {
    let label: String
    /// The resized pane's width (height for a bottom pane) now.
    let width: CGFloat
    /// +1 when the pane is before the divider (dragging right or down grows it), -1 when after.
    var sign: CGFloat = 1
    var axis: Axis = .vertical
    /// The proposed size while dragging, unclamped.
    let onDrag: (CGFloat) -> Void
    let onEnd: () -> Void
    let onReset: () -> Void
    let onAdjust: (CGFloat) -> Void

    @State private var start: CGFloat?
    @State private var hover = false
    /// The pointer's position along the divider; the tab sits there.
    @State private var pointer: CGFloat?
    @State private var dragStart: CGFloat = 0

    private var vertical: Bool { axis == .vertical }

    var body: some View {
        let dragging = start != nil
        let lit = hover || dragging
        Rectangle()
            .fill(lit ? Primer.borderEmphasis : Primer.borderMuted)
            .frame(width: vertical ? 1 : nil, height: vertical ? nil : 1)
            .overlay {
                GeometryReader { geo in
                    let length = vertical ? geo.size.height : geo.size.width
                    let along = (pointer ?? length / 2).clamped(to: 26...max(26, length - 26))
                    ZStack {
                        // A real view under the tab, so the hit area and its VoiceOver element exist at rest.
                        Color.clear
                        // 2 pt over the 1 pt line, so the panes do not shift while dragging.
                        if dragging { Rectangle().fill(Primer.accentFg).frame(width: vertical ? 2 : nil, height: vertical ? nil : 2) }
                        GripTab(dragging: dragging)
                            .rotationEffect(.degrees(vertical ? 0 : 90))
                            .position(x: vertical ? geo.size.width / 2 : along, y: vertical ? along : geo.size.height / 2)
                            .opacity(lit ? 1 : 0)
                            .animation(.easeOut(duration: lit ? 0.12 : 0.2), value: lit)
                            .accessibilityHidden(true)
                    }
                }
                .frame(width: vertical ? 13 : nil, height: vertical ? nil : 13)
                .background(ResizeCursorArea(cursor: vertical ? .resizeLeftRight : .resizeUpDown))
                .contentShape(Rectangle())
                .onContinuousHover { phase in
                    switch phase {
                    case let .active(point):
                        hover = true
                        if start == nil { pointer = vertical ? point.y : point.x }
                    case .ended:
                        hover = false
                    }
                }
                .gesture(
                    DragGesture(minimumDistance: 1, coordinateSpace: .global)
                        .onChanged { value in
                            if start == nil {
                                start = width
                                dragStart = pointer ?? 0
                            }
                            pointer = dragStart + (vertical ? value.translation.height : value.translation.width)
                            (vertical ? NSCursor.resizeLeftRight : NSCursor.resizeUpDown).set()
                            onDrag((start ?? width) + sign * (vertical ? value.translation.width : value.translation.height))
                        }
                        .onEnded { _ in
                            start = nil
                            onEnd()
                        }
                )
                .simultaneousGesture(TapGesture(count: 2).onEnded(onReset))
                .accessibilityElement()
                .accessibilityLabel(label)
                .accessibilityValue("\(Int(width.rounded())) points")
                .accessibilityAdjustableAction { direction in
                    switch direction {
                    case .increment: onAdjust(20)
                    case .decrement: onAdjust(-20)
                    @unknown default: break
                    }
                }
            }
            .zIndex(1)
    }
}

/// The divider's grip: an 8 × 36 pt tab with three dots, grey on hover, accent while dragging.
private struct GripTab: View {
    let dragging: Bool
    var body: some View {
        RoundedRectangle(cornerRadius: 4)
            .fill(dragging ? Primer.accentFg : Primer.borderDefault)
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(dragging ? Primer.accentFg : Primer.borderEmphasis))
            .overlay {
                VStack(spacing: 3) {
                    ForEach(0..<3, id: \.self) { _ in
                        Circle().fill(dragging ? Color.black.opacity(0.55) : Primer.fgMuted).frame(width: 2, height: 2)
                    }
                }
            }
            .frame(width: 8, height: 36)
    }
}

/// The resize cursor across the divider's hit area. AppKit cursor rects hold against the panes' own cursors; the
/// view never takes clicks.
private struct ResizeCursorArea: NSViewRepresentable {
    var cursor = NSCursor.resizeLeftRight

    final class Area: NSView {
        var cursor = NSCursor.resizeLeftRight
        override func resetCursorRects() { addCursorRect(bounds, cursor: cursor) }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }

    func makeNSView(context: Context) -> Area { Area() }
    func updateNSView(_ view: Area, context: Context) {
        view.cursor = cursor
        view.window?.invalidateCursorRects(for: view)
    }
}
