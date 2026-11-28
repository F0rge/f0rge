import JournalCore
import SwiftUI

struct TasksView: View {
    enum Tab: String, CaseIterable { case open = "Open", migrated = "Migrated", done = "Done" }

    @Environment(AppModel.self) private var model
    @State private var tab = Tab.open
    @State private var filter = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Spacer()
                TextField("Filter", text: $filter).primerField().frame(width: 220).accessibilityLabel("Filter tasks")
            }
            HStack(spacing: 8) {
                ForEach(Tab.allCases, id: \.self) { t in
                    Button { tab = t } label: {
                        HStack(spacing: 6) {
                            Text(t.rawValue).font(tab == t ? Primer.bodyStrong : Primer.body)
                                .foregroundStyle(tab == t ? Primer.fgDefault : Primer.fgMuted)
                            Counter(value: tasks(t).count)
                        }
                        .padding(.horizontal, 8).padding(.top, 8).padding(.bottom, 10)
                        .overlay(alignment: .bottom) { if tab == t { Rectangle().fill(Color(red: 0.99, green: 0.55, blue: 0.45)).frame(height: 2) } }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(tab == t ? [.isSelected] : [])
                }
            }
            .overlay(alignment: .bottom) { Rectangle().fill(Primer.borderDefault).frame(height: 1) }
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Task state")

            let rows = tasks(tab).filter { filter.isEmpty || $0.text.localizedCaseInsensitiveContains(filter) }
            if rows.isEmpty {
                StateView(kind: .empty("checklist", filter.isEmpty ? (model.days.isEmpty ? "Tasks appear once pages are reviewed" : "Nothing here") : "No matches"))
            } else {
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(Array(rows.enumerated()), id: \.offset) { i, task in
                            row(task)
                                .overlay(alignment: .top) { if i > 0 { Rectangle().fill(Primer.borderDefault).frame(height: 1) } }
                        }
                    }
                    .primerBox()
                }
            }
        }
        .padding(.horizontal, 24).padding(.vertical, 20)
        .frame(maxWidth: 980, maxHeight: .infinity, alignment: .topLeading)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Primer.canvasDefault)
        .navigationTitle("Tasks")
    }

    private func tasks(_ tab: Tab) -> [TrackedTask] {
        model.tasks.filter {
            switch tab {
            case .open: $0.state == .open || $0.state == .scheduled
            case .migrated: $0.state == .moved
            case .done: $0.state == .done || $0.state == .cancelled
            }
        }.reversed()
    }

    private func row(_ task: TrackedTask) -> some View {
        let last = task.occurrences.last!
        let symbol = model.profile.signifiers.first { $0.meaning == .task(task.state) }?.symbol ?? "·"
        return HStack(spacing: 12) {
            Text(symbol).font(Primer.mono).foregroundStyle(Primer.fgMuted).frame(width: 16).accessibilityLabel(task.state.rawValue)
            Text(task.text).font(Primer.body).foregroundStyle(Primer.fgDefault).frame(maxWidth: .infinity, alignment: .leading)
            if task.timesMoved > 0 { PrimerLabel(text: "moved \(task.timesMoved)×", tone: .attention) }
            Button(last.date.map(DayFormat.short) ?? "Undated") { model.openDay(last.documentID) }
                .buttonStyle(.plain).font(Primer.small).foregroundStyle(Primer.fgMuted).frame(minWidth: 72, alignment: .trailing)
                .accessibilityLabel("Open \(last.date.map(DayFormat.long) ?? "day")")
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
    }
}
