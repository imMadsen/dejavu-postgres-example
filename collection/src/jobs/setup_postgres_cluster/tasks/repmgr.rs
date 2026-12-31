//! Tasks: configure repmgr, and run repmgrd once the node is registered.

use anyhow::Result;
use dejavu::JobContext;
use dejavu_std::{FileOpts, Template, template};
use dejavu_systemd::{AtBoot, DaemonReload, ServiceOpts, ServiceState, daemon_reload, service};

use crate::jobs::setup_postgres_cluster::config::{ClusterMember, PostgresClusterConfig};

/// Where repmgr and repmgrd read their config.
pub const REPMGR_CONF: &str = "/etc/repmgr.conf";
const TARGET_SUDOERS: &str = "/etc/sudoers.d/repmgr";
const TARGET_REPMGRD_UNIT: &str = "/etc/systemd/system/repmgrd.service";

/// What [`configure_repmgr`] changed.
pub struct RepmgrChanges {
    /// Whether repmgrd must restart to see the change.
    pub restart_repmgrd: bool,
}

/// Writes `/etc/repmgr.conf` for `me`, lets postgres restart PostgreSQL with
/// sudo, and installs a systemd unit for repmgrd.
///
/// # Errors
///
/// If a file cannot be written, or sudo rejects the sudoers rule.
pub async fn configure_repmgr(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
) -> Result<RepmgrChanges> {
    let service = config.service();
    let conf = Template::new(include_str!("../../../../templates/repmgr.conf"))
        .set("node_id", me.id)
        .set("node_name", &me.name)
        .set("priority", me.priority)
        .set("conninfo", config.repmgr_conninfo(&me.address))
        .set("data_dir", config.data_dir())
        .set("config_dir", config.config_dir())
        .set("bin_dir", config.bin(""))
        .set("repmgr", config.bin("repmgr"))
        .set("service", &service)
        .set("reconnect_attempts", config.reconnect_attempts)
        .set("reconnect_interval", config.reconnect_interval);
    let readable_by_postgres = FileOpts {
        owner: "root",
        group: "postgres",
        mode: 0o640,
        ..FileOpts::default()
    };
    let conf = template(ctx, conf, REPMGR_CONF, readable_by_postgres).await?;

    // A broken sudoers file would break sudo for everyone, so check it first.
    let checked = FileOpts {
        owner: "root",
        group: "root",
        mode: 0o440,
        validate: "visudo -cqf %s",
        ..FileOpts::default()
    };
    let sudoers = Template::new(include_str!("../../../../templates/sudoers")).set("service", &service);
    template(ctx, sudoers, TARGET_SUDOERS, checked).await?;

    let unit = Template::new(include_str!("../../../../templates/repmgrd.service"))
        .set("service", &service)
        .set("repmgrd", config.bin("repmgrd"));
    let unit = template(ctx, unit, TARGET_REPMGRD_UNIT, FileOpts::default()).await?;
    if unit.changed() {
        // Also when the unit is new: it then replaces the one systemd made
        // from Debian's init script, which systemd does not notice by itself.
        daemon_reload(ctx, DaemonReload::Always).await?;
    }
    Ok(RepmgrChanges {
        restart_repmgrd: conf.changed() || unit.changed(),
    })
}

/// Runs repmgrd, which fails over when the primary is lost, and restarts it
/// where its config or unit changed. It needs the node to be registered first.
///
/// # Errors
///
/// If systemctl fails.
pub async fn run_repmgrd(ctx: &mut JobContext<'_>, changes: &RepmgrChanges) -> Result<()> {
    let state = if changes.restart_repmgrd { ServiceState::Restarted } else { ServiceState::Started };
    let opts = ServiceOpts {
        at_boot: AtBoot::Enabled,
        ..ServiceOpts::default()
    };
    service(ctx, "repmgrd", state, opts).await?;
    Ok(())
}
