//! What the cluster looks like: its members, the VIP and the PostgreSQL
//! settings. Set it with overrides in your inventory.

use std::collections::HashSet;
use std::fmt::{self, Debug, Formatter};
use std::net::IpAddr;

use anyhow::{Context as _, Result, bail, ensure};
use dejavu::FromArg;

/// One node of the cluster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClusterMember {
    /// The repmgr node id: a whole number above 0, unique in the cluster.
    pub id: u32,
    /// The repmgr node name, such as `db1`: letters, digits, `-`, `_` and `.`.
    pub name: String,
    /// The address the other nodes reach this one on. A host plays the
    /// member whose address it has.
    pub address: String,
    /// Which standby repmgrd promotes first when the primary fails: the
    /// highest. `0` never becomes primary.
    pub priority: u32,
}

impl ClusterMember {
    /// A member with the default priority of 100.
    #[must_use]
    pub fn new(id: u32, name: &str, address: &str) -> Self {
        Self {
            id,
            name: name.to_owned(),
            address: address.to_owned(),
            priority: 100,
        }
    }
}

/// `id/name/address`, or `id/name/address/priority`, such as
/// `1/db1/10.0.0.11`. On the command line, separate members with commas:
/// `-e PostgresClusterConfig.members=1/db1/10.0.0.11,2/db2/10.0.0.12`.
impl FromArg for ClusterMember {
    fn from_arg(text: &str) -> Result<Self> {
        let mut parts = text.split('/');
        let (Some(id), Some(name), Some(address), priority, None) =
            (parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
        else {
            bail!("{text:?} is not a member; write id/name/address or id/name/address/priority");
        };
        let mut member = Self::new(u32::from_arg(id)?, name, address);
        if let Some(priority) = priority {
            member.priority = u32::from_arg(priority).context("reading the member's priority")?;
        }
        Ok(member)
    }
}

/// One `postgresql.conf` setting, such as `max_connections = 200`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostgresSetting {
    /// The setting's name, such as `max_connections`.
    pub name: String,
    /// Its value, unquoted: the job quotes it.
    pub value: String,
}

impl PostgresSetting {
    /// The setting `name` with `value`.
    #[must_use]
    pub fn new(name: &str, value: &str) -> Self {
        Self {
            name: name.to_owned(),
            value: value.to_owned(),
        }
    }
}

/// `name=value`, such as `max_connections=200`. On the command line, separate
/// settings with commas, so a value cannot hold one there.
impl FromArg for PostgresSetting {
    fn from_arg(text: &str) -> Result<Self> {
        let Some((name, value)) = text.split_once('=') else {
            bail!("{text:?} is not a setting; write name=value");
        };
        Ok(Self::new(name.trim(), value.trim()))
    }
}

dejavu::config! {
    /// The config of [`setup_postgres_cluster`](crate::setup_postgres_cluster).
    /// `members`, `initial_primary` and `vip` have no useful default, so every
    /// cluster overrides them, such as for the tag its hosts share.
    pub struct PostgresClusterConfig {
        /// Every node of the cluster, also those a run leaves out.
        pub members: Vec<ClusterMember>,
        /// The name of the member that becomes primary when the cluster is
        /// first set up. Once it exists, the job follows whichever node is
        /// primary.
        pub initial_primary: String,

        /// The PostgreSQL major version, as Debian packages it.
        pub postgres_version: u32,
        /// The Debian cluster name, as in `pg_lsclusters`.
        pub cluster: String,
        /// The port PostgreSQL listens on.
        pub port: u16,
        /// Networks that may connect to every database with a password, such
        /// as `10.0.0.0/24`.
        pub client_networks: Vec<String>,
        /// Extra `postgresql.conf` settings. A change restarts PostgreSQL,
        /// once `restart_postgres` agrees.
        pub postgres_settings: Vec<PostgresSetting>,

        /// The virtual IP that always points at the primary.
        pub vip: String,
        /// The prefix length of the VIP, such as `24`.
        pub vip_prefix: u8,
        /// The network interface the VIP is added to.
        pub vip_interface: String,
        /// The VRRP router id, 1 to 255: unique among the keepalived clusters
        /// that share a network.
        pub virtual_router_id: u8,

        /// How many times repmgrd retries a lost primary before failing over.
        pub reconnect_attempts: u32,
        /// Seconds between those retries. Failover starts after about
        /// `reconnect_attempts * reconnect_interval` seconds.
        pub reconnect_interval: u32,

        /// The password of the repmgr user, which the nodes log in with.
        /// Asked for once per run where no override sets it, and never written
        /// to the run's log. Do not set it in the inventory: that puts it in
        /// your source code.
        pub repmgr_password: Option<String>,
        /// Whether a node that already serves the cluster may restart
        /// PostgreSQL when its settings changed. Asked for when it is needed
        /// and no override sets it.
        pub restart_postgres: Option<bool>,
    }
}

impl Default for PostgresClusterConfig {
    fn default() -> Self {
        Self {
            members: Vec::new(),
            initial_primary: String::new(),
            postgres_version: 17,
            cluster: "main".into(),
            port: 5432,
            client_networks: Vec::new(),
            postgres_settings: Vec::new(),
            vip: String::new(),
            vip_prefix: 24,
            vip_interface: "eth0".into(),
            virtual_router_id: 51,
            reconnect_attempts: 6,
            reconnect_interval: 5,
            repmgr_password: None,
            restart_postgres: None,
        }
    }
}

/// As `show-config` prints it: every field, but the password hidden.
impl Debug for PostgresClusterConfig {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("PostgresClusterConfig")
            .field("members", &self.members)
            .field("initial_primary", &self.initial_primary)
            .field("postgres_version", &self.postgres_version)
            .field("cluster", &self.cluster)
            .field("port", &self.port)
            .field("client_networks", &self.client_networks)
            .field("postgres_settings", &self.postgres_settings)
            .field("vip", &self.vip)
            .field("vip_prefix", &self.vip_prefix)
            .field("vip_interface", &self.vip_interface)
            .field("virtual_router_id", &self.virtual_router_id)
            .field("reconnect_attempts", &self.reconnect_attempts)
            .field("reconnect_interval", &self.reconnect_interval)
            .field("repmgr_password", &self.repmgr_password.as_ref().map(|_| "********"))
            .field("restart_postgres", &self.restart_postgres)
            .finish()
    }
}

/// Whether `text` is a plain name: letters, digits, `-`, `_` and `.`, which
/// every config file here takes without quoting.
fn is_plain(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl PostgresClusterConfig {
    /// Checks the config before anything touches a host, so a mistake fails
    /// the run with a clear message instead of a broken config file.
    ///
    /// # Errors
    ///
    /// If a value is missing, malformed or not unique.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.members.len() >= 2,
            "a cluster needs at least two members; override `members` of PostgresClusterConfig in your inventory"
        );
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        let mut addresses = HashSet::new();
        for member in &self.members {
            ensure!(member.id > 0, "member {:?} has id 0; repmgr ids start at 1", member.name);
            ensure!(is_plain(&member.name), "member name {:?} may only hold letters, digits, - _ and .", member.name);
            ensure!(
                member.address.parse::<IpAddr>().is_ok(),
                "member {:?} has address {:?}, which is not an IP address",
                member.name,
                member.address
            );
            ensure!(ids.insert(member.id), "two members have id {}", member.id);
            ensure!(names.insert(&member.name), "two members are named {:?}", member.name);
            ensure!(addresses.insert(&member.address), "two members have address {}", member.address);
        }
        ensure!(
            names.contains(&self.initial_primary),
            "initial_primary {:?} is not the name of a member",
            self.initial_primary
        );
        ensure!(
            self.vip.parse::<IpAddr>().is_ok(),
            "vip {:?} is not an IP address; override it in your inventory",
            self.vip
        );
        ensure!(!addresses.contains(&self.vip), "the vip {} is also a member's address", self.vip);
        ensure!(self.vip_prefix <= 128, "vip_prefix {} is too long", self.vip_prefix);
        ensure!(is_plain(&self.vip_interface), "vip_interface {:?} is not an interface name", self.vip_interface);
        ensure!(self.virtual_router_id > 0, "virtual_router_id must be 1 to 255");
        ensure!(is_plain(&self.cluster), "cluster {:?} is not a Debian cluster name", self.cluster);
        for network in &self.client_networks {
            let Some((address, prefix)) = network.split_once('/') else {
                bail!("client network {network:?} is not in the form address/prefix");
            };
            ensure!(
                address.parse::<IpAddr>().is_ok() && prefix.parse::<u8>().is_ok(),
                "client network {network:?} is not in the form address/prefix"
            );
        }
        for setting in &self.postgres_settings {
            let name = &setting.name;
            let valid = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.'));
            ensure!(valid, "postgres setting {name:?} is not a setting name");
        }
        Ok(())
    }

    /// The member called `name`.
    #[must_use]
    pub fn member(&self, name: &str) -> Option<&ClusterMember> {
        self.members.iter().find(|member| member.name == name)
    }

    /// The members other than `me`.
    pub fn peers<'config>(&'config self, me: &ClusterMember) -> impl Iterator<Item = &'config ClusterMember> {
        let id = me.id;
        self.members.iter().filter(move |member| member.id != id)
    }

    /// Where PostgreSQL keeps its data, such as `/var/lib/postgresql/17/main`.
    #[must_use]
    pub fn data_dir(&self) -> String {
        format!("/var/lib/postgresql/{}/{}", self.postgres_version, self.cluster)
    }

    /// Where Debian keeps the cluster's config, such as `/etc/postgresql/17/main`.
    #[must_use]
    pub fn config_dir(&self) -> String {
        format!("/etc/postgresql/{}/{}", self.postgres_version, self.cluster)
    }

    /// The full path of a PostgreSQL or repmgr program, such as `psql`.
    #[must_use]
    pub fn bin(&self, program: &str) -> String {
        format!("/usr/lib/postgresql/{}/bin/{program}", self.postgres_version)
    }

    /// The systemd unit of the cluster, such as `postgresql@17-main`.
    #[must_use]
    pub fn service(&self) -> String {
        format!("postgresql@{}-{}", self.postgres_version, self.cluster)
    }

    /// A libpq connection string to the repmgr database on `address`, which
    /// authenticates with the password in the postgres user's `.pgpass`.
    #[must_use]
    pub fn repmgr_conninfo(&self, address: &str) -> String {
        format!("host={address} port={} user=repmgr dbname=repmgr connect_timeout=3", self.port)
    }
}

#[cfg(test)]
mod tests {
    use dejavu::Config as _;

    use super::*;

    fn valid() -> PostgresClusterConfig {
        PostgresClusterConfig {
            members: vec![ClusterMember::new(1, "db1", "10.0.0.11"), ClusterMember::new(2, "db2", "10.0.0.12")],
            initial_primary: "db1".into(),
            vip: "10.0.0.10".into(),
            client_networks: vec!["10.0.0.0/24".into()],
            postgres_settings: vec![PostgresSetting::new("max_connections", "200")],
            ..PostgresClusterConfig::default()
        }
    }

    #[test]
    fn accepts_a_valid_config() {
        valid().validate().unwrap();
    }

    #[test]
    fn rejects_mistakes() {
        let mut config = valid();
        config.initial_primary = "db9".into();
        config.validate().unwrap_err();

        let mut config = valid();
        config.vip = "10.0.0.11".into();
        config.validate().unwrap_err();

        let mut config = valid();
        config.members.push(ClusterMember::new(1, "db3", "10.0.0.13"));
        config.validate().unwrap_err();

        let mut config = valid();
        config.client_networks = vec!["10.0.0.0".into()];
        config.validate().unwrap_err();

        let mut config = valid();
        config.postgres_settings = vec![PostgresSetting::new("max connections", "1")];
        config.validate().unwrap_err();
    }

    #[test]
    fn hides_the_password() {
        let config = PostgresClusterConfig {
            repmgr_password: Some("hunter2".into()),
            ..valid()
        };
        let shown = format!("{config:?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("********"), "{shown}");
    }

    #[test]
    fn reads_members_and_settings_from_the_command_line() {
        let apply = PostgresClusterConfig::parse_override("members", "1/db1/10.0.0.11, 2/db2/10.0.0.12/50").unwrap();
        let mut config = PostgresClusterConfig::default();
        apply(&mut config);
        assert_eq!(config.members.len(), 2, "two members");
        assert_eq!(config.members[1].priority, 50, "the priority is read");

        let apply = PostgresClusterConfig::parse_override("postgres_settings", "max_connections=200").unwrap();
        apply(&mut config);
        assert_eq!(config.postgres_settings, [PostgresSetting::new("max_connections", "200")], "name=value");

        ClusterMember::from_arg("db1/10.0.0.11").unwrap_err();
        ClusterMember::from_arg("1/db1/10.0.0.11/50/extra").unwrap_err();
        PostgresSetting::from_arg("max_connections").unwrap_err();
    }
}
