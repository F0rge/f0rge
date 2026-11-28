import JournalCore
import SwiftUI

@main
struct JournalApp: App {
    var body: some Scene {
        WindowGroup { Text("Journal \(JournalCore.version)").padding() }
    }
}
