//! Subjob: keepalived, which keeps the VIP on the primary.

use anyhow::Result;
use dejavu::{JobContext, quote};
use dejavu_std::{FileOpts, template, vars};
use dejavu_systemd::{ServiceOpts, ServiceState, service};

use crate::config::{ClusterMember, PostgresClusterConfig};

const TARGET_CHECK: &str = "/etc/keepalived/check_primary.sh";
const TARGET_CONF: &str = "/etc/keepalived/keepalived.conf";

/// Writes the primary check and keepalived's config, and runs keepalived:
/// reloaded where they changed, which keeps the VIP where it is.
///
/// # Errors
///
/// If keepalived rejects its config, or systemctl fails.
pub async fn setup_keepalived<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
) -> Result<()> {
    let peers: Vec<&str> = config.peers(me).map(|peer| peer.address.as_str()).collect();

    // keepalived refuses a script that anyone but root could change.
    let root_only = FileOpts {
        owner: Some("root".into()),
        group: Some("root".into()),
        mode: Some(0o755),
        ..FileOpts::default()
    };
    let vars = vars! {
        psql = quote(&config.bin("psql")),
        port = config.port,
        peers = peers.join(" "),
    };
    let check = template!(ctx, "templates/check_primary.sh", TARGET_CHECK, &vars, root_only).await?;

    let peer_lines: Vec<String> = peers.iter().map(|address| format!("        {address}")).collect();
    let vars = vars! {
        node_name = me.name,
        address = me.address,
        peers = peer_lines.join("\n"),
        interface = config.vip_interface,
        router_id = config.virtual_router_id,
        vip = config.vip,
        prefix = config.vip_prefix,
    };
    let checked = FileOpts {
        mode: Some(0o644),
        validate: Some("keepalived --config-test -f %s".into()),
        ..FileOpts::default()
    };
    let conf = template!(ctx, "templates/keepalived.conf", TARGET_CONF, &vars, checked).await?;

    let state = if check.changed() || conf.changed() { ServiceState::Reloaded } else { ServiceState::Started };
    let enabled = ServiceOpts {
        enabled: Some(true),
        ..ServiceOpts::default()
    };
    service(ctx, "keepalived", state, enabled).await?;
    Ok(())
}
