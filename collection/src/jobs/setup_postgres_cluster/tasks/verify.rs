//! Task: check that the VIP leads to the primary, and only to it.

use std::mem;

use anyhow::{Result, ensure};
use dejavu::JobContext;
use dejavu_std::debug;

use crate::jobs::setup_postgres_cluster::config::{ClusterMember, PostgresClusterConfig};
use crate::jobs::setup_postgres_cluster::steps::postgres::query;
use crate::jobs::setup_postgres_cluster::steps::wait::wait_for;

/// Who holds the VIP, as every host of the run sees it.
#[derive(Default)]
pub struct VipHolders {
    /// Each host's member name, and whether it holds the VIP.
    reports: Vec<(String, bool)>,
    checked: bool,
}

impl dejavu::Shared for VipHolders {}

/// Waits for the VIP to settle on `primary`, collects who holds it from
/// every host, and has one host check that exactly the primary does and that
/// the VIP reaches a PostgreSQL that takes writes. Never a change.
///
/// # Errors
///
/// If the VIP is missing, held twice, held by a standby, or does not lead
/// to a primary.
pub async fn verify_vip(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
    primary: &ClusterMember,
) -> Result<()> {
    let holds = format!("ip -o addr show dev {} | grep -qF ' {}/'", config.vip_interface, config.vip);
    let held = if me.id == primary.id {
        wait_for(ctx, &holds, 30).await?
    } else {
        // A former holder may take a few seconds to let go.
        !wait_for(ctx, &format!("! {{ {holds}; }}"), 15).await?
    };
    let name = me.name.clone();
    ctx.shared(|vip: &mut VipHolders| vip.reports.push((name, held)));

    // Wait until every host has said whether it holds it.
    ctx.sync().await?;
    let reports = ctx.shared(|vip: &mut VipHolders| (!mem::replace(&mut vip.checked, true)).then(|| vip.reports.clone()));
    let Some(reports) = reports else {
        return Ok(());
    };

    // A run limited to some hosts can only speak for those.
    let holders: Vec<&str> = reports.iter().filter(|(_, held)| *held).map(|(name, _)| name.as_str()).collect();
    let primary_in_run = reports.iter().any(|(name, _)| *name == primary.name);
    let expected: &[&str] = if primary_in_run { &[primary.name.as_str()] } else { &[] };
    ensure!(
        holders == expected,
        "the VIP {} should be on {} only, but is on [{}]; see `journalctl -u keepalived`",
        config.vip,
        primary.name,
        holders.join(", ")
    );
    let through_vip = query(ctx, config, &config.repmgr_conninfo(&config.vip), "select pg_is_in_recovery()").await?;
    ensure!(
        through_vip.as_deref() == Some("f"),
        "the VIP {} is on {}, but does not lead to a primary that takes writes",
        config.vip,
        primary.name
    );
    debug(ctx, &format!("VIP {} leads to the primary {}", config.vip, primary.name));
    Ok(())
}
