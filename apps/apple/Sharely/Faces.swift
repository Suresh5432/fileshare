import ImageIO
import SwiftUI
import UIKit

/// The pictures that come with the app, and stickers people made. A sticker from someone
/// else is a small file, but could hold a huge picture: such a one is not opened.
enum Pictures {
    private static let mostPixels = 1024
    private static let drawn = NSCache<NSString, UIImage>()

    private static func decode(_ data: Data) -> UIImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let facts = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = facts[kCGImagePropertyPixelWidth] as? Int,
              let height = facts[kCGImagePropertyPixelHeight] as? Int,
              (1...mostPixels).contains(width), (1...mostPixels).contains(height) else { return nil }
        return UIImage(data: data)
    }

    private static func kept(_ name: String, _ load: () -> Data?) -> UIImage? {
        if let image = drawn.object(forKey: name as NSString) { return image }
        guard let data = load(), let image = decode(data) else { return nil }
        drawn.setObject(image, forKey: name as NSString)
        return image
    }

    static func avatar(_ number: UInt16) -> UIImage? {
        kept("avatar \(number)") { avatarPicture(number: number) }
    }

    /// Nil for a sticker of a newer Sharely, or one that cannot be read.
    static func sticker(_ sticker: StickerPicture) -> UIImage? {
        if let picture = sticker.picture { return decode(picture) }
        guard let id = sticker.id else { return nil }
        return kept("sticker \(id)") { stickerPicture(id: id) }
    }

    /// Make a picture small enough to go inside a message, with words on it.
    static func drawSticker(from data: Data, words: String) throws -> Data {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let small = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceCreateThumbnailWithTransform: true,
                  kCGImageSourceThumbnailMaxPixelSize: 512,
              ] as [CFString: Any] as CFDictionary) else { throw AppError("That picture cannot be opened.") }
        let picture = UIImage(cgImage: small)
        for side in [256, 200, 150, 110] as [CGFloat] {
            let scale = side / max(picture.size.width, picture.size.height)
            let size = CGSize(
                width: max(1, (picture.size.width * scale).rounded()), height: max(1, (picture.size.height * scale).rounded())
            )
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1
            format.opaque = true
            let made = UIGraphicsImageRenderer(size: size, format: format).image { context in
                UIColor.white.setFill()
                context.fill(CGRect(origin: .zero, size: size))
                picture.draw(in: CGRect(origin: .zero, size: size))
                if !words.isEmpty { write(words, on: size, side: side) }
            }
            for quality in [0.8, 0.6, 0.4] as [CGFloat] {
                if let bytes = made.jpegData(compressionQuality: quality), bytes.count <= 11_000 { return bytes }
            }
        }
        throw AppError("That picture cannot be made small enough.")
    }

    private static func write(_ words: String, on size: CGSize, side: CGFloat) {
        func text(_ letters: CGFloat, _ more: [NSAttributedString.Key: Any]) -> NSAttributedString {
            var look = more
            look[.font] = UIFont.systemFont(ofSize: letters, weight: .heavy)
            return NSAttributedString(string: words, attributes: look)
        }
        var letters = min(side * 0.15, size.height * 0.4)
        letters = max(8, min(letters, letters * size.width * 0.88 / text(letters, [:]).size().width))
        // A negative width would fill as well; the white edge goes under the letters.
        let edge = text(letters, [.strokeColor: UIColor.white, .strokeWidth: 28])
        let ink = text(letters, [.foregroundColor: UIColor(red: 0.11, green: 0.09, blue: 0.28, alpha: 1)])
        let box = ink.size()
        let place = CGPoint(x: (size.width - box.width) / 2, y: size.height - box.height - letters * 0.15)
        edge.draw(at: place)
        ink.draw(at: place)
    }
}

/// Someone's picture, or the first letter of their name while they have none.
struct Face: View {
    let avatar: UInt16?
    let name: String
    var size: CGFloat = 42
    var online = false

    var body: some View {
        Group {
            if let image = avatar.flatMap(Pictures.avatar) {
                Image(uiImage: image).resizable().scaledToFit()
            } else {
                Text(name.prefix(1).uppercased())
                    .font(.system(size: size * 0.42, weight: .bold))
                    .foregroundStyle(.white)
                    .frame(width: size, height: size)
                    .background(Color(red: 0.25, green: 0.34, blue: 0.94))
            }
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .overlay(alignment: .bottomTrailing) {
            if online {
                Circle().fill(Color.green).frame(width: 12, height: 12)
                    .overlay(Circle().stroke(Color(uiColor: .systemBackground), lineWidth: 2))
            }
        }
        // The name stands beside it.
        .accessibilityHidden(true)
    }
}

/// Who is nearby, around this phone.
struct Radar: View {
    var peers: [PeerInfo] = []
    let looking: Bool
    var pick: (PeerInfo) -> Void = { _ in }
    @ObservedObject private var chats = Chats.shared
    @ObservedObject private var myself = Myself.shared
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var turned = false

    var body: some View {
        GeometryReader { space in
            let side = min(space.size.width, space.size.height)
            ZStack {
                ForEach([0.96, 0.66, 0.36] as [CGFloat], id: \.self) { part in
                    Circle().stroke(Color.sharely.opacity(0.35), lineWidth: 1).frame(width: side * part, height: side * part)
                }
                if looking && !still {
                    Circle()
                        .fill(AngularGradient(
                            stops: [.init(color: .clear, location: 0.75), .init(color: Color.sharely.opacity(0.35), location: 1)],
                            center: .center
                        ))
                        .frame(width: side * 0.96, height: side * 0.96)
                        .rotationEffect(.degrees(turned ? 360 : 0))
                        .animation(.linear(duration: 3).repeatForever(autoreverses: false), value: turned)
                        .onAppear { turned = true }
                        .onDisappear { turned = false }
                }
                VStack(spacing: 2) {
                    Face(avatar: myself.profile?.avatar, name: "You", size: 58)
                    Text("You").font(.caption)
                }
                ForEach(Array(peers.enumerated()), id: \.element.address) { at, peer in
                    let place = self.place(at, side: side)
                    Button { pick(peer) } label: {
                        VStack(spacing: 2) {
                            Face(avatar: chats.picture(of: peer), name: peer.name ?? peer.saidName ?? "?", size: 52)
                            Text(peer.name ?? peer.saidName ?? "Unknown device").font(.caption).lineLimit(1)
                        }
                        .frame(width: 96)
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel("Send to \(peer.name ?? peer.saidName ?? "an unknown device")")
                    .offset(place)
                }
            }
            .frame(width: space.size.width, height: space.size.height)
        }
        .aspectRatio(1, contentMode: .fit)
    }

    /// Around the middle, in two rings when there are many.
    private func place(_ at: Int, side: CGFloat) -> CGSize {
        let turn: Double = Double(at) / Double(peers.count) * 2 * Double.pi - 1
        let far: CGFloat = peers.count > 5 && at % 2 == 1 ? side * 0.24 : side * 0.36
        return CGSize(width: far * CGFloat(cos(turn)), height: far * CGFloat(sin(turn)))
    }
}

extension Chats {
    /// A friend's contact has the friend's name, with the device after it when they have several.
    func picture(of peer: PeerInfo) -> UInt16? {
        guard let name = peer.name else { return nil }
        return list?.people.people.first { $0.name == name || name.hasPrefix("\($0.name) (") }?.avatar
    }
}

/// Who the user is to others.
@MainActor
final class Myself: ObservableObject {
    static let shared = Myself()
    @Published private(set) var profile: ProfileInfo?

    /// Ask again, also after a change; what is known stays while the server cannot be reached.
    func look() async {
        guard let account = try? await Sharely.shared.call({ try $0.ownAccount() != nil }), account else {
            profile = nil
            return
        }
        if let mine = try? await Sharely.shared.call({ try $0.profile() }) { profile = mine }
    }
}
