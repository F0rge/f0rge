import Foundation

/// Small text helpers shared by the diff, glossary and task linking.
enum Words {
    /// Lowercased letters and digits only: case and punctuation never count as a disagreement.
    static func normalized(_ s: String) -> String {
        String(String.UnicodeScalarView(s.lowercased().unicodeScalars.filter(CharacterSet.alphanumerics.contains)))
    }

    /// Leading punctuation, the word itself, trailing punctuation. A trailing possessive `'s` or `’s` counts as
    /// trailing punctuation: "(Ana's)," is ("(", "Ana", "'s),").
    static func splitCore(_ token: String) -> (prefix: String, core: String, suffix: String) {
        let isWord: (Character) -> Bool = { $0.isLetter || $0.isNumber }
        guard let first = token.firstIndex(where: isWord), var last = token.lastIndex(where: isWord) else {
            return (token, "", "")
        }
        let core = token[first...last]
        if core.count > 2, ["'s", "’s", "'S", "’S"].contains(where: core.hasSuffix) { last = token.index(last, offsetBy: -2) }
        return (String(token[..<first]), String(token[first...last]), String(token[token.index(after: last)...]))
    }

    /// The form a word is matched in against the glossary (misreads, fixes, near-matches, mentions):
    /// normalized, without a possessive, so "Ana's" matches the term "Ana".
    static func matchKey(_ token: String) -> String { normalized(splitCore(token).core) }

    /// Index pairs of a longest common subsequence.
    // ponytail: O(n*m) table; fine for journal lines and task lists, not for whole books.
    static func lcs<T: Equatable>(_ a: [T], _ b: [T]) -> [(Int, Int)] {
        let n = a.count, m = b.count
        guard n > 0, m > 0 else { return [] }
        var t = Array(repeating: Array(repeating: 0, count: m + 1), count: n + 1)
        for i in stride(from: n - 1, through: 0, by: -1) {
            for j in stride(from: m - 1, through: 0, by: -1) {
                t[i][j] = a[i] == b[j] ? t[i + 1][j + 1] + 1 : max(t[i + 1][j], t[i][j + 1])
            }
        }
        var pairs: [(Int, Int)] = []
        var i = 0, j = 0
        while i < n, j < m {
            if a[i] == b[j] { pairs.append((i, j)); i += 1; j += 1 }
            else if t[i + 1][j] >= t[i][j + 1] { i += 1 }
            else { j += 1 }
        }
        return pairs
    }

    /// Dice similarity of normalized word lists via LCS, 0...1.
    static func similarity(_ a: [String], _ b: [String]) -> Double {
        let na = a.map(normalized).filter { !$0.isEmpty }, nb = b.map(normalized).filter { !$0.isEmpty }
        if na.isEmpty && nb.isEmpty { return 1 }
        return 2 * Double(lcs(na, nb).count) / Double(na.count + nb.count)
    }

    static func editDistance(_ a: String, _ b: String) -> Int {
        let a = Array(a), b = Array(b)
        guard !a.isEmpty else { return b.count }
        guard !b.isEmpty else { return a.count }
        var prev = Array(0...b.count)
        for i in 1...a.count {
            var cur = [i] + Array(repeating: 0, count: b.count)
            for j in 1...b.count {
                cur[j] = min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (a[i - 1] == b[j - 1] ? 0 : 1))
            }
            prev = cur
        }
        return prev[b.count]
    }
}
