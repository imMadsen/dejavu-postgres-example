//! Task: install PostgreSQL, repmgr and keepalived.

use std::time::Duration;

use anyhow::Result;
use dejavu::JobContext;
use dejavu_apt::{AptOpts, AptUpdateOpts, PackageState, apt, apt_update};

use crate::jobs::setup_postgres_cluster::config::PostgresClusterConfig;

/// Installs the packages of every node. Debian creates and starts the
/// cluster `main` with them; the later subjobs configure it.
///
/// # Errors
///
/// If apt fails.
pub async fn install_packages(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
) -> Result<()> {
    let hourly = AptUpdateOpts {
        if_older_than: Duration::from_secs(60 * 60),
    };
    apt_update(ctx, hourly).await?;

    let postgres = format!("postgresql-{}", config.postgres_version);
    let repmgr = format!("postgresql-{}-repmgr", config.postgres_version);
    let packages = [
        postgres.as_str(),
        repmgr.as_str(),
        "keepalived",
        // repmgr restarts PostgreSQL through systemctl with sudo.
        "sudo",
        // `ip`, to see who holds the VIP.
        "iproute2",
    ];
    let lean = AptOpts { skip_recommends: true };
    apt(ctx, &packages, PackageState::Present, lean).await?;
    Ok(())
}
