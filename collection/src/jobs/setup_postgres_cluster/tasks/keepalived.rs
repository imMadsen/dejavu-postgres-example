//! Task: keepalived, which keeps the VIP on the primary.

use anyhow::Result;
use dejavu::{JobContext, quote};
use dejavu_std::{FileOpts, Template, template};
use dejavu_systemd::{AtBoot, ServiceOpts, ServiceState, service};

use crate::jobs::setup_postgres_cluster::config::{ClusterMember, PostgresClusterConfig};

const TARGET_CHECK: &str = "/etc/keepalived/check_primary.sh";
const TARGET_CONF: &str = "/etc/keepalived/keepalived.conf";

/// Writes the primary check and keepalived's config, and runs keepalived:
/// reloaded where they changed, which keeps the VIP where it is.
///
/// # Errors
///
/// If keepalived rejects its config, or systemctl fails.
pub async fn setup_keepalived(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
) -> Result<()> {
    let peers: Vec<&str> = config.peers(me).map(|peer| peer.address.as_str()).collect();

    // keepalived refuses a script that anyone but root could change.
    let root_only = FileOpts {
        owner: "root",
        group: "root",
        mode: 0o755,
        ..FileOpts::default()
    };
    let check = Template::new(include_str!("../../../../templates/check_primary.sh"))
        .set("psql", quote(&config.bin("psql")))
        .set("port", config.port)
        .set("peers", peers.join(" "));
    let check = template(ctx, check, TARGET_CHECK, root_only).await?;

    let peer_lines: Vec<String> = peers.iter().map(|address| format!("        {address}")).collect();
    let conf = Template::new(include_str!("../../../../templates/keepalived.conf"))
        .set("node_name", &me.name)
        .set("address", &me.address)
        .set("peers", peer_lines.join("\n"))
        .set("interface", &config.vip_interface)
        .set("router_id", config.virtual_router_id)
        .set("vip", &config.vip)
        .set("prefix", config.vip_prefix);
    let checked = FileOpts {
        mode: 0o644,
        validate: "keepalived --config-test -f %s",
        ..FileOpts::default()
    };
    let conf = template(ctx, conf, TARGET_CONF, checked).await?;

    let state = if check.changed() || conf.changed() { ServiceState::Reloaded } else { ServiceState::Started };
    let enabled = ServiceOpts {
        at_boot: AtBoot::Enabled,
        ..ServiceOpts::default()
    };
    service(ctx, "keepalived", state, enabled).await?;
    Ok(())
}
