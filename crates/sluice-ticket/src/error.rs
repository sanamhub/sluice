//! The one way a ticket is refused.

/// A ticket that breaks a rule of `SPEC.md` section 4. The message never holds a part of the
/// ticket. `sluice_core::Error` takes it as its `Policy` variant, with the same text.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// Refused by rule.
    #[error("policy denied: {0}")]
    Policy(String),
}
