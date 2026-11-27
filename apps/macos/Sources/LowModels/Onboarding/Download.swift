import Foundation
import LowProtocol

extension OnboardingModel {
    /// The state of a model download, as its row shows it (ui-spec 6.5, used by 6.3).
    public enum DownloadPhase: Hashable, Sendable {
        /// Queued or running; `total` is 0 until the file's size is known.
        case downloading(done: Int, total: Int)
        /// Stopped by "Pause"; starting the same spec again resumes it.
        case paused(done: Int, total: Int)
        /// Every byte is in and the host checks the file.
        case verifying(total: Int)
        /// `reason`: the host's words. The part already downloaded is kept.
        case failed(reason: String)
        /// `model`: `local/<id>`, as added to config.toml.
        case finished(bytes: Int, model: String?)
        /// Stopped by "Cancel": the row goes away.
        case cancelled

        /// The state after a `job.event`. `paused`: the job was cancelled by "Pause", which
        /// the host cannot tell from "Cancel". `nil` for a state this client does not know.
        public static func of(_ job: Job, paused: Bool) -> DownloadPhase? {
            switch job.state {
            case .queued:
                return .downloading(done: job.done, total: job.total)
            case .running:
                if job.total > 0 && job.done >= job.total { return .verifying(total: job.total) }
                return .downloading(done: job.done, total: job.total)
            case .done:
                if case .pull(let pulled) = job.result {
                    return .finished(bytes: pulled.bytes, model: pulled.model)
                }
                return .finished(bytes: job.total, model: nil)
            case .failed:
                return .failed(reason: job.message ?? job.note ?? job.title)
            case .cancelled:
                return paused ? .paused(done: job.done, total: job.total) : .cancelled
            case .unknown:
                return nil
            }
        }

        /// Running or being checked: it may still change.
        public var isActive: Bool {
            switch self {
            case .downloading, .verifying: true
            case .paused, .failed, .finished, .cancelled: false
            }
        }
    }

    /// A button of a download row (6.5).
    public enum DownloadAction: String, Hashable, Sendable, CaseIterable {
        case pause
        case resume
        case cancel
        case retry
        case remove

        public var title: String {
            switch self {
            case .pause: "Pause"
            case .resume: "Resume"
            case .cancel: "Cancel"
            case .retry: "Retry"
            case .remove: "Remove"
            }
        }
    }

    /// The one download onboarding runs: what it fetches, its latest state, and what its
    /// row says.
    public struct Download: Hashable, Sendable {
        /// What was started: `pull` with a catalog id, a repository or a link.
        public let spec: JobSpec
        /// The model row it belongs to, if it was started from one.
        public let row: String?
        /// The name the banner uses: the catalog id or the repository ("granite-4.2-8b").
        public let name: String
        /// Continue was pressed with it: when it finishes, its model becomes the default.
        public internal(set) var committed: Bool
        public internal(set) var job: JobID?
        public internal(set) var phase: DownloadPhase = .downloading(done: 0, total: 0)
        /// The file being fetched, once the host names it.
        public internal(set) var file: String?
        /// What the host says it is doing.
        public internal(set) var note: String?
        /// Measured over this run of the job.
        public internal(set) var bytesPerSecond: Int?
        /// Bytes fetched and the file's size (0 while unknown), as the job last said; a
        /// failed download keeps them, for its bar.
        public internal(set) var done = 0
        public internal(set) var total = 0
        /// "Pause" or "Cancel" was pressed and the job has not stopped yet.
        var stopping: DownloadAction?
        private var sample: Sample?

        private struct Sample: Hashable, Sendable {
            var job: JobID
            var done: Int
            var at: Int
        }

        public init(spec: JobSpec, row: String?, name: String, committed: Bool = false) {
            self.spec = spec
            self.row = row
            self.name = name
            self.committed = committed
        }

        /// Fold in the job as `jobs.start` returned it, or a `job.event`.
        public mutating func update(_ job: Job) {
            guard let phase = DownloadPhase.of(job, paused: stopping == .pause) else { return }
            if self.job != job.id {
                self.job = job.id
                sample = nil
                bytesPerSecond = nil
            }
            self.phase = phase
            note = job.note
            done = job.done
            total = job.total
            if let name = Download.fileName(in: job.note) { file = name }
            if case .pull(let pulled) = job.result {
                file = URL(fileURLWithPath: pulled.path).lastPathComponent
            }
            if !phase.isActive { stopping = nil }
            guard job.state == .running, job.total > 0 else { return }
            // The rate since the first event of this run that knew the size.
            if let s = sample, s.job == job.id {
                if job.updated > s.at, job.done > s.done {
                    bytesPerSecond = (job.done - s.done) / (job.updated - s.at)
                }
            } else {
                sample = Sample(job: job.id, done: job.done, at: job.updated)
            }
        }

        /// The file named at the start of a note: "granite-4.2-3b-Q4_K_M.gguf, 18.4 MB/s"
        /// or "model-00001-of-00002.gguf (1/2)".
        public static func fileName(in note: String?) -> String? {
            guard let note else { return nil }
            let first = note.components(separatedBy: ", ").first ?? note
            guard let end = first.range(of: ".gguf", options: .caseInsensitive) else { return nil }
            return String(first[..<end.upperBound])
        }

        /// The fraction done, while the size is known; a failed download's bar shows what
        /// was kept.
        public var fraction: Double? {
            switch phase {
            case .downloading(let done, let total), .paused(let done, let total):
                total > 0 ? min(1, Double(done) / Double(total)) : nil
            case .verifying, .finished: 1
            case .failed: total > 0 ? min(1, Double(done) / Double(total)) : nil
            case .cancelled: nil
            }
        }

        /// The whole percentage done, for the banner ("62 %").
        public var percent: Int {
            switch phase {
            case .downloading(let done, let total), .paused(let done, let total):
                OnboardingFormat.percent(done, of: total)
            case .verifying, .finished: 100
            case .failed, .cancelled: 0
            }
        }

        /// The line of facts under the bar (6.5): "2.1 of 3.4 GB · 14 MB/s · about 4 min
        /// left", "Paused at 1.2 of 4.6 GB", "Checking SHA-256", the reason it failed, or
        /// "Finished · 3.4 GB · added as local/granite-4.2-8b". While the size is not
        /// known, what the host says it is doing.
        public var facts: String {
            switch phase {
            case .downloading(let done, let total):
                guard total > 0 else { return note ?? "" }
                var parts = [OnboardingFormat.bytes(done, of: total)]
                if let rate = bytesPerSecond, rate > 0 {
                    let left = Double(max(0, total - done)) / Double(rate)
                    parts.append(OnboardingFormat.rate(bytesPerSecond: rate))
                    parts.append("about \(OnboardingFormat.estimate(seconds: left)) left")
                }
                return parts.joined(separator: " · ")
            case .paused(let done, let total):
                let amount =
                    total > 0
                    ? OnboardingFormat.bytes(done, of: total) : OnboardingFormat.bytes(done)
                return "Paused at \(amount)"
            case .verifying:
                return "Checking SHA-256"
            case .failed(let reason):
                return reason
            case .finished(let bytes, let model):
                var parts = ["Finished", OnboardingFormat.bytes(bytes)]
                if let model { parts.append("added as \(model)") }
                return parts.joined(separator: " · ")
            case .cancelled:
                return ""
            }
        }

        /// A second line: "The part already downloaded is kept." after a failure.
        public var detail: String? {
            if case .failed = phase { return "The part already downloaded is kept." }
            return nil
        }

        /// The buttons at the right of the row (6.5). A finished row's "Start a session"
        /// belongs to the model manager; onboarding goes on with Continue.
        public var actions: [DownloadAction] {
            switch phase {
            case .downloading: [.pause, .cancel]
            case .paused: [.resume, .cancel]
            case .verifying, .finished, .cancelled: []
            case .failed: [.retry, .remove]
            }
        }

        /// What the progress bar measures, for assistive technology.
        public var progressName: String { "Downloading \(name)" }
    }
}
