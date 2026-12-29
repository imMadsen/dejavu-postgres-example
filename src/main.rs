//! Sets up a highly available PostgreSQL cluster on three test hosts, with
//! the `dejavu-postgres` collection in `collection/`.
//!
//! `cargo run` opens the interactive view; `cargo run -- job
//! setup_postgres_cluster --step` steps through the job in it, and `--plain`
//! runs it without. See `--help`.

#![expect(missing_docs, reason = "an example binary, not a library")]

use std::path::PathBuf;

use anyhow::Result;
use dejavu::{Inventory, SshConfig};
use dejavu_cli::DejavuCli;
use dejavu_postgres::{ClusterMember, PostgresClusterConfig, PostgresSetting, setup_postgres_cluster};

/// A local test host on `port`, as started by `compose.yaml`.
fn test_host(port: u16) -> SshConfig {
    SshConfig {
        host: "127.0.0.1".into(),
        port,
        user: "root".into(),
        // Relative to the directory you run from: this project's directory.
        // The key is a committed test key; use your own for real hosts.
        private_key: PathBuf::from("test-host/test_key"),
        known_hosts: PathBuf::from(".dejavu/known_hosts"),
        // Trust the test host on first use; a changed key is still rejected.
        accept_new_host_key: true,
    }
}

dejavu::hosts! {
    // Every host is tagged `Tag::Global` as well, and then `Tag::Local` if it
    // is named `Localhost`, or `Tag::Remote` if not.
    pub enum Host: Tag {
        // The services of the same name in compose.yaml.
        DevelopmentDatabase1 => test_host(2222), [Tag::Development, Tag::Database],
        DevelopmentDatabase2 => test_host(2223), [Tag::Development, Tag::Database],
        DevelopmentDatabase3 => test_host(2224), [Tag::Development, Tag::Database],
    }
}

dejavu::tags! {
    // Implicit tags, declared before these: `Global` (every host), `Local`
    // (this machine) and `Remote` (every other host). Overrides of later tags
    // win over earlier ones.
    pub enum Tag {
        Development,
        Database,
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let inventory = Inventory::new(Host::all())
        // The development cluster, on the test hosts' network from
        // compose.yaml. A production cluster would get its own override, for
        // its own tag. The repmgr password is not set here, so it is asked
        // for: keep secrets out of your source code.
        .override_(Tag::Development, |c: &mut PostgresClusterConfig| {
            c.members = vec![
                ClusterMember::new(1, "db1", "10.89.10.11"),
                ClusterMember::new(2, "db2", "10.89.10.12"),
                ClusterMember::new(3, "db3", "10.89.10.13"),
            ];
            c.initial_primary = "db1".into();
            c.vip = "10.89.10.10".into();
            c.client_networks = vec!["10.89.10.0/24".into()];
            c.postgres_settings = vec![PostgresSetting::new("max_connections", "200")];
        })
        // A collection's job is added like your own, under any name.
        .job("setup_postgres_cluster", setup_postgres_cluster);

    DejavuCli::new(inventory).run().await
}
