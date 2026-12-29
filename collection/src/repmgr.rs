//! Subjobs: configure repmgr, and run repmgrd once the node is registered.

use anyhow::Result;
use dejavu::JobContext;
use dejavu_std::{FileOpts, template, vars};
use dejavu_systemd::{DaemonReload, ServiceOpts, ServiceState, daemon_reload, service};

use crate::config::{ClusterMember, PostgresClusterConfig};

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
pub async fn configure_repmgr<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
) -> Result<RepmgrChanges> {
    let service = config.service();
    let vars = vars! {
        node_id = me.id,
        node_name = me.name,
        priority = me.priority,
        conninfo = config.repmgr_conninfo(&me.address),
        data_dir = config.data_dir(),
        config_dir = config.config_dir(),
        bin_dir = config.bin(""),
        repmgr = config.bin("repmgr"),
        service,
        reconnect_attempts = config.reconnect_attempts,
        reconnect_interval = config.reconnect_interval,
    };
    let readable_by_postgres = FileOpts {
        owner: Some("root".into()),
        group: Some("postgres".into()),
        mode: Some(0o640),
        ..FileOpts::default()
    };
    let conf = template!(ctx, "templates/repmgr.conf", REPMGR_CONF, &vars, readable_by_postgres).await?;

    // A broken sudoers file would break sudo for everyone, so check it first.
    let sudoers = FileOpts {
        owner: Some("root".into()),
        group: Some("root".into()),
        mode: Some(0o440),
        validate: Some("visudo -cqf %s".into()),
    };
    template!(ctx, "templates/sudoers", TARGET_SUDOERS, &vars! { service }, sudoers).await?;

    let vars = vars! { service, repmgrd = config.bin("repmgrd") };
    let unit = template!(ctx, "templates/repmgrd.service", TARGET_REPMGRD_UNIT, &vars, FileOpts::default()).await?;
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
pub async fn run_repmgrd<THost, TTag>(ctx: &mut JobContext<'_, THost, TTag>, changes: &RepmgrChanges) -> Result<()> {
    let state = if changes.restart_repmgrd { ServiceState::Restarted } else { ServiceState::Started };
    let opts = ServiceOpts {
        enabled: Some(true),
        ..ServiceOpts::default()
    };
    service(ctx, "repmgrd", state, opts).await?;
    Ok(())
}
