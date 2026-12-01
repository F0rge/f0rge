import Foundation

/// How Nib's panes fit the window: the detail keeps `detailMin` and a shown photo pane `photoMin`. To make room the
/// sidebar shrinks to its minimum, then the list; then the sidebar collapses, then the list; the photo pane collapses
/// last. Collapsing here is for this width only: the panes come back when the window grows.
public enum PaneFit {
    public static let detailMin = 320.0
    public static let photoMin = 320.0
    /// A divider's width.
    static let divider = 1.0

    public struct Pane: Equatable, Sendable {
        public var width: Double
        public var min: Double
        public init(width: Double, min: Double) {
            self.width = width
            self.min = Swift.min(min, width)
        }
    }

    public struct Fit: Equatable, Sendable {
        public var sidebar: Double?
        public var list: Double?
        public var photo: Bool
        /// What is left for the detail and the photo pane (with its divider taken off).
        public var area: Double

        public init(sidebar: Double?, list: Double?, photo: Bool, area: Double) {
            self.sidebar = sidebar
            self.list = list
            self.photo = photo
            self.area = area
        }
    }

    /// `sidebar` and `list` nil when hidden; `photo` whether the photo pane is shown.
    public static func fit(window: Double, sidebar: Pane?, list: Pane?, photo: Bool) -> Fit {
        var s = sidebar, l = list, p = photo
        func used(atMin: Bool) -> Double {
            (s.map { (atMin ? $0.min : $0.width) + divider } ?? 0) + (l.map { (atMin ? $0.min : $0.width) + divider } ?? 0)
                + detailMin + (p ? photoMin + divider : 0)
        }
        // What stays: even at their minimums, the sidebar goes first, then the list, then the photo.
        if used(atMin: true) > window { s = nil }
        if used(atMin: true) > window { l = nil }
        if used(atMin: true) > window { p = false }
        // Then the panes that stay shrink, the sidebar first.
        if let x = s, used(atMin: false) > window { s = Pane(width: max(x.min, x.width - (used(atMin: false) - window)), min: x.min) }
        if let x = l, used(atMin: false) > window { l = Pane(width: max(x.min, x.width - (used(atMin: false) - window)), min: x.min) }
        let area = window - (s.map { $0.width + divider } ?? 0) - (l.map { $0.width + divider } ?? 0) - (p ? divider : 0)
        return Fit(sidebar: s?.width, list: l?.width, photo: p, area: area)
    }
}
