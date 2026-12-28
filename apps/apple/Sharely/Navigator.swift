import SwiftUI

enum Tab: Hashable { case home, chats, people, me }

/// A screen reached from a tab.
enum Place: Hashable { case history, links, notes, folders, devices, account, settings, contacts, notices, connection }

/// What covers the tabs until it is closed.
enum Over: String, Identifiable {
    case send, receive
    var id: String { rawValue }
}

/// The steps of sending after choosing files, and what opens over the last one.
enum Step: Hashable { case to, sending, invite, history }

/// Where the user is.
@MainActor
final class Navigator: ObservableObject {
    static let shared = Navigator()

    @Published var tab = Tab.home
    @Published var home: [Place] = []
    @Published var people: [Place] = []
    @Published var me: [Place] = []
    @Published var over: Over?
    @Published var steps: [Step] = []
    /// What the Select files screen starts with.
    @Published var kind = Kind.images
    /// Whom the chosen files go to at once, when the user started from a person.
    var sendTo: Receiver?
    /// A file to make a link for, a link and someone's code, on their way to their screens.
    @Published var linkFile: URL?
    @Published var scannedLink: String?
    @Published var scannedCode: String?

    func select(_ kind: Kind, to: Receiver? = nil) {
        sendTo = to
        self.kind = kind
        steps = []
        over = .send
    }

    func send(at step: Step) {
        steps = [step]
        over = .send
    }

    func openChat(_ key: String) {
        over = nil
        tab = .chats
        Chats.shared.open = key
    }

    func open(_ place: Place, in tab: Tab = .me) {
        over = nil
        self.tab = tab
        switch tab {
        case .home: home = [place]
        case .people: people = [place]
        default: me = [place]
        }
    }

    /// A QR code: a Sharely link, a web page of Sharely, or someone's code. Returns what is
    /// wrong with it, if it is none of these.
    func scanned(_ text: String) -> String? {
        let hex = CharacterSet(charactersIn: "0123456789abcdefABCDEF")
        if [64, 128].contains(text.count), text.unicodeScalars.allSatisfy(hex.contains) {
            scannedCode = text
            open(.contacts, in: .people)
            return nil
        }
        guard let url = URL(string: text), url.scheme == "https" else { return "That is not a Sharely code." }
        let server = Sharely.shared.serverUrl.flatMap { URL(string: $0)?.host }
        if url.host == server, url.path.hasPrefix("/l/nearby") {
            switch readNearbyCode(text: text) {
            case .room(let code)?:
                Rooms.shared.seek(code)
                if Selection.shared.files.isEmpty { select(.images) } else if steps.last != .to { send(at: .to) }
            case .connection(let id)?:
                open(.connection, in: .home)
                let user = UUID()
                Rooms.shared.enter(user, receiving: false)
                Rooms.shared.join(id)
                Rooms.shared.leave(user)
            case nil:
                return "That is not a Sharely code."
            }
            return nil
        }
        let id = url.path.dropFirst(3)
        if url.path.hasPrefix("/l/"), id.count == 32, id.unicodeScalars.allSatisfy(hex.contains) {
            scannedLink = text
            open(.links, in: .home)
            return nil
        }
        return "That is not a Sharely code."
    }
}

/// A button that scans a QR code and goes where it leads. Absent without a camera for it.
struct ScanButton: View {
    @State private var scanning = false
    @State private var problem: String?

    var body: some View {
        if canScanQrCodes {
            Button { scanning = true } label: { Label("Scan", systemImage: "qrcode.viewfinder").labelStyle(.titleAndIcon) }
                .buttonStyle(PillStyle(strong: true))
                .qrScanner(isPresented: $scanning) { problem = Navigator.shared.scanned($0) }
                .alert(problem ?? "", isPresented: shown($problem)) { Button("OK", role: .cancel) {} }
        }
    }
}

extension View {
    /// The screens that the rows of a tab lead to.
    func places() -> some View {
        navigationDestination(for: Place.self) { place in
            switch place {
            case .history: HistoryView().navigationTitle("Files")
            case .links: LinksView().navigationTitle("Links")
            case .notes: NotesPage()
            case .folders: FoldersView().navigationTitle("My folders")
            case .devices: AccountView(devicesOnly: true).navigationTitle("My devices")
            case .account: AccountPage(settings: false)
            case .settings: AccountPage(settings: true)
            case .notices: NoticesView()
            case .connection: ConnectionView()
            case .contacts: ContactsView().navigationTitle("My code and contacts")
            }
        }
    }
}

/// Notes, and the clipboard beside them.
private struct NotesPage: View {
    @State private var clipboard = false

    var body: some View {
        VStack(spacing: 0) {
            Halves(first: "Notes", second: "Clipboard", isSecond: $clipboard)
            if clipboard { ClipboardView() } else { NotesView() }
        }
        .background(Color.page.ignoresSafeArea())
        .navigationTitle("Notes and clipboard")
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct AccountPage: View {
    @State private var settings: Bool

    init(settings: Bool) { _settings = State(initialValue: settings) }

    var body: some View {
        VStack(spacing: 0) {
            Halves(first: "Account", second: "Settings", isSecond: $settings)
            if settings { SettingsView() } else { AccountView(devicesOnly: false) }
        }
        .background(Color.page.ignoresSafeArea())
        .navigationTitle("Account and settings")
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct Halves: View {
    let first: String
    let second: String
    @Binding var isSecond: Bool

    var body: some View {
        Picker("Show", selection: $isSecond) {
            Text(first).tag(false)
            Text(second).tag(true)
        }
        .pickerStyle(.segmented)
        .padding(.horizontal, 16)
        .padding(.top, 8)
    }
}
