import Foundation

/// Turns MetricKit's call-stack JSON into lines of "binary +offset". Nothing else in
/// it is kept. Names of functions are not in it; the app's symbols file has them.
enum CrashStack {
    private struct Tree: Decodable {
        let callStacks: [Stack]
    }

    private struct Stack: Decodable {
        let threadAttributed: Bool?
        let callStackRootFrames: [Frame]?
    }

    private struct Frame: Decodable {
        let binaryName: String?
        let offsetIntoBinaryTextSegment: UInt64?
        let subFrames: [Frame]?
    }

    /// The crashed thread's frames, at most `limit` bytes of them, or nil if there are none.
    static func text(_ json: Data, limit: Int) -> String? {
        guard let tree = try? JSONDecoder().decode(Tree.self, from: json),
              let stack = tree.callStacks.first(where: { $0.threadAttributed == true }) ?? tree.callStacks.first
        else { return nil }
        var text = ""
        var next = stack.callStackRootFrames?.first
        while let frame = next {
            let line = "\(frame.binaryName ?? "unknown") +\(frame.offsetIntoBinaryTextSegment ?? 0)\n"
            if text.utf8.count + line.utf8.count > limit { break }
            text += line
            // A crash has one path, unlike a hang, whose samples can branch.
            next = frame.subFrames?.first
        }
        return text.isEmpty ? nil : text
    }
}
