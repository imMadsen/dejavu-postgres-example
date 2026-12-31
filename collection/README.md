# dejavu-postgres

A dejavu collection that sets up a highly available PostgreSQL cluster on
Debian: streaming replication with repmgr, automatic failover with repmgrd,
and a virtual IP on the primary with keepalived. The [example](../) uses it.

| What | Kind | What it does |
| --- | --- | --- |
| `jobs::setup_postgres_cluster` | Job | Installs and configures every member, then sets up the primary, the standbys, failover and the VIP |
| `PostgresClusterConfig` | Config | The members, the VIP, the PostgreSQL settings and the repmgr password, read by `setup_postgres_cluster` |
| `ClusterMember` | Type | One member: its repmgr id, name, address and failover priority |
| `PostgresSetting` | Type | One `postgresql.conf` setting |

## Use it

```rust
use dejavu_postgres::{ClusterMember, PostgresClusterConfig, jobs};

Inventory::new(Host::all())
    .tag(Database)
    .override_config(Database, |c: &mut PostgresClusterConfig| {
        c.members = vec![
            ClusterMember::new(1, "db1", "10.0.0.11"),
            ClusterMember::new(2, "db2", "10.0.0.12"),
        ];
        c.initial_primary = "db1".into();
        c.vip = "10.0.0.10".into();
        c.client_networks = vec!["10.0.0.0/24".into()];
    })
    .job("setup_postgres_cluster", jobs::setup_postgres_cluster)
```

Run the job on every member at once, as the hosts wait for each other. Each
host plays the member whose address it has.

`members`, `initial_primary` and `vip` have no defaults. Every other field
does; see the docs of `PostgresClusterConfig`. On the command line,
members are written `id/name/address[/priority]` and settings `name=value`,
each list separated by commas:

```sh
cargo run -- job setup_postgres_cluster -e PostgresClusterConfig.postgres_settings=max_connections=200
```

## Questions it asks

| Field | Asked when |
| --- | --- |
| `repmgr_password` | On every run, once for all hosts. A `Secret`, so it is masked in the run's log. Don't set it in your inventory, which puts it in your source code |
| `restart_postgres` | When the settings changed on a node that already serves the cluster |

## What it needs

- Debian 13 hosts with systemd, reached as root. The packages come from
  Debian, so `postgres_version` must be one Debian ships.
- The members on one network, where they reach each other on `port` and over
  VRRP. The VIP is a free address on that network.
- On containers, the `NET_ADMIN` and `NET_RAW` capabilities, for keepalived.

## Safe to run again

The job looks before it changes anything, and follows whichever node is
primary now, also after a failover. It never deletes data. A node is cloned
from the primary only if it holds nothing but Debian's empty databases. A
former primary is never started again by the job. Bring it back with
`repmgr node rejoin`, then run the job again.

The templates in [templates/](templates/) are built into the program. Change
the config to change what they hold.
