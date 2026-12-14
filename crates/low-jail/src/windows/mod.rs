//! Windows: a Job object per process tree ([`job`]), and the pieces of the `restricted`
//! command sandbox and the readers' AppContainer (plan-windows-shell 2.2), which lanes A3
//! and A7 fill.

pub mod acl;
pub mod appcontainer;
pub mod job;
pub mod sid;
pub mod spawn;
pub mod token;
