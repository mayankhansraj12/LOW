import Foundation
import LowProtocol
import Testing

@testable import LowModels

/// `low://` links read as the egui app reads them (`fx_ipc::link`'s test, case for case).
@Suite("low:// links")
struct LowLinkTests {
    @Test("a link names a session, a project, or only the window")
    func links() {
        #expect(
            LowLink.request("low://session/20261127-0915-k3f9aq")
                == .open(session: SessionID("20261127-0915-k3f9aq")))
        #expect(
            LowLink.request(
                "low://open?project=%2FUsers%2Fdemo%2Fcode%2Fapi%20server&session=abc-1")
                == .open(project: "/Users/demo/code/api server", session: SessionID("abc-1")))
        #expect(
            LowLink.request("low://project/%2Fwork%2Fnotes-site")
                == .open(project: "/work/notes-site"))
        #expect(LowLink.request("LOW://open/") == .focus)
        // Unknown, odd or unsafe parts are left out: the window only.
        for url in [
            "low://", "low:", "low://settings/providers", "low://open?theme=dark",
            "low://session/..%2F..%2Fetc", "low://open?session=",
        ] {
            #expect(LowLink.request(url) == .focus, "\(url)")
        }
        #expect(LowLink.request("low://open?project=%zz") == .open(project: "%zz"))
        // Not a link.
        #expect(LowLink.request("/Users/demo/code") == nil)
        #expect(LowLink.request("lowfolder") == nil)
    }

    @Test("a session link keeps the handle it ends in, as the egui app's does")
    func handles() {
        #expect(
            LowLink.request("low://session/20261127-0915-k3f9aq#6.3")
                == .open(session: SessionID("20261127-0915-k3f9aq"), at: "#6.3"))
        #expect(LowLink.request("low://session/abc#nope") == .open(session: SessionID("abc")))
        #expect(LowLink.request("low://project/%2Fwork#6.3") == .open(project: "/work"))
    }
}
