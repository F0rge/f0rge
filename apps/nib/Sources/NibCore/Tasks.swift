import Foundation

/// A task as written in one document.
public struct TaskOccurrence: Sendable, Hashable {
    public var documentID: String
    public var date: JournalDate?
    public var state: TaskState
    public var text: String
}

/// A task followed across migrations: each re-entry after a move is another occurrence.
public struct TrackedTask: Sendable, Hashable {
    public var occurrences: [TaskOccurrence]

    public var text: String { occurrences.last!.text }
    public var state: TaskState { occurrences.last!.state }
    public var timesMoved: Int { occurrences.filter { $0.state == .moved }.count }

    /// Tasks from signifier meanings, in document order. A moved or scheduled task links to its
    /// most similar re-entry in a later document.
    // ponytail: O(tasks x pending) scan with word-overlap similarity; fine for a few thousand tasks.
    public static func derive(from documents: [JournalDocument], profile: JournalProfile) -> [TrackedTask] {
        var tasks: [TrackedTask] = []
        for doc in documents {
            let date: JournalDate? = if case let .day(d) = doc.kind { d } else { nil }
            for entry in doc.entries {
                guard let symbol = entry.signifier, case let .task(state)? = profile.signifier(for: symbol)?.meaning else { continue }
                let occurrence = TaskOccurrence(documentID: doc.id, date: date, state: state, text: entry.text)
                let words = entry.text.split(separator: " ").map(String.init)
                let best = tasks.indices
                    .filter { [.moved, .scheduled].contains(tasks[$0].state) && tasks[$0].occurrences.last!.documentID != doc.id }
                    .map { ($0, Words.similarity(tasks[$0].text.split(separator: " ").map(String.init), words)) }
                    .filter { $0.1 >= linkThreshold }
                    .max { $0.1 < $1.1 }
                if let (i, _) = best { tasks[i].occurrences.append(occurrence) } else { tasks.append(TrackedTask(occurrences: [occurrence])) }
            }
        }
        return tasks
    }

    static let linkThreshold = 0.7
}
