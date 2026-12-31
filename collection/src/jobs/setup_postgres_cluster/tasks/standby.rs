//! Task: make this node a standby of the primary.

use anyhow::{Result, ensure};
use dejavu::JobContext;
use dejavu_systemd::{ServiceOpts, ServiceState, service};

use crate::jobs::setup_postgres_cluster::config::{ClusterMember, PostgresClusterConfig};
use crate::jobs::setup_postgres_cluster::steps::postgres::{POSTGRES_HOME, psql, query, run_as_postgres};
use crate::jobs::setup_postgres_cluster::steps::wait::wait_for;

use super::repmgr::REPMGR_CONF;

/// Makes this node a standby that streams from `primary`. A node that is a
/// standby already is only registered, if it is not yet. A fresh node is
/// cloned from the primary, which replaces its data: so it is cloned only if
/// it holds nothing but what Debian created.
///
/// # Errors
///
/// If the node holds data of its own, or a command fails.
pub async fn setup_standby(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
    primary: &ClusterMember,
) -> Result<()> {
    let in_recovery = query(ctx, config, "postgres", "select pg_is_in_recovery()").await?;
    if in_recovery.as_deref() != Some("t") {
        ensure_disposable(ctx, config, me).await?;
        clone_from(ctx, config, me, primary).await?;
    }

    let sql = format!("select type from repmgr.nodes where node_id = {} and active", me.id);
    if query(ctx, config, "repmgr", &sql).await?.as_deref() != Some("standby") {
        let register = ["-f", REPMGR_CONF, "standby", "register", "--force"];
        run_as_postgres(ctx, &config.bin("repmgr"), &register, "").await?;
    }
    Ok(())
}

/// Fails unless the node's PostgreSQL holds only Debian's empty databases,
/// so a clone loses nothing. A former primary has the repmgr database, so it
/// is refused too: it must be rejoined, which keeps what can be kept.
async fn ensure_disposable(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
) -> Result<()> {
    let databases = "select count(*) from pg_database where datname not in ('postgres', 'template0', 'template1')";
    let tables = "select count(*) from pg_class where relnamespace = 'public'::regnamespace";
    let empty = query(ctx, config, "postgres", databases).await?.as_deref() == Some("0")
        && query(ctx, config, "postgres", tables).await?.as_deref() == Some("0");
    ensure!(
        empty,
        "{} should become a standby, but its PostgreSQL holds data, which cloning would delete. If it is a \
         former primary, bring it back with `repmgr node rejoin`; if the data can go, drop it. Then run the job again",
        me.name
    );
    Ok(())
}

/// Replaces the node's data with a copy of `primary`'s and starts it as a
/// standby.
async fn clone_from(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
    primary: &ClusterMember,
) -> Result<()> {
    let unit = config.service();
    service(ctx, &unit, ServiceState::Stopped, ServiceOpts::default()).await?;
    let port = config.port.to_string();
    let from = ["-f", REPMGR_CONF, "-h", &primary.address, "-p", &port, "-U", "repmgr", "-d", "repmgr"];
    let clone = [&from[..], &["standby", "clone", "--force"]].concat();
    run_as_postgres(ctx, &config.bin("repmgr"), &clone, "").await?;
    service(ctx, &unit, ServiceState::Started, ServiceOpts::default()).await?;

    let in_recovery = psql(config, "postgres", "select pg_is_in_recovery()");
    let standing_by = format!("cd {POSTGRES_HOME} && [ \"$({in_recovery})\" = t ]");
    ensure!(
        wait_for(ctx, &standing_by, 60).await?,
        "{} did not come up as a standby after the clone; see `journalctl -u {unit}`",
        me.name
    );
    Ok(())
}
