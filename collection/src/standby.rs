//! Subjob: make this node a standby of the primary.

use anyhow::{Result, ensure};
use dejavu::{JobContext, quote};
use dejavu_systemd::{ServiceOpts, ServiceState, service};

use crate::config::{ClusterMember, PostgresClusterConfig};
use crate::repmgr::REPMGR_CONF;
use crate::shell::{as_postgres, psql, query, run, wait_for};

/// Makes this node a standby that streams from `primary`. A node that is a
/// standby already is only registered, if it is not yet. A fresh node is
/// cloned from the primary, which replaces its data: so it is cloned only if
/// it holds nothing but what Debian created.
///
/// # Errors
///
/// If the node holds data of its own, or a command fails.
pub async fn setup_standby<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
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
        let register = format!("{} -f {REPMGR_CONF} standby register --force", quote(&config.bin("repmgr")));
        run(ctx, &as_postgres(&register)).await?;
    }
    Ok(())
}

/// Fails unless the node's PostgreSQL holds only Debian's empty databases,
/// so a clone loses nothing. A former primary has the repmgr database, so it
/// is refused too: it must be rejoined, which keeps what can be kept.
async fn ensure_disposable<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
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
async fn clone_from<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
    primary: &ClusterMember,
) -> Result<()> {
    let unit = config.service();
    service(ctx, &unit, ServiceState::Stopped, ServiceOpts::default()).await?;
    let clone = format!(
        "{} -f {REPMGR_CONF} -h {} -p {} -U repmgr -d repmgr standby clone --force",
        quote(&config.bin("repmgr")),
        quote(&primary.address),
        config.port,
    );
    run(ctx, &as_postgres(&clone)).await?;
    service(ctx, &unit, ServiceState::Started, ServiceOpts::default()).await?;

    let standing_by = format!("[ \"$({})\" = t ]", psql(config, "postgres", "select pg_is_in_recovery()"));
    ensure!(
        wait_for(ctx, &standing_by, 60).await?,
        "{} did not come up as a standby after the clone; see `journalctl -u {unit}`",
        me.name
    );
    Ok(())
}
