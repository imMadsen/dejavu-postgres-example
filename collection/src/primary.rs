//! Subjobs: find the primary, and set it up.

use anyhow::{Result, bail, ensure};
use dejavu::{JobContext, quote};
use dejavu_std::{command, debug};

use crate::config::{ClusterMember, PostgresClusterConfig};
use crate::repmgr::REPMGR_CONF;
use crate::secret::secret_input;
use crate::shell::{as_postgres, look, query, run};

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
pub async fn find_primary<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    config: &PostgresClusterConfig,
) -> Result<ClusterMember> {
    // One read-only command that asks all, printing `name answer` lines.
    let psql = quote(&config.bin("psql"));
    let sql = quote("select pg_is_in_recovery()");
    let asks: Vec<String> = config
        .members
        .iter()
        .map(|member| {
            let conninfo = quote(&config.repmgr_conninfo(&member.address));
            let ask = as_postgres(&format!("{psql} -X -A -t -q {conninfo} -c {sql}"));
            format!("echo {} $({ask} 2>/dev/null || echo unreachable)", quote(&member.name))
        })
        .collect();
    let output = command(ctx, &asks.join("; "), look()).await?;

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
pub async fn setup_primary<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    config: &PostgresClusterConfig,
    me: &ClusterMember,
    repmgr_password: &str,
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
        run(ctx, &as_postgres(&format!("{} --superuser --replication repmgr", quote(&config.bin("createuser"))))).await?;
    }
    let database = query(ctx, config, "postgres", "select 1 from pg_database where datname = 'repmgr'").await?;
    if database.as_deref() != Some("1") {
        run(ctx, &as_postgres(&format!("{} --owner=repmgr repmgr", quote(&config.bin("createdb"))))).await?;
    }

    // Logging in over the network with `.pgpass` proves the password, and
    // pg_hba.conf, are right; only if it fails is the password set.
    let conninfo = config.repmgr_conninfo(&me.address);
    if query(ctx, config, &conninfo, "select 1").await?.is_none() {
        let sql = format!("alter role repmgr with password '{}';\n", repmgr_password.replace('\'', "''"));
        let cmd = as_postgres(&format!("{} -X -q -v ON_ERROR_STOP=1 -p {} -d postgres -f -", quote(&config.bin("psql")), config.port));
        secret_input(ctx, "set the password of repmgr", &cmd, sql, repmgr_password).await?;
        ensure!(
            query(ctx, config, &conninfo, "select 1").await?.is_some(),
            "repmgr still cannot log in to {} over the network; check pg_hba.conf and `members`",
            me.address
        );
    }

    let sql = format!("select type from repmgr.nodes where node_id = {} and active", me.id);
    if query(ctx, config, "repmgr", &sql).await?.as_deref() != Some("primary") {
        // --force replaces the record of a node that was a standby before.
        let register = format!("{} -f {REPMGR_CONF} primary register --force", quote(&config.bin("repmgr")));
        run(ctx, &as_postgres(&register)).await?;
    }
    Ok(())
}
