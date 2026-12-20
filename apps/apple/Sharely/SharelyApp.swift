import SwiftUI

@main
struct SharelyApp: App {
    init() {
        StorePurchases.shared.start()
    }

    var body: some Scene {
        WindowGroup {
            ContentView()
        }
    }
}
