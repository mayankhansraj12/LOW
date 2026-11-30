import Foundation

// Attached files (plan-attachments 8; protocol 7.8): the `attach.*` methods, the
// `attach.progress` notification, and the engine's file types as the host writes them.
// Files cross the pipe as paths, never as bytes; the host writes every word the app shows
// of a file (`facts`, `note`, `short`, an offer's `label`, the total's `line`).

/// What a file is, decided by its content.
public enum AttachKind: String, WireEnum {
    case image
    case pdf
    case text
    case sheet
    case doc
    case slides
    case unknown
}

/// The form the user asked for. `auto`: LOW picks per model.
public enum FileForm: String, WireEnum {
    case auto
    case native
    case text
    /// A PDF's pages as images.
    case pages
    case unknown
}

/// How a file goes in a request (`FilePlan.sent`).
public enum SentAs: String, WireEnum {
    case native
    case text
    case pages
    /// Not at all: only its label, saying why.
    case leftOut = "none"
    case unknown
}

/// A file that is no longer there to send (`FileCard.state`).
public enum FileState: String, WireEnum {
    case missing
    case removed
    case unknown
}

/// What `attach.stage` is doing with a file.
public enum StagePhase: String, WireEnum {
    case reading
    case converting
    case unknown
}

/// A choice a file offers (`Offer.id`).
public enum OfferID: String, WireEnum {
    case original
    case text
    case pages
    case head
    case tail
    case smaller
    /// Choose another model: the app opens the model picker.
    case model
    case remove
    case unknown
}

/// Which kind of route a session's model is on.
public enum InputRoute: String, WireEnum {
    case anthropic
    case openAI = "open_ai"
    case chatgptPlan = "chatgpt_plan"
    case compatible
    case llamaServer = "llama_server"
    case other
    case unknown
}

/// What LOW learnt of a file when it was attached. It never changes.
public struct FileFacts: Codable, Hashable, Sendable {
    /// An image's, of the stored copy.
    public var width: Int?
    public var height: Int?
    /// A PDF's pages, a deck's slides.
    public var pages: Int?
    public var lines: Int?
    /// A spreadsheet: true counts, before the 1,000-row cut.
    public var sheets: Int?
    public var rows: Int?
    /// A PDF has a text layer.
    public var textLayer: Bool?
    /// A GIF with more than one frame; `nil` when not.
    public var animated: Bool?
    public var textBytes: Int?

    public init(
        width: Int? = nil, height: Int? = nil, pages: Int? = nil, lines: Int? = nil,
        sheets: Int? = nil, rows: Int? = nil, textLayer: Bool? = nil, animated: Bool? = nil,
        textBytes: Int? = nil
    ) {
        self.width = width
        self.height = height
        self.pages = pages
        self.lines = lines
        self.sheets = sheets
        self.rows = rows
        self.textLayer = textLayer
        self.animated = animated
        self.textBytes = textBytes
    }

    enum CodingKeys: String, CodingKey {
        case width
        case height
        case pages
        case lines
        case sheets
        case rows
        case textLayer = "text_layer"
        case animated
        case textBytes = "text_bytes"
    }
}

/// A part of a file: pages or lines, from 1, both ends included.
public struct FilePart: Codable, Hashable, Sendable {
    public var pages: [Int]?
    public var lines: [Int]?

    public init(pages: ClosedRange<Int>? = nil, lines: ClosedRange<Int>? = nil) {
        self.pages = pages.map { [$0.lowerBound, $0.upperBound] }
        self.lines = lines.map { [$0.lowerBound, $0.upperBound] }
    }
}

/// A staged file, as `attach.stage` answers it.
public struct StagedFile: Codable, Hashable, Sendable, Identifiable {
    /// 64 lowercase hex digits: the SHA-256 of the stored bytes.
    public var blob: String
    public var name: String
    public var mediaType: String
    public var kind: AttachKind
    public var bytes: Int
    public var facts: FileFacts
    /// A path to a JPEG of at most 512 px: an image's, and a PDF's first page when the
    /// host draws PDF pages.
    public var thumb: String?

    public var id: String { blob }

    public init(
        blob: String, name: String, mediaType: String, kind: AttachKind, bytes: Int,
        facts: FileFacts = FileFacts(), thumb: String? = nil
    ) {
        self.blob = blob
        self.name = name
        self.mediaType = mediaType
        self.kind = kind
        self.bytes = bytes
        self.facts = facts
        self.thumb = thumb
    }

    enum CodingKeys: String, CodingKey {
        case blob
        case name
        case mediaType = "media_type"
        case kind
        case bytes
        case facts
        case thumb
    }
}

/// A file to send, by its blob, in the form the user chose.
public struct FileSend: Codable, Hashable, Sendable {
    public var blob: String
    public var name: String?
    public var form: FileForm
    public var part: FilePart?
    /// An image's long edge, below the route's.
    public var edge: Int?

    public init(
        blob: String, name: String? = nil, form: FileForm = .auto, part: FilePart? = nil,
        edge: Int? = nil
    ) {
        self.blob = blob
        self.name = name
        self.form = form
        self.part = part
        self.edge = edge
    }

    enum CodingKeys: String, CodingKey {
        case blob
        case name
        case form
        case part
        case edge
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        blob = try c.decode(String.self, forKey: .blob)
        name = try c.decodeIfPresent(String.self, forKey: .name)
        form = try c.decodeIfPresent(FileForm.self, forKey: .form) ?? .auto
        part = try c.decodeIfPresent(FilePart.self, forKey: .part)
        edge = try c.decodeIfPresent(Int.self, forKey: .edge)
    }
}

/// One choice of a file: its button's words, and the file as it would then be sent (none
/// for `model` and `remove`, which the app carries out).
public struct Offer: Codable, Hashable, Sendable {
    public var id: OfferID
    public var label: String
    public var send: FileSend?

    public init(id: OfferID, label: String, send: FileSend? = nil) {
        self.id = id
        self.label = label
        self.send = send
    }
}

/// How one file would go to a session's model, and what it costs.
public struct FilePlan: Codable, Hashable, Sendable {
    public var sent: SentAs
    public var tokens: Int
    /// What the file adds to each request, before base64.
    public var bytes: Int
    /// A local model's seconds to read it.
    public var secs: Double?
    /// An image as sent.
    public var width: Int?
    public var height: Int?
    /// The part sent, when not all of it.
    public var part: FilePart?
    /// The tile's line, written by the host.
    public var facts: String
    /// `info`: it goes as shown. `warn`: it waits for a choice. `error`: it cannot go.
    public var level: Level
    /// The tooltip, or the choice row's sentence.
    public var note: String?
    /// The tile's short reason ("too long for this chat").
    public var short: String?
    public var offers: [Offer]

    public init(
        sent: SentAs, tokens: Int, bytes: Int, secs: Double? = nil, width: Int? = nil,
        height: Int? = nil, part: FilePart? = nil, facts: String, level: Level = .info,
        note: String? = nil, short: String? = nil, offers: [Offer] = []
    ) {
        self.sent = sent
        self.tokens = tokens
        self.bytes = bytes
        self.secs = secs
        self.width = width
        self.height = height
        self.part = part
        self.facts = facts
        self.level = level
        self.note = note
        self.short = short
        self.offers = offers
    }

    enum CodingKeys: String, CodingKey {
        case sent
        case tokens
        case bytes
        case secs
        case width
        case height
        case part
        case facts
        case level
        case note
        case short
        case offers
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        sent = try c.decode(SentAs.self, forKey: .sent)
        tokens = try c.decode(Int.self, forKey: .tokens)
        bytes = try c.decode(Int.self, forKey: .bytes)
        secs = try c.decodeIfPresent(Double.self, forKey: .secs)
        width = try c.decodeIfPresent(Int.self, forKey: .width)
        height = try c.decodeIfPresent(Int.self, forKey: .height)
        part = try c.decodeIfPresent(FilePart.self, forKey: .part)
        facts = try c.decode(String.self, forKey: .facts)
        level = try c.decode(Level.self, forKey: .level)
        note = try c.decodeIfPresent(String.self, forKey: .note)
        short = try c.decodeIfPresent(String.self, forKey: .short)
        offers = try c.decodeIfPresent([Offer].self, forKey: .offers) ?? []
    }
}

/// What a tray of files costs in all.
public struct FileTotal: Codable, Hashable, Sendable {
    public var files: Int
    public var tokens: Int
    public var bytes: Int
    public var secs: Double?
    public var costUsd: Double?
    /// The status line's words.
    public var line: String
    /// Everything fits the room left and the route's byte room.
    public var fits: Bool

    public init(
        files: Int, tokens: Int, bytes: Int, secs: Double? = nil, costUsd: Double? = nil,
        line: String, fits: Bool
    ) {
        self.files = files
        self.tokens = tokens
        self.bytes = bytes
        self.secs = secs
        self.costUsd = costUsd
        self.line = line
        self.fits = fits
    }

    enum CodingKeys: String, CodingKey {
        case files
        case tokens
        case bytes
        case secs
        case costUsd = "cost_usd"
        case line
        case fits
    }
}

/// A sent file as a transcript shows it (a user cell's `files`).
public struct FileCard: Codable, Hashable, Sendable, Identifiable {
    public var n: Int
    /// `#6.f1`.
    public var handle: String
    public var blob: String
    public var name: String
    public var kind: AttachKind
    /// Words, with the form it was sent in: "PDF · 12 pages · as text".
    public var facts: String
    public var thumb: String?
    public var width: Int?
    public var height: Int?
    public var state: FileState?

    public var id: String { handle }

    public init(
        n: Int, handle: String, blob: String, name: String, kind: AttachKind, facts: String,
        thumb: String? = nil, width: Int? = nil, height: Int? = nil, state: FileState? = nil
    ) {
        self.n = n
        self.handle = handle
        self.blob = blob
        self.name = name
        self.kind = kind
        self.facts = facts
        self.thumb = thumb
        self.width = width
        self.height = height
        self.state = state
    }
}

/// How a route counts an image's tokens.
public enum ImageTokens: Codable, Hashable, Sendable {
    /// `ceil(w / px) × ceil(h / px)` patches, at most `maxTokens`, times `times1000` / 1,000.
    case patch(px: Int, maxTokens: Int, times1000: Int)
    /// A base plus a cost per 512 px tile.
    case tiles(base: Int, tile: Int)
    case flat(tokens: Int)
    case unknown(rule: String)

    enum Keys: String, CodingKey {
        case rule
        case px
        case maxTokens = "max_tokens"
        case times1000 = "times_1000"
        case base
        case tile
        case tokens
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        let rule = try c.decode(String.self, forKey: .rule)
        switch rule {
        case "patch":
            self = .patch(
                px: try c.decode(Int.self, forKey: .px),
                maxTokens: try c.decode(Int.self, forKey: .maxTokens),
                times1000: try c.decode(Int.self, forKey: .times1000))
        case "tiles":
            self = .tiles(
                base: try c.decode(Int.self, forKey: .base),
                tile: try c.decode(Int.self, forKey: .tile))
        case "flat": self = .flat(tokens: try c.decode(Int.self, forKey: .tokens))
        default: self = .unknown(rule: rule)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch self {
        case .patch(let px, let maxTokens, let times1000):
            try c.encode("patch", forKey: .rule)
            try c.encode(px, forKey: .px)
            try c.encode(maxTokens, forKey: .maxTokens)
            try c.encode(times1000, forKey: .times1000)
        case .tiles(let base, let tile):
            try c.encode("tiles", forKey: .rule)
            try c.encode(base, forKey: .base)
            try c.encode(tile, forKey: .tile)
        case .flat(let tokens):
            try c.encode("flat", forKey: .rule)
            try c.encode(tokens, forKey: .tokens)
        case .unknown(let rule):
            try c.encode(rule, forKey: .rule)
        }
    }
}

/// What a session's model takes of attached files (`Status.inputs`).
public struct InputLimits: Codable, Hashable, Sendable {
    public var route: InputRoute
    public var vision: Bool
    /// The provider reads a PDF itself.
    public var pdf: Bool
    /// Media types it takes as they are.
    public var imageTypes: [String]
    /// LOW downscales to this long edge.
    public var imageEdge: Int
    public var imageMaxBytes: Int
    public var imageTokens: ImageTokens
    public var maxImages: Int
    public var pdfMaxPages: Int
    public var pdfMaxBytes: Int
    public var pdfPageTokens: Int
    public var pdfDetail: Bool
    /// Bytes of files one request may carry; `nil`: no such limit.
    public var filesRoom: Int?

    enum CodingKeys: String, CodingKey {
        case route
        case vision
        case pdf
        case imageTypes = "image_types"
        case imageEdge = "image_edge"
        case imageMaxBytes = "image_max_bytes"
        case imageTokens = "image_tokens"
        case maxImages = "max_images"
        case pdfMaxPages = "pdf_max_pages"
        case pdfMaxBytes = "pdf_max_bytes"
        case pdfPageTokens = "pdf_page_tokens"
        case pdfDetail = "pdf_detail"
        case filesRoom = "files_room"
    }
}

// ---------------------------------------------------------------------------------------
// Params and results of the methods

/// `attach.stage`: files on this computer to copy into the store.
public struct StageParams: Codable, Hashable, Sendable {
    public var files: [StageFile]
    public init(files: [StageFile]) { self.files = files }
}

/// One file to stage. `token` is the app's own number for it.
public struct StageFile: Codable, Hashable, Sendable {
    public var token: Int
    public var path: String
    /// The name to show, when not the file's own ("Pasted image").
    public var name: String?
    /// The app's own temporary copy (a paste): the host moves it in. `nil` when not.
    public var temp: Bool?

    public init(token: Int, path: String, name: String? = nil, temp: Bool = false) {
        self.token = token
        self.path = path
        self.name = name
        self.temp = temp ? true : nil
    }
}

public struct Staged: Codable, Hashable, Sendable {
    public var files: [StageOutcome]
    public init(files: [StageOutcome]) { self.files = files }
}

/// A staged file, or the sentence that says why it was not.
public struct StageOutcome: Codable, Hashable, Sendable {
    public var token: Int
    public var file: StagedFile?
    public var refused: String?

    public init(token: Int, file: StagedFile? = nil, refused: String? = nil) {
        self.token = token
        self.file = file
        self.refused = refused
    }
}

public struct BlobParams: Codable, Hashable, Sendable {
    public var blob: String
    public init(blob: String) { self.blob = blob }
}

/// `attach.plan`: by an open session, or by a model (`provider/model`) before one is open.
public struct AttachPlanParams: Codable, Hashable, Sendable {
    public var id: SessionID?
    public var model: String?
    public var files: [FileSend]

    public init(id: SessionID? = nil, model: String? = nil, files: [FileSend]) {
        self.id = id
        self.model = model
        self.files = files
    }
}

public struct AttachPlanned: Codable, Hashable, Sendable {
    public var plans: [FilePlan]
    public var total: FileTotal

    public init(plans: [FilePlan], total: FileTotal) {
        self.plans = plans
        self.total = total
    }
}

public struct PreviewParams: Codable, Hashable, Sendable {
    public var blob: String
    public var name: String

    public init(blob: String, name: String) {
        self.blob = blob
        self.name = name
    }
}

/// A file the host made for the app.
public struct PathResult: Codable, Hashable, Sendable {
    public var path: String
    public init(path: String) { self.path = path }
}

/// `attach.text`: pages or lines, from 1; neither is the start.
public struct TextParams: Codable, Hashable, Sendable {
    public var blob: String
    public var pages: [Int]?
    public var lines: [Int]?

    public init(blob: String, pages: ClosedRange<Int>? = nil, lines: ClosedRange<Int>? = nil) {
        self.blob = blob
        self.pages = pages.map { [$0.lowerBound, $0.upperBound] }
        self.lines = lines.map { [$0.lowerBound, $0.upperBound] }
    }
}

/// Lines or pages `from` to `to` of `of`.
public struct AttachTextPart: Codable, Hashable, Sendable {
    public var text: String
    public var from: Int
    public var to: Int
    public var of: Int

    public init(text: String, from: Int, to: Int, of: Int) {
        self.text = text
        self.from = from
        self.to = to
        self.of = of
    }
}

public struct PageParams: Codable, Hashable, Sendable {
    public var blob: String
    public var page: Int
    public var edge: Int

    public init(blob: String, page: Int, edge: Int) {
        self.blob = blob
        self.page = page
        self.edge = edge
    }
}

public struct AttachUsage: Codable, Hashable, Sendable {
    public var files: Int
    public var bytes: Int
    public var unusedFiles: Int
    public var unusedBytes: Int

    public init(files: Int, bytes: Int, unusedFiles: Int, unusedBytes: Int) {
        self.files = files
        self.bytes = bytes
        self.unusedFiles = unusedFiles
        self.unusedBytes = unusedBytes
    }

    enum CodingKeys: String, CodingKey {
        case files
        case bytes
        case unusedFiles = "unused_files"
        case unusedBytes = "unused_bytes"
    }
}

public struct AttachSwept: Codable, Hashable, Sendable {
    public var removed: Int
    public var bytes: Int

    public init(removed: Int, bytes: Int) {
        self.removed = removed
        self.bytes = bytes
    }
}

/// `attach.progress`: how far staging one file has got; `done` and `total` count pages.
public struct AttachProgress: Codable, Hashable, Sendable {
    public var token: Int
    public var phase: StagePhase
    public var done: Int?
    public var total: Int?

    public init(token: Int, phase: StagePhase, done: Int? = nil, total: Int? = nil) {
        self.token = token
        self.phase = phase
        self.done = done
        self.total = total
    }
}
