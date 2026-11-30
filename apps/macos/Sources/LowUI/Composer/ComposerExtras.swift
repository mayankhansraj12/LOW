import ImageIO
import LowModels
import LowProtocol
import SwiftUI

// What the general harness adds to the composer (F5): image chips above the text, and the
// new-session state's profile choice above the box.

/// The images that go with the next message (5.17, F5-07): a row of chips above the text.
struct ImageChips: View {
    let images: [ComposerImage]
    /// Takes an image back, by its id; nil for a sent message's chips.
    var remove: ((Int) -> Void)?

    var body: some View {
        FlowLayout(spacing: Tokens.Space.sp6, lineSpacing: Tokens.Space.sp6) {
            ForEach(images) { image in
                ImageChip(path: image.path, remove: remove.map { remove in { remove(image.id) } })
            }
        }
    }
}

/// One image: a 40 x 40 thumbnail with radius `r.xs`, the file name in `small` and a
/// `close` icon button, on the `control` fill (5.17). The thumbnail is made off the main
/// thread, once, from the file's own small rendition when it has one.
struct ImageChip: View {
    let path: String
    var remove: (() -> Void)?
    @State private var thumbnail: CGImage?
    @Environment(\.look) private var look

    /// The thumbnail's side.
    nonisolated static let side: CGFloat = 40

    /// "Image paste-20261130-101512.png" (8.3).
    static func name(_ path: String) -> String {
        A11y.imageTemplate.replacingOccurrences(
            of: "{file name}", with: URL(fileURLWithPath: path).lastPathComponent)
    }

    var body: some View {
        HStack(spacing: Tokens.Space.sp6) {
            Group {
                if let thumbnail {
                    Image(decorative: thumbnail, scale: 2).resizable().scaledToFill()
                } else {
                    LowIcon(.image).foregroundStyle(look.color(.textMuted))
                }
            }
            .frame(width: ImageChip.side, height: ImageChip.side)
            .background(look.color(.surface))
            .clipShape(RoundedRectangle(cornerRadius: Tokens.Radius.xs, style: .continuous))
            Text(URL(fileURLWithPath: path).lastPathComponent)
                .lowFont(.small)
                .foregroundStyle(look.color(.text))
                .lineLimit(1)
                .truncationMode(.middle)
                .frame(maxWidth: 160, alignment: .leading)
            if let remove {
                IconButton(.close, name: A11y.removeImage, size: .small, action: remove)
            }
        }
        .padding(Tokens.Space.sp4)
        .padding(.trailing, remove == nil ? Tokens.Space.sp6 : 0)
        .background(
            RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                .fill(look.color(.control))
        )
        .help(path)
        .task(id: path) { thumbnail = await ImageChip.thumbnail(path) }
        .accessibilityElement(children: remove == nil ? .ignore : .contain)
        .accessibility(A11yDescriptor(.image, ImageChip.name(path)))
    }

    /// A thumbnail 80 px across (40 pt at 2x), read off the main thread.
    nonisolated static func thumbnail(_ path: String) async -> CGImage? {
        await Task.detached(priority: .utility) {
            guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil)
            else { return nil }
            let options: [CFString: Any] = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceThumbnailMaxPixelSize: Int(side * 2),
                kCGImageSourceCreateThumbnailWithTransform: true,
            ]
            return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
        }.value
    }
}

/// The new-session state's profile choice (5.17, 6.12, F5-03): a segmented control of the
/// profiles (a picker past four), named "Profile". It shows above the composer while a
/// session has no turns, and can stand in the chat area's "Start a session" state over
/// `AppModel.newProfile`; the profile is fixed once the first message is sent.
public struct ProfileChoice: View {
    let profiles: [ProfileInfo]
    let current: String
    let choose: @MainActor (String) -> Void

    public init(
        profiles: [ProfileInfo], current: String, choose: @escaping @MainActor (String) -> Void
    ) {
        self.profiles = profiles
        self.current = current
        self.choose = choose
    }

    /// Over a session's composer: its profile, and a change goes to the app.
    init(model: ComposerModel, profiles: [ProfileInfo]) {
        self.init(profiles: profiles, current: model.profile) { [model] in
            model.chooseProfile($0)
        }
    }

    public var body: some View {
        let current = current
        let choose = choose
        if profiles.count <= ProfileWords.segmentsAtMost {
            Segmented(
                A11y.profile,
                selection: Binding(get: { current }, set: { choose($0) }),
                segments: profiles.map { Segment($0.id, ProfileWords.name($0)) }
            )
            .fixedSize()
            .help(profiles.first { $0.id == current }?.about ?? "")
        } else {
            LowPicker(
                profiles.first { $0.id == current }.map(ProfileWords.name) ?? current,
                name: A11y.profile, kind: .outlined,
                menu: profiles.map { profile in
                    .item(
                        MenuItem(
                            ProfileWords.name(profile), detail: profile.about,
                            isCurrent: profile.id == current, id: profile.id
                        ) { choose(profile.id) })
                })
        }
    }
}
