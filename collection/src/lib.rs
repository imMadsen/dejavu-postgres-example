//! A dejavu collection that sets up a highly available PostgreSQL cluster:
//! streaming replication with repmgr, automatic failover with repmgrd, and a
//! virtual IP on the primary with keepalived.
//!
//! Its job is in [`jobs`]. Add it to your inventory under any name, and
//! describe the cluster in an override, such as for the tag its hosts share:
//!
//! ```ignore
//! use dejavu_postgres::{ClusterMember, PostgresClusterConfig, jobs};
//!
//! Inventory::new(Host::all())
//!     .tag(Database)
//!     .override_config(Database, |c: &mut PostgresClusterConfig| {
//!         c.members = vec![
//!             ClusterMember::new(1, "db1", "10.0.0.11"),
//!             ClusterMember::new(2, "db2", "10.0.0.12"),
//!         ];
//!         c.initial_primary = "db1".into();
//!         c.vip = "10.0.0.10".into();
//!     })
//!     .job("setup_postgres_cluster", jobs::setup_postgres_cluster)
//! ```
//!
//! Run it on every member at once, such as with `--limit database`: the hosts
//! wait for each other where one needs another.

#![expect(
    clippy::future_not_send,
    reason = "a run drives every host on one task, so nothing needs to be Send"
)]

pub mod jobs;

pub use jobs::setup_postgres_cluster::config::{ClusterMember, PostgresClusterConfig, PostgresSetting};
