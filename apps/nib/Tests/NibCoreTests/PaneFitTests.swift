import NibCore
import Testing

@Suite struct PaneFitTests {
    let sidebar = PaneFit.Pane(width: 220, min: 180), list = PaneFit.Pane(width: 250, min: 200)

    @Test func roomyWindowsKeepEveryWidth() {
        let fit = PaneFit.fit(window: 1400, sidebar: sidebar, list: list, photo: true)
        #expect(fit.sidebar == 220 && fit.list == 250 && fit.photo)
        #expect(fit.area == 1400 - 221 - 251 - 1)
    }

    @Test func sidebarAndListGiveWayBeforeTheDetailOrPhoto() {
        // 1100: both shrink to their minimums (180 + 200 + 2 + 320 + 1 + 320 = 1023 fits).
        let shrunk = PaneFit.fit(window: 1100, sidebar: sidebar, list: list, photo: true)
        #expect(shrunk.sidebar! < 220 && shrunk.sidebar! >= 180 && shrunk.photo)
        #expect(shrunk.area >= 640, "detail and photo at their minimums")
        // 900: the sidebar collapses; 760: the list too; the photo stays.
        #expect(PaneFit.fit(window: 900, sidebar: sidebar, list: list, photo: true) == .init(sidebar: nil, list: 250, photo: true, area: 900 - 251 - 1))
        #expect(PaneFit.fit(window: 760, sidebar: sidebar, list: list, photo: true) == .init(sidebar: nil, list: nil, photo: true, area: 759))
    }

    @Test func thePhotoCollapsesLastAndTheDetailNeverGoesUnder320() {
        let fit = PaneFit.fit(window: 600, sidebar: sidebar, list: list, photo: true)
        #expect(fit == .init(sidebar: nil, list: nil, photo: false, area: 600))
        for w in stride(from: 300.0, through: 1600, by: 37) {
            let f = PaneFit.fit(window: w, sidebar: sidebar, list: list, photo: true)
            let detail = f.area - (f.photo ? PaneFit.photoMin : 0)
            #expect(detail >= min(PaneFit.detailMin, w), "window \(w)")
        }
    }

    @Test func hiddenPanesNeedNoRoom() {
        #expect(PaneFit.fit(window: 700, sidebar: nil, list: nil, photo: false) == .init(sidebar: nil, list: nil, photo: false, area: 700))
    }
}
