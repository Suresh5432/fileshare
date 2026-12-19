import SwiftUI
import VisionKit

/// `text` as a QR code, dark on white whatever the theme, so it scans.
struct QrImage: View {
    let text: String
    /// Light margin around the code, in modules, as scanners expect.
    private let quietZone = 4

    var body: some View {
        if let code = try? qrCode(text: text) {
            Canvas { context, size in
                let count = Int(code.size)
                let module = min(size.width, size.height) / CGFloat(count + 2 * quietZone)
                context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(.white))
                var dark = Path()
                for y in 0..<count {
                    for x in 0..<count where code.modules[y * count + x] {
                        // A hair larger, so neighbouring modules leave no seams.
                        dark.addRect(CGRect(
                            x: CGFloat(x + quietZone) * module,
                            y: CGFloat(y + quietZone) * module,
                            width: module + 0.5,
                            height: module + 0.5
                        ))
                    }
                }
                context.fill(dark, with: .color(.black))
            }
            .frame(width: 260, height: 260)
            .frame(maxWidth: .infinity)
            .accessibilityLabel("QR code")
        } else {
            Text("This is too long for a QR code; copy or share it instead.").font(.footnote)
        }
    }
}

/// Whether this device can scan QR codes with the camera (iPhone XS and later).
@MainActor
var canScanQrCodes: Bool {
    DataScannerViewController.isSupported && DataScannerViewController.isAvailable
}

/// A camera view that reads the first QR code it sees and hands its text over.
struct QrScanner: UIViewControllerRepresentable {
    let onScanned: (String) -> Void

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            qualityLevel: .balanced,
            isHighlightingEnabled: true
        )
        scanner.delegate = context.coordinator
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
        if !scanner.isScanning { try? scanner.startScanning() }
    }

    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) {
        scanner.stopScanning()
    }

    func makeCoordinator() -> Coordinator { Coordinator(onScanned: onScanned) }

    @MainActor
    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private let onScanned: (String) -> Void
        private var done = false

        init(onScanned: @escaping (String) -> Void) { self.onScanned = onScanned }

        func dataScanner(_ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem], allItems: [RecognizedItem]) {
            guard !done else { return }
            for item in addedItems {
                if case .barcode(let barcode) = item, let text = barcode.payloadStringValue {
                    done = true
                    dataScanner.stopScanning()
                    onScanned(text.trimmingCharacters(in: .whitespacesAndNewlines))
                    return
                }
            }
        }
    }
}

extension View {
    /// Present a QR scanner while `isPresented` is true; it closes after one code.
    func qrScanner(isPresented: Binding<Bool>, onScanned: @escaping (String) -> Void) -> some View {
        sheet(isPresented: isPresented) {
            NavigationStack {
                QrScanner { text in
                    isPresented.wrappedValue = false
                    onScanned(text)
                }
                .ignoresSafeArea()
                .navigationTitle("Scan QR code")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { isPresented.wrappedValue = false }
                    }
                }
            }
        }
    }
}
