//! O que o refino pede ao diário: a proposta que espera, o sim ou o não da pessoa e a volta a uma versão.

use std::sync::Arc;

use vesta_contract::agents::*;

use crate::{Ctx, serve as on};

pub fn serve(ctx: &Arc<Ctx>) {
    on(ctx, |c, r: ProposeAgent| {
        c.edit(&r.id, |a, _| {
            a.proposal = Some(r.proposal);
            Ok(())
        })
        .map(drop)
    });
    on(ctx, |c, ApplyAgentProposal(id)| c.edit(&id, |a, now| a.apply_proposal(now)).map(drop));
    on(ctx, |c, DiscardAgentProposal(id)| {
        c.edit(&id, |a, now| {
            a.proposal = None;
            a.reviewed_at = now;
            Ok(())
        })
        .map(drop)
    });
    on(ctx, |c, r: RestoreAgentVersion| c.edit(&r.id, |a, now| a.restore_version(r.n, now)).map(drop));
    on(ctx, |c, MarkAgentReviewed(id)| {
        c.edit(&id, |a, now| {
            a.reviewed_at = now;
            Ok(())
        })
        .map(drop)
    });
}
