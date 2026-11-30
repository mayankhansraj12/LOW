//! `profiles.list`, `skills.list`, `projects.scratch`, `sessions.fork` and
//! `complete.refs`: the general harness's methods (plan-finish F5-02). HOST fills them;
//! until then each answers `unsupported`.

use crate::dispatch::{Ctx, Reply};
use crate::wire::Request;
use std::sync::Arc;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    let _ = ctx;
    match req {
        R::ProfilesList(_)
        | R::SkillsList(_)
        | R::ProjectsScratch(_)
        | R::SessionsFork(_)
        | R::CompleteRefs(_) => None,
        _ => None,
    }
}
