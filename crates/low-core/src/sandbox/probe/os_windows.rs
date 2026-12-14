//! The probes only Windows has (plan-windows-shell 2.2): `registry_refused`,
//! `privileges_dropped`, `console_refused`, `ui_refused`, `credentials_refused`, and the
//! escapes through the Task Scheduler, Explorer and WMI. Stub: lane A3 fills it.

use super::{Add, Spec};

pub(super) fn child(_s: &Spec, _add: &mut Add<'_>) {}
