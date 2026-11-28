import Foundation
import LowModels
import LowProtocol
import SwiftUI

/// The window's toasts (5.15, 4.3): bottom right, 16 from the edges, the newest three. A
/// toast stays five seconds, and the count starts again when the pointer leaves it; an
/// error stays until it is closed. One sleeping task waits for the next toast to go, and
/// none while nothing would.
struct ToastsOverlay: View {
    let model: AppModel
    @State private var shownAt: [Int: Date] = [:]
    @State private var hovered: Set<Int> = []

    /// How long a toast stays.
    static let stay = TimeInterval(Tokens.Motion.toastMs) / 1000

    /// The toast that goes first and when, of those shown since `shownAt`.
    static func next(_ toasts: [Toast], shownAt: [Int: Date], hovered: Set<Int>, now: Date)
        -> (id: Int, at: Date)?
    {
        toasts.filter { !$0.staysUntilClosed && !hovered.contains($0.id) }
            .map { ($0.id, (shownAt[$0.id] ?? now).addingTimeInterval(stay)) }
            .min { $0.1 < $1.1 }
    }

    /// A toast of the app model as the component draws it.
    static func content(_ toast: Toast, model: AppModel) -> ToastContent {
        let id = toast.id
        return ToastContent(
            id: id, title: toast.title, message: toast.message, kind: ToastKind(toast.kind),
            actionLabel: toast.action?.label,
            action: toast.action.map { action in
                { Task { await model.perform(action, from: id) } }
            })
    }

    private struct Timer: Equatable {
        var ids: [Int]
        var hovered: Set<Int>
    }

    var body: some View {
        let toasts = ToastStack.shown(model.toasts)
        ToastStack(
            toasts.map { ToastsOverlay.content($0, model: model) },
            onClose: { model.dismissToast($0) },
            onHover: { id, inside in
                if inside {
                    hovered.insert(id)
                } else {
                    hovered.remove(id)
                    shownAt[id] = Date()
                }
            }
        )
        .task(id: Timer(ids: toasts.map(\.id), hovered: hovered)) {
            let now = Date()
            for toast in toasts where shownAt[toast.id] == nil { shownAt[toast.id] = now }
            shownAt = shownAt.filter { entry in toasts.contains { $0.id == entry.key } }
            guard
                let next = ToastsOverlay.next(
                    toasts, shownAt: shownAt, hovered: hovered, now: now)
            else { return }
            let wait = next.at.timeIntervalSince(now)
            if wait > 0 { try? await Task.sleep(for: .seconds(wait)) }
            guard !Task.isCancelled else { return }
            model.dismissToast(next.id)
        }
    }
}
