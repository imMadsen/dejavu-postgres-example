//! Tasks: find the primary, and set it up.

use anyhow::{Result, bail, ensure};
use dejavu::{JobContext, Secret, quote};
use dejavu_std::{CommandOpts, command, debug};

use crate::jobs::setup_postgres_cluster::config::{ClusterMember, PostgresClusterConfig};
use crate::jobs::setup_postgres_cluster::steps::postgres::{POSTGRES_HOME, psql, query, run_as_postgres};

use super::repmgr::REPMGR_CONF;

/// Finds the member that is primary now: the one that answers as repmgr and
/// is not in recovery. A node only answers as repmgr once it has joined the
/// cluster, so if none does, the cluster is new and `initial_primary`
/// starts it. Every host asks every member, so all agree, even on a run
/// limited to some of them.
///
/// # Errors
///
/// If two members are primary: the cluster is split, and a person has to
/// decide which one keeps its data.
pub async fn find_primary(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
) -> Result<ClusterMember> {
    // One read-only command that asks all, printing `name answer` lines.
    let asks: Vec<String> = config
        .members
        .iter()
        .map(|member| {
            let ask = psql(config, &config.repmgr_conninfo(&member.address), "select pg_is_in_recovery()");
            format!("echo {} $({ask} 2>/dev/null || echo unreachable)", quote(&member.name))
        })
        .collect();
    let look = CommandOpts {
        read_only: true,
        chdir: POSTGRES_HOME,
        ..CommandOpts::default()
    };
    let output = command(ctx, &asks.join("; "), look).await?;

    let primaries: Vec<&ClusterMember> = output
        .stdout
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|&(_, answer)| answer.trim() == "f")
        .filter_map(|(name, _)| config.member(name))
        .collect();
    match primaries.as_slice() {
        [] => {
            debug(ctx, &format!("no primary answers: {} starts the cluster", config.initial_primary));
            let Some(initial) = config.member(&config.initial_primary) else {
                bail!("initial_primary {:?} is not a member", config.initial_primary);
            };
            Ok(initial.clone())
        }
        [primary] => Ok((*primary).clone()),
        [..] => {
            let names: Vec<&str> = primaries.iter().map(|member| member.name.as_str()).collect();
            bail!(
                "split brain: {} are all primary. Keep one, and bring each other back as a standby with \
                 `repmgr node rejoin`, then run the job again",
                names.join(" and ")
            )
        }
    }
}

/// Makes this node the primary of the cluster: the repmgr user with its
/// password and database, and its registration. Each is looked at first and
/// only done if missing.
///
/// # Errors
///
/// If this node is a standby, or a command fails.
pub async fn setup_primary(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
    repmgr_password: &Secret,
) -> Result<()> {
    let in_recovery = query(ctx, config, "postgres", "select pg_is_in_recovery()").await?;
    ensure!(
        in_recovery.as_deref() == Some("f"),
        "{} should become the primary, but it is a standby or down. Is another node primary, but unreachable?",
        me.name
    );

    let role = query(ctx, config, "postgres", "select 1 from pg_roles where rolname = 'repmgr'").await?;
    if role.as_deref() != Some("1") {
        // repmgr needs a superuser to install its extension and to promote.
        run_as_postgres(ctx, &config.bin("createuser"), &["--superuser", "--replication", "repmgr"], "").await?;
    }
    let database = query(ctx, config, "postgres", "select 1 from pg_database where datname = 'repmgr'").await?;
    if database.as_deref() != Some("1") {
        run_as_postgres(ctx, &config.bin("createdb"), &["--owner=repmgr", "repmgr"], "").await?;
    }

    // Logging in over the network with `.pgpass` proves the password, and
    // pg_hba.conf, are right; only if it fails is the password set.
    let conninfo = config.repmgr_conninfo(&me.address);
    if query(ctx, config, &conninfo, "select 1").await?.is_none() {
        // On stdin, as other users of the host can see a command line. Escaped
        // with `map`, so that an error which quotes it is masked too.
        let escaped = repmgr_password.map(|text| text.replace('\'', "''"));
        let sql = format!("alter role repmgr with password '{}';\n", escaped.reveal());
        let port = config.port.to_string();
        let args = ["-X", "-q", "-v", "ON_ERROR_STOP=1", "-p", &port, "-d", "postgres", "-f", "-"];
        run_as_postgres(ctx, &config.bin("psql"), &args, &sql).await?;
        ensure!(
            query(ctx, config, &conninfo, "select 1").await?.is_some(),
            "repmgr still cannot log in to {} over the network; check pg_hba.conf and `members`",
            me.address
        );
    }

    let sql = format!("select type from repmgr.nodes where node_id = {} and active", me.id);
    if query(ctx, config, "repmgr", &sql).await?.as_deref() != Some("primary") {
        // --force replaces the record of a node that was a standby before.
        let register = ["-f", REPMGR_CONF, "primary", "register", "--force"];
        run_as_postgres(ctx, &config.bin("repmgr"), &register, "").await?;
    }
    Ok(())
}
