import Foundation
import LowProtocol

// Requests from other LOW processes (`host.external`): `low app PATH`, `low app --resume
// ID` and `/app` in a terminal open what they name and bring the window forward.
//
// Seam S2: LAUNCH serves them. Until then a request is ignored.

extension AppModel {
    /// A request from another process, as it arrives.
    func receiveExternal(_ request: ExternalRequest) {}

    /// Serve the requests that arrived before the start finished (`pendingExternal`).
    func serveExternal() async {}
}
