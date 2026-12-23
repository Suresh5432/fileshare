import SwiftUI

struct ContentView: View {
    @AppStorage(AppSettings.welcomedKey) private var welcomed = false
    @Environment(\.scenePhase) private var phase
    @State private var selected = "Nearby"

    var body: some View {
        if let message = Sharely.shared.openError {
            NavigationStack {
                StartupProblemView(message: message)
                    .navigationTitle("Startup problem")
            }
        } else {
            TabView(selection: $selected) {
                tab(NearbyView(), "Nearby", "wifi")
                tab(InboxView(), "Inbox", "tray")
                tab(PeopleView(), "People", "person.2")
                tab(LinksView(), "Links", "link")
                tab(ClipboardView(), "Clipboard", "doc.on.clipboard")
                tab(NotesView(), "Notes", "note.text")
                tab(FoldersView(), "Folders", "folder")
                tab(HistoryView(), "History", "clock.arrow.circlepath")
                tab(SettingsView(), "Settings", "gearshape")
                tab(AccountView(), "Account", "person.crop.circle")
            }
            .fullScreenCover(isPresented: Binding(get: { !welcomed }, set: { welcomed = !$0 })) {
                WelcomeView { welcomed = true }
            }
            // Files shared from another app wait to be sent from here.
            .onChange(of: phase) { now in
                switch now {
                case .active:
                    // The screens take over; a file cut short goes on from there.
                    BackgroundWork.shared.stop()
                    lookForSharedFiles()
                case .background:
                    BackgroundWork.shared.schedule()
                default:
                    break
                }
            }
            .onAppear { lookForSharedFiles() }
        }
    }

    private func lookForSharedFiles() {
        SharedFolder.tidy()
        if SharedFiles.shared.refresh() { selected = "Inbox" }
    }

    private func tab<Content: View>(_ content: Content, _ title: String, _ symbol: String) -> some View {
        NavigationStack {
            content.navigationTitle(title)
        }
        .tabItem { Label(title, systemImage: symbol) }
        .tag(title)
    }
}
