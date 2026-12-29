//! A dejavu collection that sets up a highly available PostgreSQL cluster:
//! streaming replication with repmgr, automatic failover with repmgrd, and a
//! virtual IP on the primary with keepalived.
//!
//! Add its job to your inventory under any name, and describe the cluster in
//! an override, such as for the tag its hosts share:
//!
//! ```ignore
//! use dejavu_postgres::{ClusterMember, PostgresClusterConfig, setup_postgres_cluster};
//!
//! Inventory::new(Host::all())
//!     .override_(Tag::Database, |c: &mut PostgresClusterConfig| {
//!         c.members = vec![
//!             ClusterMember::new(1, "db1", "10.0.0.11"),
//!             ClusterMember::new(2, "db2", "10.0.0.12"),
//!         ];
//!         c.initial_primary = "db1".into();
//!         c.vip = "10.0.0.10".into();
//!     })
//!     .job("setup_postgres_cluster", setup_postgres_cluster)
//! ```
//!
//! Run it on every member at once, such as with `--limit database`: the hosts
//! wait for each other where one needs another.

#![expect(
    clippy::future_not_send,
    reason = "a run drives every host on one task, so nothing needs to be Send"
)]

mod config;
mod keepalived;
mod node;
mod packages;
mod postgres;
mod primary;
mod repmgr;
mod secret;
mod setup_postgres_cluster;
mod shell;
mod standby;
mod verify;

pub use config::{ClusterMember, PostgresClusterConfig, PostgresSetting};
pub use setup_postgres_cluster::setup_postgres_cluster;
