import SwiftUI

@main
struct SharelyApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate

    init() {
        StorePurchases.shared.start()
        // Reconnects to uploads still running from an earlier launch, including
        // when iOS launches the app in the background only to report them.
        _ = BackgroundUploads.shared
        CrashReports.shared.start()
    }

    var body: some Scene {
        WindowGroup {
            ContentView()
                .tint(Color.sharely)
                .task {
                    // Hand unfinished mailbox sends to the uploader again, with
                    // fresh URLs.
                    _ = try? await Sharely.shared.call { try $0.resumeBackgroundSends() }
                }
        }
    }
}
