//! Subjob: find out which member of the cluster this host is.

use anyhow::{Context as _, Result};
use dejavu::JobContext;
use dejavu_std::{CommandOpts, command};

use crate::config::{ClusterMember, PostgresClusterConfig};

/// The member whose address this host has. Matching by address, rather than
/// by host name, also proves the address in the config is right.
///
/// # Errors
///
/// If no member has one of this host's addresses.
pub async fn identify_node<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    config: &PostgresClusterConfig,
) -> Result<ClusterMember> {
    let read_only = CommandOpts {
        read_only: true,
        ..CommandOpts::default()
    };
    let output = command(ctx, "hostname -I", read_only).await?;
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
