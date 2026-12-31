//! The jobs of this collection: what you add to your inventory with `.job(...)`.
//!
//! Only jobs are exported here, so this lists every one there is. Their
//! configs are exported by the crate itself.

pub(crate) mod setup_postgres_cluster;

pub use setup_postgres_cluster::setup_postgres_cluster;
