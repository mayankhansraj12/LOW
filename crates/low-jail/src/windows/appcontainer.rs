//! The attached-file readers' jail on Windows: an AppContainer with no capabilities,
//! named `low.reader`, in a Job object (plan-windows-shell 2.2, "Readers (A7)").
//!
//! Not built yet: it needs LOW's own spawner ([`super::spawn`]: `CreateProcessW` with
//! `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`, an explicit handle list for the three
//! pipes and the job) and the folder grants ([`super::acl`]: read for the container's SID
//! on the job's `src`, modify on its `out`), which lane A3 writes, and the
//! `Win32_Security_Isolation` and `Win32_Security_Authorization` features of `windows-sys`.
//! Until then the readers on Windows have the process boundary only, and LOW says so with
//! [`UNAVAILABLE`].
//!
//! The design, for when it lands:
//!
//! - `CreateAppContainerProfile("low.reader")` (or, when it exists,
//!   `DeriveAppContainerSidFromAppContainerName`); `SECURITY_CAPABILITIES` with that SID
//!   and no capabilities, so no network, no profile and no registry beyond its own.
//! - A Job with `KILL_ON_JOB_CLOSE`, an active-process limit of 1 (so no other program),
//!   and the UI limits; the child-process and win32k mitigation policies if they hold for
//!   a Rust console program (risk 10 of the plan: **verify**).
//! - The job's folder is fresh and small: one ACE on `src`, one inheritable ACE on `out`,
//!   no tree walk. LOW's own program needs read and execute for the container: under
//!   Program Files it has them (`ALL APPLICATION PACKAGES`); elsewhere one ACE on the
//!   program file (**verify** whether the child needs it at all).

/// Why the readers have no sandbox on Windows yet, for `low doctor`'s `readers:` line.
pub const UNAVAILABLE: &str = "the AppContainer jail for readers is not built yet on Windows";
