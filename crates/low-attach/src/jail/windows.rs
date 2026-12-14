//! Windows: not yet. The readers' jail is to be an AppContainer with no capabilities,
//! named `low.reader`, in a Job object (`low_jail::windows::appcontainer`), which needs
//! LOW's own spawner and folder grants (lane A3). Until then the process boundary stands
//! alone, and [`super::describe`] says so.

use std::path::Path;

/// Nothing holds the readers yet: no plan can be made.
#[derive(Clone, Debug)]
pub(super) enum Plan {}

pub(super) fn check() -> Result<Plan, String> {
    Err(low_jail::windows::appcontainer::UNAVAILABLE.into())
}

pub(super) fn describe(plan: &Plan) -> String {
    match *plan {}
}

pub(super) fn command(
    plan: &Plan,
    _: &Path,
    _: &[String],
    _: &Path,
    _: &Path,
) -> Option<super::Jailed> {
    match *plan {}
}

pub(super) fn wrapper_failed(_: Option<i32>, _: &str) -> bool {
    false
}

/// The AppContainer will hold the child from outside; it puts nothing on itself.
pub(super) fn enter(_: &str, _: &Path, _: &Path) -> Result<(), String> {
    Ok(())
}
