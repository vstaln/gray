import Shared
import SwiftUI

struct Screen: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> UIViewController { Phone_iosKt.screen() }
    func updateUIViewController(_ controller: UIViewController, context: Context) {}
}

@main
struct Gray: SwiftUI.App {
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            Screen()
                .ignoresSafeArea()
                .onOpenURL { Shared.App.shared.open(link: $0.absoluteString) }
                .onChange(of: phase) { _, now in
                    if now != .inactive { Shared.App.shared.seen(on: now == .active) }
                }
        }
    }
}
