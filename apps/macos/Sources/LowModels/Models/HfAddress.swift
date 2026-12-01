/// "Add a model from Hugging Face" (ui-spec 6.5): the address a person pastes or types,
/// read as `low_view::app::hf::parse` reads it, and what the dialog says about it while it
/// is typed, looked up, found, or not found. `tests/fixtures/ui/hf-address.json` lists the
/// addresses and the failures both readers agree on.
public struct HfAddress: Hashable, Sendable {
    /// `owner/name`.
    public var repo: String
    /// A file of the repository the address names (a `/blob/…` or `/resolve/…` link), or a
    /// quantisation after a `:` (`owner/name:Q4_K_M`).
    public var file: String?
    /// What the host is asked to look up: the repository, or a file under it.
    public var spec: String

    public init(repo: String, file: String? = nil, spec: String) {
        self.repo = repo
        self.file = file
        self.spec = spec
    }

    /// "Qwen/Qwen3-VL-4B-Instruct-GGUF", with " · file.gguf" when it names a file.
    public var shown: String {
        file.map { "\(repo) · \($0)" } ?? repo
    }

    /// The hosts that serve Hugging Face's model pages.
    static let hosts = ["huggingface.co", "www.huggingface.co", "hf.co"]

    /// The first parts of huggingface.co paths that are not models.
    static let notModels: Set<String> = [
        "datasets", "spaces", "docs", "blog", "papers", "collections", "organizations",
        "settings", "models",
    ]

    /// A part of a repository id: letters, digits, `-`, `_` and `.`, not starting with a dot.
    static func isPart(_ p: Substring) -> Bool {
        !p.isEmpty && p.utf8.count <= 96 && !p.hasPrefix(".") && !p.contains("..")
            && p.utf8.allSatisfy { b in
                (b >= 0x30 && b <= 0x39) || (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A)
                    || b == 0x2D || b == 0x5F || b == 0x2E
            }
    }

    /// Read a Hugging Face model address: a huggingface.co (or hf.co) link to a model's
    /// page, to its files (`/tree/<rev>`), or to one file (`/blob/<rev>/<file>`,
    /// `/resolve/…`); or `owner/name`, `owner/name:QUANT`. `nil` for anything else: words,
    /// another site, a dataset or a Space.
    public static func parse(_ text: String) -> HfAddress? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !trimmed.contains(where: \.isWhitespace) else { return nil }
        let t = trimmed.split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false)[0]
            .split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false)[0]
        var rest = t
        var scheme = false
        for prefix in ["https://", "http://"] where rest.hasPrefix(prefix) {
            rest = rest.dropFirst(prefix.count)
            scheme = true
            break
        }
        var path = rest
        var linked = false
        for host in hosts where rest.hasPrefix(host + "/") {
            path = rest.dropFirst(host.count + 1)
            linked = true
            break
        }
        if scheme, !linked { return nil }
        let parts = path.split(separator: "/")
        guard parts.count >= 2, !(linked && notModels.contains(String(parts[0]))) else {
            return nil
        }
        var name = parts[1]
        var quant: Substring?
        if let colon = parts[1].firstIndex(of: ":") {
            let q = parts[1][parts[1].index(after: colon)...]
            guard !q.isEmpty, parts.count == 2 else { return nil }
            name = parts[1][..<colon]
            quant = q
        }
        guard isPart(parts[0]), isPart(name) else { return nil }
        let repo = "\(parts[0])/\(name)"
        if let quant {
            return HfAddress(repo: repo, file: String(quant), spec: "\(repo):\(quant)")
        }
        let plain = HfAddress(repo: repo, spec: repo)
        let more = parts.dropFirst(2)
        guard let kind = more.first else { return plain }
        if ["tree", "blob", "resolve"].contains(kind), more.count >= 2 {
            let rev = more[more.startIndex + 1]
            let file = more.dropFirst(2).joined(separator: "/")
            if file.isEmpty {
                // The files of a branch: the model, at that branch when it is not main.
                return rev == "main" || kind != "tree"
                    ? plain : HfAddress(repo: repo, spec: "\(repo)/tree/\(rev)")
            }
            return HfAddress(
                repo: repo, file: String(more.last ?? ""), spec: "\(repo)/blob/\(rev)/\(file)")
        }
        // Any other page of a model (its discussions, its commits) is the model.
        return linked ? plain : nil
    }

    /// The dialog's words for a lookup that failed, from the host's: no GGUF files, no such
    /// model (or a private one), no such file, Hugging Face out of reach; else the host's
    /// own words as a sentence (`low_view::app::hf::failure`).
    public static func failure(repo: String, error: String) -> String {
        let e = error.lowercased()
        let fill = { (w: String) in ModelsWords.fill(w, ["repo": repo]) }
        if e.contains("no gguf") { return fill(ModelsWords.hfNoGGUF) }
        if e.contains("no model repo") || e.contains("cannot open") || e.contains("not a valid") {
            return fill(ModelsWords.hfNoRepo)
        }
        if e.contains("nothing in"), e.contains("matches") { return fill(ModelsWords.hfNoFile) }
        if ["cannot reach", "returned http", "unexpected reply", "timed out", "connect"]
            .contains(where: e.contains)
        {
            return ModelsWords.hfUnreachable
        }
        let text = error.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let first = text.first else { return ModelsWords.hfUnreachable }
        let s = first.uppercased() + text.dropFirst()
        return s.hasSuffix(".") ? s : s + "."
    }

    /// "1 GGUF file", "5 GGUF files".
    public static func filesWords(_ n: Int) -> String {
        n == 1 ? ModelsWords.hfFilesOne : ModelsWords.fill(ModelsWords.hfFiles, ["n": "\(n)"])
    }
}

/// Where the dialog is, for the line it shows under the field.
public enum HfCheck: Hashable, Sendable {
    /// Nothing typed yet.
    case empty
    /// What is typed is not an address.
    case notAddress
    /// An address, not looked up yet.
    case ready(HfAddress)
    /// The host reads its file list.
    case looking(HfAddress)
    /// The lookup failed: the dialog's words for why (`HfAddress.failure`).
    case failed(HfAddress, String)
    /// Its files are listed: how many.
    case found(HfAddress, Int)

    /// How the line is drawn.
    public enum Tone: Hashable, Sendable {
        case muted, good, busy, problem
    }

    /// The line under the field: "✓ owner/name", "That isn't a Hugging Face model
    /// address", "Looking up…", why it failed, "✓ owner/name · 5 GGUF files"; empty when
    /// nothing is typed.
    public var line: String {
        switch self {
        case .empty: ""
        case .notAddress: ModelsWords.hfNotAddress
        case .ready(let a): "✓ \(a.shown)"
        case .looking: ModelsWords.hfLooking
        case .failed(_, let why): why
        case .found(let a, let n): "✓ \(a.shown) · \(HfAddress.filesWords(n))"
        }
    }

    public var tone: Tone {
        switch self {
        case .empty, .notAddress: .muted
        case .ready, .found: .good
        case .looking: .busy
        case .failed: .problem
        }
    }

    /// The address, when what is typed is one.
    public var address: HfAddress? {
        switch self {
        case .empty, .notAddress: nil
        case .ready(let a), .looking(let a), .failed(let a, _), .found(let a, _): a
        }
    }

    /// Enter can look it up: an address not being looked up already.
    public var canLookUp: Bool {
        switch self {
        case .ready, .failed, .found: true
        case .empty, .notAddress, .looking: false
        }
    }
}

extension ModelsModel {
    /// Where "Add a model from Hugging Face" is with `text` in its field: the address read,
    /// and the lookup of it (`lookup`).
    public func hfCheck(_ text: String) -> HfCheck {
        if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return .empty }
        guard let a = HfAddress.parse(text) else { return .notAddress }
        switch lookup {
        case .reading(let spec) where spec == a.spec: return .looking(a)
        case .failed(let spec, let message) where spec == a.spec:
            return .failed(a, HfAddress.failure(repo: a.repo, error: message))
        case .files(let spec, let files) where spec == a.spec: return .found(a, files.files.count)
        default: return .ready(a)
        }
    }
}
