//! Wire JSON types for post-resolution target vetting across Android JNI.

use anyhow::Result;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use super::protocol::{encode_err_coded, encode_ok};
use crate::session::project::vet::{ResolvedTargetVerdict, ResolvedTargetVetRequest};
use crate::types::{RejectedTarget, ResolvedTargetInfo, Trouble};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct WireVetResolvedTargetRequest {
    pub goal: String,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub front_title: String,
    #[serde(default)]
    pub from_url: Option<String>,
    #[serde(default)]
    pub asked_target: String,
    pub resolved: ResolvedTargetInfo,
    #[serde(default)]
    pub rejected_targets: Vec<RejectedTarget>,
    #[serde(default)]
    pub crop_jpeg_b64: Option<String>,
    #[serde(default)]
    pub pre_vet_answered: bool,
    #[serde(default)]
    pub changes_state: bool,
    #[serde(default)]
    pub was_doubted: bool,
}

impl WireVetResolvedTargetRequest {
    pub fn into_vet_request(self) -> Result<ResolvedTargetVetRequest> {
        let crop_jpeg = self
            .crop_jpeg_b64
            .filter(|b64| !b64.is_empty())
            .map(|b64| STANDARD.decode(b64))
            .transpose()?;
        Ok(ResolvedTargetVetRequest {
            goal: self.goal,
            context: self.context,
            front_title: self.front_title,
            from_url: self.from_url,
            asked_target: self.asked_target,
            resolved: self.resolved,
            rejected_targets: self.rejected_targets,
            crop_jpeg,
            pre_vet_answered: self.pre_vet_answered,
            changes_state: self.changes_state,
            was_doubted: self.was_doubted,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WireVetResolvedTargetVerdict {
    Allowed,
    Denied {
        reason: String,
        #[serde(default)]
        doubted: bool,
    },
    Stopped {
        #[serde(default)]
        reason: String,
    },
}

impl From<&ResolvedTargetVerdict> for WireVetResolvedTargetVerdict {
    fn from(verdict: &ResolvedTargetVerdict) -> Self {
        if verdict.allowed {
            Self::Allowed
        } else {
            Self::Denied {
                reason: verdict
                    .reason
                    .clone()
                    .unwrap_or_else(|| "resolved target did not match the request".to_string()),
                doubted: !verdict.rejected_locally,
            }
        }
    }
}

impl WireVetResolvedTargetVerdict {
    pub fn stopped(reason: impl Into<String>) -> Self {
        Self::Stopped {
            reason: reason.into(),
        }
    }
}

pub fn encode_vet_result(result: Result<ResolvedTargetVerdict, Trouble>) -> Vec<u8> {
    match result {
        Ok(verdict) => match serde_json::to_value(WireVetResolvedTargetVerdict::from(&verdict)) {
            Ok(val) => encode_ok(val),
            Err(e) => encode_err_coded("unavailable", &format!("verdict serialization error: {e}")),
        },
        Err(Trouble::Stopped(why)) => {
            match serde_json::to_value(WireVetResolvedTargetVerdict::stopped(why.reason())) {
                Ok(val) => encode_ok(val),
                Err(e) => {
                    encode_err_coded("unavailable", &format!("verdict serialization error: {e}"))
                }
            }
        }
        Err(Trouble::Problem(_, msg)) => encode_err_coded("unavailable", &msg),
    }
}
