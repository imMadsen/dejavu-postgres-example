//! Task: find out which member of the cluster this host is.

use anyhow::{Context as _, Result};
use dejavu::JobContext;
use dejavu_std::check;

use crate::jobs::setup_postgres_cluster::config::{ClusterMember, PostgresClusterConfig};

/// The member whose address this host has. Matching by address, rather than
/// by host name, also proves the address in the config is right.
///
/// # Errors
///
/// If no member has one of this host's addresses.
pub async fn identify_node(
    ctx: &mut JobContext<'_>,
    config: &PostgresClusterConfig,
) -> Result<ClusterMember> {
    let output = check(ctx, "hostname", &["-I"]).await?;
    let addresses: Vec<&str> = output.stdout.split_whitespace().collect();
    config
        .members
        .iter()
        .find(|member| addresses.contains(&member.address.as_str()))
        .cloned()
        .with_context(|| {
            format!(
                "{} is no member of the cluster: none of its addresses ({}) is in `members`",
                ctx.host_name(),
                addresses.join(", ")
            )
        })
}
