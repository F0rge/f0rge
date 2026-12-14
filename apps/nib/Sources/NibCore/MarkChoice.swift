extension JournalProfile {
    /// Tasks and notes replace the base mark. Modifiers and sub-items toggle independently,
    /// keeping a known base. A lone sub-item can itself become a prefix when a task is added.
    public func choosing(_ signifier: Signifier, in marks: String) -> String {
        let symbols = marks.split(whereSeparator: \.isWhitespace).map(String.init)
        var result = symbols.filter {
            let meaning = self.signifier(for: $0)?.meaning
            return meaning == .modifier || meaning == .subItem
        }
        switch signifier.meaning {
        case .task, .note:
            result.append(signifier.symbol)
        case .modifier, .subItem:
            if result.contains(signifier.symbol) {
                return symbols.filter { $0 != signifier.symbol }.joined(separator: " ")
            }
            if signifier.meaning == .modifier { result.insert(signifier.symbol, at: 0) }
            else { result.append(signifier.symbol) }
            // A new prefix can replace an unknown mark on its own.
            if let base = symbols.last, self.signifier(for: base) != nil, !result.contains(base) {
                result.append(base)
            }
        }
        return result.joined(separator: " ")
    }

    /// Dropping a mark can turn the first word into a mark or the line into a heading or page number.
    public func canApply(marks: String, to text: String) -> Bool {
        let lines = ParsedPage(parsing: [marks, text].joined(separator: " "), profile: self).lines
        return lines.count == 1 && lines[0].kind != .heading && lines[0].marks == marks
    }

    /// Read stacked marks in written order, even when a symbol has no configured name.
    public func markName(_ marks: String) -> String {
        let names = marks.split(whereSeparator: \.isWhitespace).map { part in
            let symbol = String(part)
            if symbol == Self.unknownSymbol { return "Unknown mark" }
            guard let name = signifier(for: symbol)?.name, !name.allSatisfy(\.isWhitespace) else { return symbol }
            return name
        }
        return names.isEmpty ? "No mark" : names.joined(separator: ", ")
    }
}
