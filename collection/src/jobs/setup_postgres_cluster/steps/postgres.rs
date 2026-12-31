//! Running programs as the postgres user, and asking PostgreSQL.

use anyhow::Result;
use dejavu::{HostCommand, JobContext};
use dejavu_std::{CommandOpts, command};

use crate::jobs::setup_postgres_cluster::config::PostgresClusterConfig;

/// The postgres user's home, which its programs run in. It holds `.pgpass`.
pub const POSTGRES_HOME: &str = "/var/lib/postgresql";

/// `program` with `args`, run as the postgres user. Run it in
/// [`POSTGRES_HOME`], as that user may not enter root's home.
pub fn as_postgres(program: &str, args: &[&str]) -> HostCommand {
    HostCommand::new("runuser").args(&["-u", "postgres", "--", program]).args(args)
}

/// `psql` as the postgres user, printing bare values. `target` is a database
/// name on this host, or a connection string.
pub fn psql(config: &PostgresClusterConfig, target: &str, sql: &str) -> HostCommand {
    let bare = as_postgres(&config.bin("psql"), &["-X", "-A", "-t", "-q", "-v", "ON_ERROR_STOP=1"]);
    let connect = if target.contains('=') {
        bare.arg(target)
    } else {
        bare.args(&["-p", &config.port.to_string(), "-d", target])
    };
    connect.args(&["-c", sql])
}

/// The answer to `sql`, trimmed, or `None` if PostgreSQL could not be asked,
/// such as when it is down or the database does not exist. Never a change.
///
/// # Errors
///
/// If the SSH connection fails.
pub async fn query(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
    target: &str,
    sql: &str,
) -> Result<Option<String>> {
    let look = CommandOpts {
        allow_failure: true,
        read_only: true,
        chdir: POSTGRES_HOME,
        ..CommandOpts::default()
    };
    let output = command(ctx, psql(config, target, sql), look).await?;
    Ok(output.success().then(|| output.stdout.trim().to_owned()))
}

/// Runs `program` with `args` as the postgres user, which changes the host.
/// `stdin` is what it reads, or empty; it is never logged.
///
/// # Errors
///
/// If the SSH connection fails or the program fails.
pub async fn run_as_postgres(
    ctx: &mut JobContext<'_>,
    program: &str,
    args: &[&str],
    stdin: &str,
) -> Result<()> {
    let opts = CommandOpts {
        chdir: POSTGRES_HOME,
        stdin,
        ..CommandOpts::default()
    };
    command(ctx, as_postgres(program, args), opts).await?;
    Ok(())
}
