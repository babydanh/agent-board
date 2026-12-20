//! The errors the fleet commands map to a `fleetCommandResult` (`failure` and
//! `commandFailure` in handler.ts).

use super::consts::{
    REASON_BAD_INPUT, REASON_COMMAND_FAILED, REASON_NO_MACHINE, REASON_UNAVAILABLE,
};

/// `CloudControlError`'s code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloudCode {
    BadInput,
    NoMachine,
    Failed,
}

/// What a fleet step failed with, as Node tells its errors apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FleetError {
    /// `FleetUnavailableError`: no usable fleet.json.
    Unavailable,
    /// `FleetCommandKeyError`: the message names the public key to register.
    CommandKey(String),
    /// `CloudControlError`.
    Cloud(CloudCode, String),
    /// Any other `Error` and its message.
    Other(String),
}

impl FleetError {
    pub(crate) fn cloud(code: CloudCode, message: impl Into<String>) -> Self {
        Self::Cloud(code, message.into())
    }

    pub(crate) fn bad_input(message: &str) -> Self {
        Self::Cloud(CloudCode::BadInput, message.to_owned())
    }

    pub(crate) fn failed(message: impl Into<String>) -> Self {
        Self::Cloud(CloudCode::Failed, message.into())
    }
}

/// A refused `fleetCommandResult`: its code and reason.
pub(crate) type Refusal = (&'static str, String);

/// handler.ts `failure`: the cloud control's errors.
pub(crate) fn failure(error: &FleetError) -> Refusal {
    match error {
        FleetError::Cloud(CloudCode::BadInput, _) => ("failed", REASON_BAD_INPUT.to_owned()),
        FleetError::Cloud(CloudCode::NoMachine, _) => ("unavailable", REASON_NO_MACHINE.to_owned()),
        FleetError::Cloud(CloudCode::Failed, message) => ("failed", message.clone()),
        _ => ("failed", REASON_COMMAND_FAILED.to_owned()),
    }
}

/// handler.ts `commandFailure`: the hub's own words for a refused command.
pub(crate) fn command_failure(error: &FleetError) -> Refusal {
    match error {
        FleetError::Unavailable => ("unavailable", REASON_UNAVAILABLE.to_owned()),
        FleetError::CommandKey(message) => ("failed", message.clone()),
        FleetError::Other(message) | FleetError::Cloud(_, message)
            if message.starts_with("Hub từ chối lệnh") =>
        {
            ("failed", message.clone())
        }
        _ => ("failed", REASON_COMMAND_FAILED.to_owned()),
    }
}
