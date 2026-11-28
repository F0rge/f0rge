import Foundation
import SQLite3

/// `description` keeps SQLite's code and message for logs; `errorDescription` is the sentence to show.
public struct SQLiteError: LocalizedError, Sendable, Equatable, CustomStringConvertible {
    public var code: Int32
    public var message: String
    public var description: String { "SQLite \(code): \(message)" }

    /// A row points at a page or notebook that does not exist (SQLITE_CONSTRAINT_FOREIGNKEY).
    public static let foreignKey = SQLiteError(code: 787, message: "FOREIGN KEY constraint failed")
    /// The library's schema version is above `Schema.latestVersion`. Code -1: Journal's own, not SQLite's.
    public static let newerSchema = SQLiteError(code: -1, message: "library schema is newer than this app")

    public var errorDescription: String? {
        if self == .newerSchema { return "This library was created by a newer version of Journal." }
        switch code & 0xFF { // extended codes carry the primary code in the low byte
        case SQLITE_CONSTRAINT where code == Self.foreignKey.code: return "The page or notebook this belongs to no longer exists."
        case SQLITE_CONSTRAINT: return "The library refused a change that would leave it inconsistent."
        case SQLITE_BUSY, SQLITE_LOCKED: return "The library is in use by another copy of Journal. Try again."
        case SQLITE_READONLY, SQLITE_PERM, SQLITE_AUTH: return "Journal cannot write to the library. Check the folder's permissions."
        case SQLITE_FULL: return "There is not enough disk space to save the library."
        case SQLITE_CANTOPEN: return "The library could not be opened. Check that its folder still exists."
        case SQLITE_CORRUPT, SQLITE_NOTADB: return "The library file is damaged or is not a Journal library."
        case SQLITE_IOERR: return "The library could not be read from or written to disk."
        default: return "The library contains something this version of Journal cannot read."
        }
    }
}

/// Thin wrapper over the SQLite3 C API. Not thread-safe: `SQLiteStore` owns it inside an actor.
final class Database {
    private var handle: OpaquePointer?

    init(url: URL) throws {
        let flags = SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE
        let rc = sqlite3_open_v2(url.path, &handle, flags, nil)
        guard rc == SQLITE_OK else {
            let error = SQLiteError(code: rc, message: handle.map { String(cString: sqlite3_errmsg($0)) } ?? "cannot open")
            sqlite3_close_v2(handle)
            throw error
        }
        sqlite3_busy_timeout(handle, 5_000)
        sqlite3_extended_result_codes(handle, 1)
    }

    deinit { sqlite3_close_v2(handle) }

    /// Runs one or more statements without parameters.
    func execute(_ sql: String) throws {
        try check(sqlite3_exec(handle, sql, nil, nil, nil))
    }

    /// Runs one statement with positional `?` parameters.
    func run(_ sql: String, _ args: [Any?] = []) throws {
        try withStatement(sql, args) { stmt in
            var rc = sqlite3_step(stmt)
            while rc == SQLITE_ROW { rc = sqlite3_step(stmt) }
            try check(rc, done: SQLITE_DONE)
        }
    }

    func query<T>(_ sql: String, _ args: [Any?] = [], _ read: (Row) throws -> T) throws -> [T] {
        try withStatement(sql, args) { stmt in
            var rows: [T] = []
            var rc = sqlite3_step(stmt)
            while rc == SQLITE_ROW {
                rows.append(try read(Row(stmt: stmt)))
                rc = sqlite3_step(stmt)
            }
            try check(rc, done: SQLITE_DONE)
            return rows
        }
    }

    /// Rolls back if `body` throws.
    func transaction<T>(_ body: () throws -> T) throws -> T {
        try execute("BEGIN IMMEDIATE")
        do {
            let result = try body()
            try execute("COMMIT")
            return result
        } catch {
            try? execute("ROLLBACK")
            throw error
        }
    }

    private func withStatement<T>(_ sql: String, _ args: [Any?], _ body: (OpaquePointer) throws -> T) throws -> T {
        var stmt: OpaquePointer?
        try check(sqlite3_prepare_v2(handle, sql, -1, &stmt, nil))
        defer { sqlite3_finalize(stmt) }
        for (i, arg) in args.enumerated() { try bind(arg, at: Int32(i + 1), stmt) }
        return try body(stmt!)
    }

    private static let transient = unsafeBitCast(-1, to: sqlite3_destructor_type.self)

    private func bind(_ value: Any?, at i: Int32, _ stmt: OpaquePointer?) throws {
        let rc: Int32
        switch value {
        case nil: rc = sqlite3_bind_null(stmt, i)
        case let v as Int: rc = sqlite3_bind_int64(stmt, i, Int64(v))
        case let v as Double: rc = sqlite3_bind_double(stmt, i, v)
        case let v as String: rc = sqlite3_bind_text(stmt, i, v, -1, Self.transient)
        case let v as UUID: rc = sqlite3_bind_text(stmt, i, v.uuidString, -1, Self.transient)
        // ponytail: seconds since Foundation's 2001 reference date, so a Date round-trips exactly.
        case let v as Date: rc = sqlite3_bind_double(stmt, i, v.timeIntervalSinceReferenceDate)
        default: preconditionFailure("Unsupported SQLite parameter \(type(of: value!))")
        }
        try check(rc)
    }

    private func check(_ rc: Int32, done: Int32 = SQLITE_OK) throws {
        guard rc == done else { throw SQLiteError(code: rc, message: String(cString: sqlite3_errmsg(handle))) }
    }
}

/// The current row of a stepping statement, read by column index.
struct Row {
    let stmt: OpaquePointer

    func isNull(_ i: Int32) -> Bool { sqlite3_column_type(stmt, i) == SQLITE_NULL }
    func int(_ i: Int32) -> Int { Int(sqlite3_column_int64(stmt, i)) }
    func double(_ i: Int32) -> Double { sqlite3_column_double(stmt, i) }
    func text(_ i: Int32) -> String { sqlite3_column_text(stmt, i).map { String(cString: $0) } ?? "" }
    func optionalText(_ i: Int32) -> String? { isNull(i) ? nil : text(i) }
    func optionalInt(_ i: Int32) -> Int? { isNull(i) ? nil : int(i) }
    func uuid(_ i: Int32) throws -> UUID {
        guard let id = UUID(uuidString: text(i)) else { throw SQLiteError(code: SQLITE_MISMATCH, message: "bad UUID \(text(i))") }
        return id
    }
    func date(_ i: Int32) -> Date { Date(timeIntervalSinceReferenceDate: double(i)) }
}
