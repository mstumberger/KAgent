//! The place where a Step-up will be checked (remote.md section 9.4). Until the challenge and its signature exist no request can prove
//! one, so everything of class `stepUp` is refused. This is the one seam: `proof` is what that work fills in.

use axum::extract::Request;
use kagent_core::audit::remote::RemoteOrigin;

/// Where a request carries its Step-up.
pub const HEADER: &str = "x-kagent-step-up";

/// A Step-up that was checked for exactly this request. No value of it can be made yet.
pub enum StepUpProof {}

/// The proof the request carries for `origin`: none, whatever `X-KAgent-Step-Up` says.
pub fn proof(_origin: &RemoteOrigin, _req: &Request) -> Option<StepUpProof> {
    None
}
