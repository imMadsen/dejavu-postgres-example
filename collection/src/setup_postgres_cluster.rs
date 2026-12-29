//! The job that sets up the cluster.

use std::fmt::Display;

use anyhow::Result;
use dejavu::JobContext;
use dejavu_std::{debug, prompt};

use crate::config::PostgresClusterConfig;
use crate::keepalived::setup_keepalived;
use crate::node::identify_node;
use crate::packages::install_packages;
use crate::postgres::configure_postgres;
use crate::primary::{find_primary, setup_primary};
use crate::repmgr::{configure_repmgr, run_repmgrd};
use crate::standby::setup_standby;
use crate::verify::verify_vip;

/// Sets up a highly available PostgreSQL cluster on every member at once.
///
/// - **repmgr** runs streaming replication: one primary, the other nodes
///   standbys that each hold a full copy.
/// - **repmgrd** watches the primary on every node. When it is gone, the
///   standbys agree, promote the one with the highest priority, and the rest
///   follow it.
/// - **keepalived** keeps a virtual IP (the VIP) on whichever node is
///   primary, so clients always connect to the same address.
///
/// The hosts wait for each other (`sync`) where one needs another: the
/// standbys clone the primary only once it is ready, and the VIP is checked
/// only once every node runs keepalived.
///
/// The job is safe to run again: it looks before it changes anything, and
/// follows whichever node is primary now, also after a failover. It never
/// deletes data: a node is cloned from the primary only if it holds nothing
/// but Debian's empty databases. A former primary must be brought back by a
/// person, with `repmgr node rejoin`.
///
/// # Errors
///
/// If the config is invalid, a node cannot be set up, or the VIP does not
/// end up on the primary.
pub async fn setup_postgres_cluster<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    config: PostgresClusterConfig,
) -> Result<()>
where
    THost: PartialEq + Display,
    TTag: Ord + Display,
{
    config.validate()?;
    let me = identify_node(ctx, &config).await?;
    let password = prompt(
        ctx,
        "Password of the repmgr user, which the nodes log in with?",
        |c: &PostgresClusterConfig| &c.repmgr_password,
    )
    .await?;

    // Every node alike.
    install_packages(ctx, &config).await?;
    configure_postgres(ctx, &config, &password).await?;
    let repmgr = configure_repmgr(ctx, &config, &me).await?;

    // The primary first, then the standbys, which clone it. Looked for once
    // no node is restarting PostgreSQL, so every node sees the same.
    ctx.sync().await?;
    let primary = find_primary(ctx, &config).await?;
    let role = if me.id == primary.id { "the primary" } else { "a standby" };
    debug(ctx, &format!("{} is {role}", me.name));
    if me.id == primary.id {
        setup_primary(ctx, &config, &me, &password).await?;
    }
    ctx.sync().await?;
    if me.id != primary.id {
        setup_standby(ctx, &config, &me, &primary).await?;
    }
    ctx.sync().await?;

    // Failover and the VIP, once every node is in the cluster.
    run_repmgrd(ctx, &repmgr).await?;
    setup_keepalived(ctx, &config, &me).await?;
    ctx.sync().await?;
    verify_vip(ctx, &config, &me, &primary).await
}
