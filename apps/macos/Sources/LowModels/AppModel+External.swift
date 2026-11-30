import Foundation
import LowClient
import LowProtocol

#if canImport(AppKit)
    import AppKit
#endif

// Requests from other LOW processes (`host.external`): `low app PATH`, `low app --resume
// ID` and `/app` in a terminal open what they name and bring the window forward.
//
// The host has already adopted a handed-over server and added a named folder as a project
// when the request arrives. A session is shown (resumed if it is not running), after its
// project's list is read again when the session is not in it yet. A folder alone keeps the
// session on screen if it is in that project, and starts a new session there otherwise.
// During onboarding only the window comes forward.

extension AppModel {
    /// Models whose start has finished, so requests are served at once.
    private static var serving: Set<ObjectIdentifier> = []

    /// A request from another process, as it arrives.
    func receiveExternal(_ request: ExternalRequest) {
        guard Self.serving.contains(ObjectIdentifier(self)) else {
            pendingExternal.append(request)
            return
        }
        Task { await serve(request) }
    }

    /// Serve the requests that arrived before the start finished (`pendingExternal`).
    func serveExternal() async {
        Self.serving.insert(ObjectIdentifier(self))
        let pending = pendingExternal
        pendingExternal = []
        for request in pending { await serve(request) }
    }

    /// Open what `request` names, and come to the front.
    func serve(_ request: ExternalRequest) async {
        guard case .open(let path, let session, _, let at) = request else {
            if case .focus = request { bringToFront() }
            return
        }
        bringToFront()
        guard host == .connected, route != .onboarding else { return }
        let project = await project(at: path)
        if let session {
            if sidebar.project(of: session) == nil, let project {
                await refreshSessions(project)
            }
            guard sidebar.project(of: session) != nil else {
                toast("Could not find session \(session.rawValue) to open", level: .error)
                return
            }
            route = .workspace
            await select(session)
            // `low://session/<id>#6.3`: the transcript scrolls to the block and opens it.
            if let at { sessions.model(for: session)?.reveal(handle: at) }
        } else if let project {
            if route == .workspace, let on = selection, sidebar.project(of: on) == project {
                return
            }
            route = .workspace
            await newSession(in: project)
        } else if let path {
            // Not a project even after the host added it: add it here.
            await addProject(path: path, thenStartSession: true)
        }
    }

    /// The project at `path`, reading the list again when it is not in it yet.
    private func project(at path: String?) async -> ProjectID? {
        guard let path else { return nil }
        if let p = projects.first(where: { $0.path == path }) { return p.id }
        await refreshProjects()
        return projects.first(where: { $0.path == path })?.id
    }

    private func bringToFront() {
        showMainWindow?()
        #if canImport(AppKit)
            // Only the real app: tests run without one.
            if client is HostConnection { NSApplication.shared.activate() }
        #endif
    }
}
