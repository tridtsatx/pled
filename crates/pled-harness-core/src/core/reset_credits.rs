//! `Request::ResetCredits` and `Request::RedeemResetCredit`: the saved usage resets of
//! a ChatGPT login, read and spent on the user's word. The policy that spends them by
//! itself is `crate::codex_resets`.

use pled_harness_types::{Reply, Request};

use super::Core;

fn error(message: impl ToString) -> Reply {
    Reply::Error {
        message: message.to_string(),
    }
}

impl Core {
    pub(crate) async fn handle_reset_credits(&self, req: &Request) -> Option<Reply> {
        match req {
            Request::ResetCredits { provider } => Some(self.reset_credits(provider).await),
            Request::RedeemResetCredit { provider } => {
                Some(self.redeem_reset_credit(provider).await)
            }
            _ => None,
        }
    }

    async fn reset_credits(&self, provider: &str) -> Reply {
        let Some(handle) = self.providers().resolve_provider(provider).await else {
            return error(format!("unknown provider '{provider}'"));
        };
        match crate::codex_resets::list(handle.as_ref()).await {
            Ok(list) => Reply::ResetCredits(Box::new(list)),
            Err(err) => error(err),
        }
    }

    async fn redeem_reset_credit(&self, provider: &str) -> Reply {
        let Some(handle) = self.providers().resolve_provider(provider).await else {
            return error(format!("unknown provider '{provider}'"));
        };
        match crate::codex_resets::redeem(handle.as_ref()).await {
            Ok(redeemed) => Reply::ResetRedeemed(Box::new(redeemed)),
            Err(err) => error(err),
        }
    }
}
