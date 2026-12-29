//! Small helpers for the commands the subjobs run.

use anyhow::Result;
use dejavu::{JobContext, quote};
use dejavu_std::{CommandOpts, command};

use crate::config::PostgresClusterConfig;

/// Options for a command that only looks: it may fail, and never counts as a change.
pub fn look() -> CommandOpts {
    CommandOpts {
        allow_failure: true,
        read_only: true,
        ..CommandOpts::default()
    }
}

/// `cmd` run as the postgres user, from its home, so it uses its `.pgpass`.
pub fn as_postgres(cmd: &str) -> String {
    format!("cd /var/lib/postgresql && runuser -u postgres -- {cmd}")
}

/// `psql` as the postgres user, printing bare values. `target` is a database
/// name on this host, or a connection string.
pub fn psql(config: &PostgresClusterConfig, target: &str, sql: &str) -> String {
    let psql = quote(&config.bin("psql"));
    let connect = if target.contains('=') {
        quote(target)
    } else {
        format!("-p {} -d {}", config.port, quote(target))
    };
    as_postgres(&format!("{psql} -X -A -t -q -v ON_ERROR_STOP=1 {connect} -c {}", quote(sql)))
}

/// The answer to `sql`, trimmed, or `None` if PostgreSQL could not be asked,
/// such as when it is down or the database does not exist. Never a change.
///
/// # Errors
///
/// If the SSH connection fails.
pub async fn query<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    config: &PostgresClusterConfig,
    target: &str,
    sql: &str,
) -> Result<Option<String>> {
    let output = command(ctx, &psql(config, target, sql), look()).await?;
    Ok(output.success().then(|| output.stdout.trim().to_owned()))
}

/// Whether the shell condition `condition` holds. Never a change.
///
/// # Errors
///
/// If the SSH connection fails.
pub async fn holds<THost, TTag>(ctx: &mut JobContext<'_, THost, TTag>, condition: &str) -> Result<bool> {
    Ok(command(ctx, condition, look()).await?.success())
}

/// Runs `cmd`, which changes the host, and fails if it fails.
///
/// # Errors
///
/// If the SSH connection fails or the command fails.
pub async fn run<THost, TTag>(ctx: &mut JobContext<'_, THost, TTag>, cmd: &str) -> Result<()> {
    command(ctx, cmd, CommandOpts::default()).await?;
    Ok(())
}

/// Waits up to `seconds` for the shell condition `condition` to hold.
/// Whether it did. Never a change.
///
/// # Errors
///
/// If the SSH connection fails.
pub async fn wait_for<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    condition: &str,
    seconds: u32,
) -> Result<bool> {
    holds(ctx, &format!("for i in $(seq {seconds}); do if {condition}; then exit 0; fi; sleep 1; done; exit 1")).await
}
