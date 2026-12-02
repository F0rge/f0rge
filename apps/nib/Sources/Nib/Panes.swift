import AppKit
import NibCore
import SwiftUI

/// Nib's resizable panes: sidebar | list | detail | photo. Native split dividers cannot be widened, so these are
/// drawn here with a 13 pt hit area.
enum Pane: Equatable {
    case sidebar, list, photo

    /// Width limits in points. The photo pane's come from `photoRange(in:)`, since it shares space with the detail.
    static let sidebarRange: ClosedRange<CGFloat> = 180...320, sidebarIdeal: CGFloat = 220
    static let listRange: ClosedRange<CGFloat> = 200...380, listIdeal: CGFloat = 250
    /// The photo pane's default share of the detail plus photo area.
    static let photoIdeal = 0.5
    static let detailMin = CGFloat(PaneFit.detailMin)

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
/// small grip tab at the pointer's height; dragging turns both accent blue, the tab following the pointer. Double-click
/// restores the default width. VoiceOver adjusts it in 20 pt steps.
struct PaneDivider: View {
    let label: String
    /// The resized pane's width now.
    let width: CGFloat
    /// +1 when the pane is before the divider (dragging right widens it), -1 when after.
    var sign: CGFloat = 1
    /// The proposed width while dragging, unclamped.
    let onDrag: (CGFloat) -> Void
    let onEnd: () -> Void
    let onReset: () -> Void
    let onAdjust: (CGFloat) -> Void

    @State private var start: CGFloat?
    @State private var hover = false
    /// The pointer's height in the divider; the tab sits there.
    @State private var pointerY: CGFloat?
    @State private var dragStartY: CGFloat = 0

    var body: some View {
        let dragging = start != nil
        let lit = hover || dragging
        Rectangle()
            .fill(lit ? Primer.borderEmphasis : Primer.borderMuted)
            .frame(width: 1)
            .overlay {
                GeometryReader { geo in
                    ZStack {
                        // A real view under the tab, so the hit area and its VoiceOver element exist at rest.
                        Color.clear
                        // 2 pt over the 1 pt line, so the panes do not shift while dragging.
                        if dragging { Rectangle().fill(Primer.accentFg).frame(width: 2) }
                        GripTab(dragging: dragging)
                            .position(x: geo.size.width / 2,
                                      y: (pointerY ?? geo.size.height / 2).clamped(to: 26...max(26, geo.size.height - 26)))
                            .opacity(lit ? 1 : 0)
                            .animation(.easeOut(duration: lit ? 0.12 : 0.2), value: lit)
                            .accessibilityHidden(true)
                    }
                }
                .frame(width: 13)
                .background(ResizeCursorArea())
                .contentShape(Rectangle())
                .onContinuousHover { phase in
                    switch phase {
                    case let .active(point):
                        hover = true
                        if start == nil { pointerY = point.y }
                    case .ended:
                        hover = false
                    }
                }
                .gesture(
                    DragGesture(minimumDistance: 1, coordinateSpace: .global)
                        .onChanged { value in
                            if start == nil {
                                start = width
                                dragStartY = pointerY ?? 0
                            }
                            pointerY = dragStartY + value.translation.height
                            NSCursor.resizeLeftRight.set()
                            onDrag((start ?? width) + sign * value.translation.width)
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
    final class Area: NSView {
        override func resetCursorRects() { addCursorRect(bounds, cursor: .resizeLeftRight) }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }

    func makeNSView(context: Context) -> Area { Area() }
    func updateNSView(_ view: Area, context: Context) { view.window?.invalidateCursorRects(for: view) }
}
