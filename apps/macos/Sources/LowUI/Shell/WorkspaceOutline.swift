import LowModels
import LowProtocol
import SwiftUI

/// The workspace as a screen reader meets it (8.3), one element a line, in reading order
/// (7.2): the app's banner, the sidebar (top, list, foot), the header, the session's banner
/// and the chat area. Each line is the element's role, name, value and state, from the same
/// descriptors the views give their elements. The tests compare it with the outline they
/// expect for a fixture (12.4).
enum WorkspaceOutline {
    @MainActor static func lines(_ model: AppModel, keymap: Keymap) -> [String] {
        var out: [A11yDescriptor] = []
        if let banner = model.appBanner { out += BannerWords.app(banner).descriptors }
        out += sidebar(model, keymap: keymap)
        if model.route == .models {
            // The model manager's page in place of the header and the chat area.
            out += ModelsOutline.page(
                model.models, canStartSession: true, sidebar: model.window.sidebarOpen)
            return out.map(\.description)
        }
        out += HeaderContent.descriptors(model, keymap: keymap)
        switch model.chatArea {
        case .session(let id), .problem(let id, _):
            if let banner = model.sessionBanner(for: id) {
                out += BannerWords.session(banner).descriptors
            }
        default:
            break
        }
        if case .session = model.chatArea {
            return out.map(\.description) + ["session screen"]
        }
        out += ChatAreaWords.descriptors(model)
        return out.map(\.description)
    }

    @MainActor private static func sidebar(_ model: AppModel, keymap: Keymap)
        -> [A11yDescriptor]
    {
        let connected = model.host == .connected
        var out = [
            SidebarTop.newSessionDescriptor(keymap, enabled: connected),
            SearchField.descriptor(A11y.searchSessions, value: model.sidebar.search),
            IconButton.descriptor(name: SidebarTop.filterName, hasMenu: true),
            SidebarList.descriptor,
        ]
        let content = model.sidebar.content(
            now: model.unixNow, utcOffset: model.utcOffset, connected: connected,
            selection: model.selection)
        switch content {
        case .loading:
            out.append(Skeleton.descriptor)
        case .noProjects:
            out.append(A11yDescriptor(.text, SidebarList.noProjects))
            out.append(LowButton.descriptor(SidebarList.addProject))
        case .noMatch(let query):
            out.append(A11yDescriptor(.text, SidebarList.noMatch(query)))
        case .items(let items):
            for item in items {
                switch item {
                case .project(let head):
                    out.append(ProjectRowView.descriptor(head))
                case .session(let s):
                    out.append(SessionRowView.descriptor(s, isSelected: model.selection == s.id))
                case .showMore(_, let count):
                    out.append(ShowMoreRow.descriptor(count))
                case .noSessions:
                    out.append(A11yDescriptor(.text, SidebarList.noSessions))
                case .loading:
                    out.append(Skeleton.descriptor)
                }
            }
        }
        out += ModelsOutline.foot(model.models.jobs.foot, route: model.route)
        return out
    }
}
