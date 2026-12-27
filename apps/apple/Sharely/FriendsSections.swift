import Contacts
import SwiftUI

/// Contacts who use Sharely, found by their email addresses.
private enum AddressBook {
    /// At most as many as the server looks for at once.
    private static let most = 1000
    private static let key = "sharely.contacts-found"

    private struct Found: Codable {
        struct Person: Codable {
            let contact: String
            let user: String
            let name: String
            let avatar: UInt16?
        }

        let account: Data
        let at: Date
        let people: [Person]
    }

    static var allowed: Bool { CNContactStore.authorizationStatus(for: .contacts) == .authorized }

    static func ask() async -> Bool {
        (try? await CNContactStore().requestAccess(for: .contacts)) ?? false
    }

    private static func emails() throws -> [String] {
        var emails: Set<String> = []
        let request = CNContactFetchRequest(keysToFetch: [CNContactEmailAddressesKey as CNKeyDescriptor])
        try CNContactStore().enumerateContacts(with: request) { contact, stop in
            for address in contact.emailAddresses {
                let email = (address.value as String).trimmingCharacters(in: .whitespaces).lowercased()
                if email.contains("@") { emails.insert(email) }
            }
            if emails.count >= most { stop.pointee = true }
        }
        return Array(emails.prefix(most))
    }

    /// Someone in the address book, with one way to write to them.
    struct Contact: Identifiable {
        let id: String
        let name: String
        let emails: [String]
        let phone: String?
    }

    /// The whole address book. Blocks.
    static func everyone() throws -> [Contact] {
        var people: [Contact] = []
        let keys = [
            CNContactFormatter.descriptorForRequiredKeys(for: .fullName),
            CNContactEmailAddressesKey as CNKeyDescriptor, CNContactPhoneNumbersKey as CNKeyDescriptor,
        ]
        let request = CNContactFetchRequest(keysToFetch: keys)
        request.sortOrder = .userDefault
        try CNContactStore().enumerateContacts(with: request) { one, _ in
            guard let name = CNContactFormatter.string(from: one, style: .fullName) else { return }
            let emails = one.emailAddresses.map { ($0.value as String).trimmingCharacters(in: .whitespaces).lowercased() }
            let phone = one.phoneNumbers.first?.value.stringValue
            if !emails.isEmpty || phone != nil { people.append(Contact(id: one.identifier, name: name, emails: emails, phone: phone)) }
        }
        return people
    }

    /// Mail or Messages with an invitation, which the user sends or not.
    static func invitation(_ one: Contact, site: String, me: String?) -> URL? {
        let text = "Join me on Sharely to chat and share files, end-to-end encrypted: \(site)" + (me.map { " My username is \($0)." } ?? "")
        var safe = CharacterSet.alphanumerics
        safe.insert(charactersIn: "-._~")
        func coded(_ text: String) -> String { text.addingPercentEncoding(withAllowedCharacters: safe) ?? "" }
        if let email = one.emails.first {
            safe.insert("@")
            return URL(string: "mailto:\(coded(email))?subject=\(coded("Join me on Sharely"))&body=\(coded(text))")
        }
        guard let phone = one.phone?.filter({ $0.isNumber || $0 == "+" }) else { return nil }
        return URL(string: "sms:\(phone)&body=\(coded(text))")
    }

    /// The server is asked at most once a day, since it allows only so many lookups; in
    /// between, what it said last. Blocks.
    static func friends(_ client: SharelyClient) throws -> [FoundPerson] {
        guard let account = try client.ownAccount()?.userId else { return [] }
        if let data = UserDefaults.standard.data(forKey: key), let saved = try? JSONDecoder().decode(Found.self, from: data),
           saved.account == account, (0..<86_400).contains(Date().timeIntervalSince(saved.at)) {
            return saved.people.map { FoundPerson(contact: $0.contact, userId: $0.user, username: $0.name, avatar: $0.avatar) }
        }
        let emails = try emails()
        let found = emails.isEmpty ? [] : try client.findPeople(contacts: emails)
        let people = found.map { Found.Person(contact: $0.contact, user: $0.userId, name: $0.username, avatar: $0.avatar) }
        UserDefaults.standard.set(try? JSONEncoder().encode(Found(account: account, at: Date(), people: people)), forKey: key)
        return found
    }
}

/// Friends, requests, groups and who is blocked: the top of the People tab.
struct FriendsSections: View {
    @ObservedObject var state: ActionState
    let openChat: (String) -> Void
    @ObservedObject private var chats = Chats.shared
    @State private var name = ""
    @State private var mayRead = AddressBook.allowed
    @State private var found: [FoundPerson]?
    @State private var book: [AddressBook.Contact] = []
    @State private var search = ""

    var body: some View {
        if let people = chats.list?.people {
            waiting(people)
            friends(people)
            fromContacts(people)
            if found != nil { invites }
            groups(people)
            if !people.blocked.isEmpty {
                Section("Blocked") {
                    ForEach(people.blocked, id: \.userId) { one in
                        person(one.avatar, one.name, nil) {
                            Button("Unblock") { state.change("Unblocking…") { try $0.setBlocked(userId: one.userId, blocked: false) } }
                        }
                    }
                }
            }
        } else {
            Section("Friends") {
                Text("Sign in to add friends, chat with them and send to them anywhere.")
                    .task { try? await chats.look() }
                Button("Sign in or create an account") { Navigator.shared.open(.account) }
            }
        }
    }

    private func person<Buttons: View>(
        _ avatar: UInt16?, _ name: String, _ detail: String?, @ViewBuilder _ buttons: () -> Buttons
    ) -> some View {
        HStack(spacing: 10) {
            Face(avatar: avatar, name: name)
            VStack(alignment: .leading, spacing: 4) {
                Text(name).bold()
                if let detail { Text(detail).font(.footnote).foregroundStyle(.secondary) }
                // Otherwise a tap on the row would press them all.
                HStack(spacing: 20, content: buttons).buttonStyle(.borderless).disabled(state.busy)
            }
        }
    }

    private func online(_ one: PersonInfo) -> Bool {
        (chats.list?.chats ?? []).contains { $0.key == one.userId && $0.online }
    }

    @ViewBuilder
    private func waiting(_ people: PeopleInfo) -> some View {
        let asks = people.people.filter { $0.state == .asks }
        let invited = people.groups.filter { !$0.accepted }
        if !asks.isEmpty || !invited.isEmpty {
            Section("Waiting for your answer") {
                ForEach(asks, id: \.userId) { one in
                    person(one.avatar, one.name, "Wants to be your friend") {
                        Button("Accept") { state.change("Accepting…", said: "\(one.name) is your friend now.") { try $0.acceptPerson(userId: one.userId) } }
                        Button("Decline", role: .destructive) { state.change("Declining…") { try $0.removePerson(userId: one.userId) } }
                    }
                }
                ForEach(invited, id: \.groupId) { group in
                    person(nil, group.name, "Invites you to this group") {
                        Button("Join") { state.change("Joining…", said: "You joined \(group.name).") { try $0.joinGroup(groupId: group.groupId) } }
                        Button("Decline", role: .destructive) { state.change("Declining…") { try $0.leaveGroup(groupId: group.groupId, userId: nil) } }
                    }
                }
            }
        }
    }

    private func friends(_ people: PeopleInfo) -> some View {
        Section {
            ForEach(people.people.filter { $0.state == .friend }, id: \.userId) { one in
                person(one.avatar, one.name, one.blocked ? "Blocked" : online(one) ? "Online" : "Friend") {
                    Button("Chat") { openChat(one.userId) }
                    ConfirmButton(
                        title: "Remove", question: "Remove \(one.name)?",
                        text: "You can no longer send each other files or messages, and the chat goes for both.", yes: "Remove"
                    ) {
                        state.change("Removing…", said: "Removed \(one.name).") { try $0.removePerson(userId: one.userId) }
                    }
                }
            }
            ForEach(people.people.filter { $0.state == .asked }, id: \.userId) { one in
                person(one.avatar, one.name, "Has not answered yet") {
                    Button("Take back") { state.change("Taking it back…") { try $0.removePerson(userId: one.userId) } }
                }
            }
            TextField("Username or email address", text: $name)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            ActionButton("Add friend", state: state) { add(name.trimmingCharacters(in: .whitespaces)) }
                .disabled(state.busy || name.trimmingCharacters(in: .whitespaces).isEmpty)
            Toggle("Let others find me by my email address", isOn: Binding(
                get: { people.findable },
                set: { on in state.change("Saving…") { try $0.setFindable(findable: on) } }
            ))
            .disabled(state.busy)
        } header: {
            Text("Friends")
        }
    }

    private func add(_ who: String) {
        state.perform("Asking…") {
            let answer = try await Sharely.shared.call { try $0.askPerson(name: who) }
            name = ""
            try await chats.look()
            return answer == .friend ? "You are friends now." : "Request sent. You can send to each other once they accept."
        }
    }

    private func fromContacts(_ people: PeopleInfo) -> some View {
        let known = Set(people.people.map(\.userId))
        let news = (found ?? []).filter { !known.contains($0.userId) }
        return Section {
            if !mayRead {
                Button("Find friends from contacts") { Task { mayRead = await AddressBook.ask() } }
            } else if news.isEmpty {
                Text(found == nil ? "Looking through your contacts…" : "None of your other contacts use Sharely yet.")
            }
            ForEach(news, id: \.userId) { one in
                let called = book.first { $0.emails.contains(one.contact) }?.name
                person(one.avatar, called ?? one.username, called == nil ? one.contact : "\(one.username) on Sharely") { Button("Add friend") { add(one.username) } }
            }
        } header: {
            Text("Friends from your contacts")
                // Once allowed, contacts who join later are found without asking again.
                .task(id: mayRead) {
                    guard mayRead else { return }
                    book = (try? await Sharely.shared.call { _ in try AddressBook.everyone() }) ?? []
                    found = (try? await Sharely.shared.call { try AddressBook.friends($0) }) ?? []
                }
        } footer: {
            Text("Sharely sends the email addresses in your contacts to your Sharely server, which compares them and does not keep them. While you allow it, it looks again once a day when you open this tab.")
        }
    }

    /// Contacts who are not on Sharely yet.
    @ViewBuilder
    private var invites: some View {
        let here = Set((found ?? []).map(\.contact))
        let others = book.filter { !$0.emails.contains(where: here.contains) }
        if !others.isEmpty {
            let asked = search.trimmingCharacters(in: .whitespaces)
            let fits = asked.isEmpty ? others : others.filter { $0.name.localizedCaseInsensitiveContains(asked) }
            Section {
                TextField("Search your contacts", text: $search).autocorrectionDisabled()
                ForEach(fits.prefix(asked.isEmpty ? 5 : 20)) { one in
                    person(nil, one.name, one.emails.first ?? one.phone) { Button("Invite") { invite(one) } }
                }
            } header: {
                Text("Invite others")
            } footer: {
                Text("Opens Mail or Messages with an invitation. Nothing is sent until you send it.")
            }
        }
    }

    private func invite(_ one: AddressBook.Contact) {
        Task {
            let me = try? await Sharely.shared.call { try $0.loginInfo()?.username }
            guard let url = AddressBook.invitation(one, site: Sharely.shared.serverUrl ?? "", me: me ?? nil) else { return }
            if !(await UIApplication.shared.open(url)) { state.show("This phone cannot open Mail or Messages.", error: true) }
        }
    }

    private func groups(_ people: PeopleInfo) -> some View {
        Section("Groups") {
            ForEach(people.groups.filter(\.accepted), id: \.groupId) { group in
                let joined = group.members.filter(\.accepted).count
                person(nil, group.name, "\(joined) joined\(group.public ? " · Public" : "")\(group.isAdmin ? " · You are the admin" : "")") {
                    Button("Chat") { openChat("group:\(group.groupId)") }
                    SheetButton(title: "Members") { ChatSheet.group(group.groupId) }
                }
            }
            SheetButton(title: "New group") { ChatSheet.newGroup }
            SheetButton(title: "Find a group") { ChatSheet.findGroup }
        }
    }
}
