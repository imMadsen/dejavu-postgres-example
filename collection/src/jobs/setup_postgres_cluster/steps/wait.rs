//! Asking the host about a condition, and waiting for it.

use anyhow::Result;
use dejavu::JobContext;
use dejavu_std::{CommandOpts, command};

/// Whether the shell condition `condition` holds. Never a change.
///
/// # Errors
///
/// If the SSH connection fails.
pub async fn holds(ctx: &mut JobContext<'_>, condition: &str) -> Result<bool> {
    let look = CommandOpts {
        allow_failure: true,
        read_only: true,
        ..CommandOpts::default()
    };
    Ok(command(ctx, condition, look).await?.success())
}

/// Waits up to `seconds` for the shell condition `condition` to hold.
/// Whether it did. Never a change.
///
/// # Errors
///
/// If the SSH connection fails.
pub async fn wait_for(ctx: &mut JobContext<'_>, condition: &str, seconds: u32) -> Result<bool> {
    holds(ctx, &format!("for i in $(seq {seconds}); do if {condition}; then exit 0; fi; sleep 1; done; exit 1")).await
}
