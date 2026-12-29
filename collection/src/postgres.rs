//! Subjob: configure PostgreSQL the same way on every node.

use std::fmt::Display;
use std::net::IpAddr;

use anyhow::{Result, ensure};
use dejavu::JobContext;
use dejavu_std::{FileOpts, confirm, debug, template, vars};
use dejavu_systemd::{ServiceOpts, ServiceState, service};

use crate::config::PostgresClusterConfig;
use crate::repmgr::REPMGR_CONF;
use crate::secret::secret_file;
use crate::shell::{holds, query};

/// Where the postgres user's password file is: repmgr, the standbys and the
/// keepalived check all log in with it.
const PGPASS: &str = "/var/lib/postgresql/.pgpass";

/// `address` as a network of just itself, such as `10.0.0.1/32`.
fn single(address: &str) -> String {
    let bits = match address.parse::<IpAddr>() {
        Ok(IpAddr::V6(_)) => 128,
        Ok(IpAddr::V4(_)) | Err(_) => 32,
    };
    format!("{address}/{bits}")
}

/// `value` as a quoted `postgresql.conf` value.
fn conf_value(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "''"))
}

/// `field` escaped for a `.pgpass` line.
fn pgpass_field(field: &str) -> String {
    field.replace('\\', "\\\\").replace(':', "\\:")
}

/// Writes the settings, `pg_hba.conf` and the password file, then restarts
/// or reloads PostgreSQL where they changed. A node that already serves the
/// cluster is restarted only if [`PostgresClusterConfig::restart_postgres`]
/// agrees, which is asked for if no override sets it.
///
/// # Errors
///
/// If PostgreSQL is stopped on a node that may have been primary, a file
/// cannot be written, or PostgreSQL rejects `pg_hba.conf`.
pub async fn configure_postgres<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    config: &PostgresClusterConfig,
    repmgr_password: &str,
) -> Result<()>
where
    THost: PartialEq + Display,
    TTag: Ord + Display,
{
    let unit = config.service();
    if !holds(ctx, &format!("systemctl is-active --quiet {unit}")).await? {
        // Safe to start: a node the job never set up (no repmgr.conf), or a
        // standby. A former primary must not come back as a second one.
        let safe = format!("test ! -e {REPMGR_CONF} || test -e {}/standby.signal", config.data_dir());
        ensure!(
            holds(ctx, &safe).await?,
            "{unit} is stopped on {}, and may have been the primary. It is not started here, as it must \
             not come back as a second primary: rejoin it with `repmgr node rejoin`, then run the job again",
            ctx.host_name()
        );
        service(ctx, &unit, ServiceState::Started, ServiceOpts::default()).await?;
    }
    // A node with the repmgr database is already part of the cluster.
    let in_service = query(ctx, config, "repmgr", "select 1").await?.is_some();

    let owned = FileOpts {
        owner: Some("postgres".into()),
        group: Some("postgres".into()),
        mode: Some(0o640),
        ..FileOpts::default()
    };

    let settings: Vec<String> = config
        .postgres_settings
        .iter()
        .map(|setting| format!("{} = {}", setting.name, conf_value(&setting.value)))
        .collect();
    let vars = vars! { port = config.port, settings = settings.join("\n") };
    let dest = format!("{}/conf.d/cluster.conf", config.config_dir());
    let settings = template!(ctx, "templates/postgresql.conf", &dest, &vars, owned.clone()).await?;

    let members: Vec<String> = config
        .members
        .iter()
        .flat_map(|member| {
            let network = single(&member.address);
            [
                format!("host    repmgr       repmgr    {network:<16} scram-sha-256"),
                format!("host    replication  repmgr    {network:<16} scram-sha-256"),
            ]
        })
        .collect();
    let clients: Vec<String> = config
        .client_networks
        .iter()
        .map(|network| format!("host    all          all       {network:<16} scram-sha-256"))
        .collect();
    let vars = vars! { members = members.join("\n"), clients = clients.join("\n") };
    let dest = format!("{}/pg_hba.conf", config.config_dir());
    let hba = template!(ctx, "templates/pg_hba.conf", &dest, &vars, owned).await?;

    let pgpass = format!("*:{}:*:repmgr:{}\n", config.port, pgpass_field(repmgr_password));
    secret_file(ctx, PGPASS, pgpass, "postgres", 0o600).await?;

    if settings.changed() {
        let agreed = !in_service
            || confirm(ctx, "Restart PostgreSQL where its settings changed?", |c: &PostgresClusterConfig| {
                &c.restart_postgres
            })
            .await?;
        if agreed {
            service(ctx, &unit, ServiceState::Restarted, ServiceOpts::default()).await?;
        } else {
            debug(ctx, "settings changed, but PostgreSQL was not restarted: they apply at its next restart");
        }
    } else if hba.changed() {
        service(ctx, &unit, ServiceState::Reloaded, ServiceOpts::default()).await?;
    }

    // PostgreSQL keeps its old rules if it cannot read the new ones, so ask it.
    let errors = query(ctx, config, "postgres", "select count(*) from pg_hba_file_rules where error is not null").await?;
    ensure!(
        errors.as_deref() == Some("0"),
        "PostgreSQL rejects {dest}; see `select * from pg_hba_file_rules where error is not null`"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_values() {
        assert_eq!(conf_value("it's"), "'it''s'", "quotes are doubled");
        assert_eq!(conf_value("a\\b"), "'a\\\\b'", "backslashes are doubled");
        assert_eq!(pgpass_field("a:b\\c"), "a\\:b\\\\c", "colons and backslashes are escaped");
    }

    #[test]
    fn makes_single_networks() {
        assert_eq!(single("10.0.0.1"), "10.0.0.1/32", "IPv4");
        assert_eq!(single("fd00::1"), "fd00::1/128", "IPv6");
    }
}
