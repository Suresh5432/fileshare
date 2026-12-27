import SwiftUI

/// Shown once, on the first launch.
struct WelcomeView: View {
    let done: () -> Void

    var body: some View {
        ScrollView {
            VStack(spacing: 16) {
                VStack(spacing: 12) {
                    Logo(size: 84)
                    Text("Welcome to Sharely").font(.largeTitle.bold())
                    Hint("Send photos, videos and files, fast and private.")
                }
                .padding(.vertical, 28)
                Card {
                    point("wifi", 0xDFF5E8, 0x0B6B38, "People beside you", "On the same Wi-Fi, no internet and no size limit. iOS asks once whether Sharely may use your local network.")
                    Divider().padding(.horizontal, 14)
                    point("person.2", 0xE4E9FF, 0x3347DD, "Friends far away", "They get it as soon as they are back online")
                    Divider().padding(.horizontal, 14)
                    point("lock", 0xECE9FF, 0x5B48DB, "Only for them", "Files are locked on your phone. Nobody else can open them, not even we")
                }
            }
            .padding(16)
        }
        .background(Color.page.ignoresSafeArea())
        .safeAreaInset(edge: .bottom) {
            Button("Get started", action: done)
                .buttonStyle(BigButtonStyle())
                .padding(16)
                .background(Color.page)
        }
        .interactiveDismissDisabled()
    }

    private func point(_ symbol: String, _ back: UInt32, _ ink: UInt32, _ title: String, _ text: String) -> some View {
        HStack(spacing: 12) {
            Badge(symbol: symbol, back: Color(hex: back), ink: Color(hex: ink))
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.headline)
                Text(text).font(.footnote).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .padding(14)
        .accessibilityElement(children: .combine)
    }
}
