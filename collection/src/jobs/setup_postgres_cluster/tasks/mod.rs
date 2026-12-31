//! The stages of the job, which [`setup_postgres_cluster`](super::setup_postgres_cluster())
//! runs in order.

pub mod keepalived;
pub mod node;
pub mod packages;
pub mod postgres;
pub mod primary;
pub mod repmgr;
pub mod standby;
pub mod verify;
