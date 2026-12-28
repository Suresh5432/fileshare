import Photos
import SwiftUI

/// Everything between "Send" and the last file being there.
struct SendFlow: View {
    @ObservedObject private var nav = Navigator.shared

    var body: some View {
        NavigationStack(path: $nav.steps) {
            SelectView()
                .navigationDestination(for: Step.self) { step in
                    switch step {
                    case .to: SendToView()
                    case .sending: SendingView()
                    case .invite: SendToView(invite: true)
                    case .history: HistoryView().navigationTitle("Files")
                    }
                }
        }
        .tint(Color.sharely)
    }
}

/// Pictures of one day or album.
private struct Batch: Identifiable {
    let id: String
    let title: String
    var assets: [PHAsset]
}

/// Pick files from the phone: pictures by day or album, the rest with Apple's own picker.
struct SelectView: View {
    @ObservedObject private var nav = Navigator.shared
    @ObservedObject private var selection = Selection.shared
    @State private var access = PHPhotoLibrary.authorizationStatus(for: .readWrite)
    @State private var byAlbum = false
    @State private var batches: [Batch]?
    @State private var picking = false
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var phase

    private var listed: Bool { nav.kind == .images || nav.kind == .videos }
    private var allowed: Bool { access == .authorized || access == .limited }

    var body: some View {
        VStack(spacing: 0) {
            kinds
            if listed && allowed { grid } else { chosen }
            foot
        }
        .background(Color.page.ignoresSafeArea())
        .navigationTitle("Select files")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Close") { nav.over = nil } }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: nav.kind.types, allowsMultipleSelection: true) { result in
            if case .success(let urls) = result { selection.add(urls) }
        }
        // Also after a visit to iOS's Settings.
        .onChange(of: phase) { now in
            if now == .active { access = PHPhotoLibrary.authorizationStatus(for: .readWrite) }
        }
        .task(id: "\(nav.kind.rawValue) \(byAlbum) \(access.rawValue)") { await load() }
    }

    private var kinds: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 24) {
                ForEach(Kind.allCases) { kind in
                    let on = kind == nav.kind
                    Button { nav.kind = kind } label: {
                        VStack(spacing: 7) {
                            Text(kind.label).font(.subheadline.weight(.semibold)).foregroundStyle(on ? Color.sharely : Color.secondary)
                            Capsule().fill(on ? Color.sharely : Color.clear).frame(width: 28, height: 3)
                        }
                    }
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 10)
        }
    }

    private var grid: some View {
        ScrollView {
            VStack(spacing: 10) {
                Picker("Order", selection: $byAlbum) {
                    Text("Recent").tag(false)
                    Text("Albums").tag(true)
                }
                .pickerStyle(.segmented)
                if access == .limited {
                    Button("You allowed only some. Allow more") { settings() }.buttonStyle(PillStyle())
                }
                if let batches {
                    if batches.isEmpty { Hint("No \(nav.kind.label.lowercased()) on this phone.") }
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 7), count: 4), spacing: 7) {
                        ForEach(batches) { batch in
                            Section {
                                ForEach(batch.assets, id: \.localIdentifier) { asset in
                                    Tile(asset: asset, on: selection.holds(asset.localIdentifier)) { selection.toggle(asset) }
                                }
                            } header: { title(batch) }
                        }
                    }
                } else {
                    ProgressView().padding(30)
                }
            }
            .padding(16)
        }
    }

    private func title(_ batch: Batch) -> some View {
        let all = batch.assets.allSatisfy { selection.holds($0.localIdentifier) }
        return HStack {
            Text(batch.title).font(.subheadline.bold()).accessibilityAddTraits(.isHeader)
            Text("\(batch.assets.count) \(batch.assets.count == 1 ? "item" : "items")").font(.footnote).foregroundStyle(.secondary)
            Spacer()
            Button(all ? "None" : "All") {
                for asset in batch.assets where selection.holds(asset.localIdentifier) == all { selection.toggle(asset) }
            }
            .font(.subheadline.weight(.semibold))
            .accessibilityLabel("Select \(all ? "none" : "all") of \(batch.title)")
        }
        .padding(.top, 8)
    }

    private var chosen: some View {
        Page {
            if listed {
                Hint("To list your \(nav.kind.label.lowercased()) here, Sharely needs your OK to see them. Only what you send leaves your phone.")
                Button(access == .notDetermined ? "Allow" : "Allow in Settings") {
                    if access == .notDetermined {
                        Task { access = await PHPhotoLibrary.requestAuthorization(for: .readWrite) }
                    } else {
                        settings()
                    }
                }
                .buttonStyle(BigButtonStyle())
            }
            Button { picking = true } label: { Label(listed ? "Choose from Files" : "Choose \(nav.kind.label.lowercased())", systemImage: nav.kind.symbol) }
                .buttonStyle(BigButtonStyle(look: .quiet))
            Rows(selection.files) { file in
                CardRow(title: file.name, detail: file.size.map(formatBytes)) { FilePicture(file: file) } end: {
                    Button { selection.remove(file.id) } label: { Image(systemName: "xmark") }
                        .accessibilityLabel("Take out \(file.name)")
                }
            }
        }
    }

    /// To the person the user started from, or else to the choice of people.
    private func next() {
        if let to = nav.sendTo, Outgoing.shared.start(selection.files, to: [to]) {
            selection.files = []
            nav.sendTo = nil
            nav.steps = [.sending]
        } else {
            nav.steps = [.to]
        }
    }

    private var foot: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                let count = selection.files.count
                Text(count == 0 ? "Nothing selected" : "\(count) selected").font(.headline)
                if let size = selection.size { Text(formatBytes(size)).font(.footnote).foregroundStyle(.secondary) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Button { next() } label: { Label("Send", systemImage: "paperplane.fill") }
                .buttonStyle(BigButtonStyle())
                .disabled(selection.files.isEmpty)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(Color.card.ignoresSafeArea())
    }

    private func settings() {
        if let settings = URL(string: UIApplication.openSettingsURLString) { openURL(settings) }
    }

    private func load() async {
        batches = nil
        guard listed, allowed else { return }
        let (type, albums) = (nav.kind == .videos ? PHAssetMediaType.video : .image, byAlbum)
        let found = await Task.detached { albums ? Self.albums(type) : Self.days(type) }.value
        if !Task.isCancelled { batches = found }
    }

    private nonisolated static func newest(_ type: PHAssetMediaType) -> PHFetchOptions {
        let options = PHFetchOptions()
        options.predicate = NSPredicate(format: "mediaType == %d", type.rawValue)
        options.sortDescriptors = [NSSortDescriptor(key: "creationDate", ascending: false)]
        return options
    }

    private nonisolated static func days(_ type: PHAssetMediaType) -> [Batch] {
        let calendar = Calendar.current
        var made: [Batch] = []
        var day: Date?
        PHAsset.fetchAssets(with: newest(type)).enumerateObjects { asset, _, _ in
            let on = calendar.startOfDay(for: asset.creationDate ?? .distantPast)
            if on != day {
                day = on
                made.append(Batch(id: "\(on.timeIntervalSince1970)", title: dayName(on), assets: []))
            }
            made[made.count - 1].assets.append(asset)
        }
        return made
    }

    private nonisolated static func albums(_ type: PHAssetMediaType) -> [Batch] {
        var made: [Batch] = []
        for kind in [PHAssetCollectionType.album, .smartAlbum] {
            PHAssetCollection.fetchAssetCollections(with: kind, subtype: .any, options: nil).enumerateObjects { album, _, _ in
                // All pictures again would only repeat the rest.
                if album.assetCollectionSubtype == .smartAlbumUserLibrary { return }
                var assets: [PHAsset] = []
                PHAsset.fetchAssets(in: album, options: newest(type)).enumerateObjects { asset, _, _ in assets.append(asset) }
                if !assets.isEmpty { made.append(Batch(id: album.localIdentifier, title: album.localizedTitle ?? "Album", assets: assets)) }
            }
        }
        return made
    }
}

/// "Today", "Yesterday" or the date.
func dayName(_ date: Date) -> String {
    let calendar = Calendar.current
    if calendar.isDateInToday(date) { return "Today" }
    if calendar.isDateInYesterday(date) { return "Yesterday" }
    return date.formatted(date: .long, time: .omitted)
}

private struct Tile: View {
    let asset: PHAsset
    let on: Bool
    let tap: () -> Void

    var body: some View {
        Button(action: tap) {
            Color.quiet
                .aspectRatio(1, contentMode: .fit)
                .overlay { Thumbnail(asset: asset) }
                .overlay(alignment: .bottomLeading) {
                    if asset.mediaType == .video {
                        Text(Duration.seconds(asset.duration).formatted(.time(pattern: .minuteSecond)))
                            .font(.caption2.bold())
                            .foregroundStyle(.white)
                            .padding(5)
                            .shadow(radius: 2)
                    }
                }
                .overlay(alignment: .topTrailing) {
                    Image(systemName: on ? "checkmark.circle.fill" : "circle")
                        .font(.title3)
                        .foregroundStyle(.white, Color.button)
                        .shadow(radius: 2)
                        .padding(5)
                }
                .clipShape(RoundedRectangle(cornerRadius: 15, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(asset.mediaType == .video ? "Video" : "Picture")
        .accessibilityValue(asset.creationDate?.formatted() ?? "")
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// The small picture of a photo or video.
struct Thumbnail: View {
    let asset: PHAsset
    @State private var image: UIImage?
    @State private var request: PHImageRequestID?

    var body: some View {
        GeometryReader { space in
            if let image {
                Image(uiImage: image).resizable().scaledToFill().frame(width: space.size.width, height: space.size.height).clipped()
            }
        }
        .onAppear {
            guard image == nil else { return }
            let options = PHImageRequestOptions()
            options.isNetworkAccessAllowed = true
            request = PHImageManager.default().requestImage(
                for: asset, targetSize: CGSize(width: 256, height: 256), contentMode: .aspectFill, options: options
            ) { found, _ in
                if let found { image = found }
            }
        }
        .onDisappear {
            if let request { PHImageManager.default().cancelImageRequest(request) }
        }
        .accessibilityHidden(true)
    }
}

/// A chosen file in a list: its small picture, or the symbol of its kind.
struct FilePicture: View {
    let file: PickedFile
    var size: CGFloat = 46

    var body: some View {
        if case .photo(let asset, _) = file.source {
            Thumbnail(asset: asset).frame(width: size, height: size).clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        } else {
            KindBadge(kind: file.kind, size: size)
        }
    }
}
