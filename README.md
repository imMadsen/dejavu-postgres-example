# PostgreSQL cluster example

A dejavu project that sets up a highly available PostgreSQL cluster on three
test hosts:

- **repmgr** runs streaming replication: one primary and two standbys.
- **repmgrd** watches the primary and promotes a standby when it is lost.
- **keepalived** keeps a virtual IP (the VIP) on whichever node is primary,
  so clients always connect to the same address.

The job lives in a collection, [`dejavu-postgres`](collection/), so you can
add it to your own project. It uses
[dejavu-apt](https://github.com/imMadsen/dejavu/tree/main/packages/dejavu-apt)
for packages and
[dejavu-systemd](https://github.com/imMadsen/dejavu/tree/main/packages/dejavu-systemd)
for services.

New to dejavu? Start with the
[main example](https://github.com/imMadsen/dejavu/tree/main/example) and its
README, which explain hosts, tags, configs and jobs.

## Run it

You need Rust 1.89 or newer, and Podman.

**1. Start three test hosts**

```sh
podman compose up -d --build
```

These are Debian containers on one network, `10.89.10.0/24`, at
`10.89.10.11` to `.13`. They listen for SSH on ports 2222 to 2224 and trust a
test key that is committed in [test-host/](test-host/). `10.89.10.10` is left
free for the VIP.

**2. Set up the cluster**

```sh
cargo run -- job setup_postgres_cluster
```

The job asks for the repmgr password once, for every host. To answer it in
advance, such as in CI, run:

```sh
cargo run -- job setup_postgres_cluster --plain -e PostgresClusterConfig.repmgr_password=secret
```

The password is a `Secret`: it is not shown while you type it, and the run's
log in `.dejavu/runs/` shows `********` in its place. A value you give with
`-e` stays in your shell's history, though.

**3. Run it again**

The second run reports no changes. Change a setting in
[main.rs](src/main.rs), such as `max_connections`, and run it with `--step`
to see each diff before it is applied. A node that already serves the cluster
asks before it restarts PostgreSQL. `-e PostgresClusterConfig.restart_postgres=yes`
answers that question in advance.

**4. Try a failover**

```sh
podman compose stop development-database1
podman compose exec development-database2 \
  runuser -u postgres -- repmgr -f /etc/repmgr.conf cluster show
```

After about 30 seconds a standby is primary, and the VIP has moved to it.
Run the job again: it follows the new primary. The old primary is not
brought back automatically, because it must not come back as a second
primary. Rejoin it with `repmgr node rejoin`, then run the job again.

## Commands

| Command | What it does |
| --- | --- |
| `cargo run` | Opens the interactive view |
| `cargo run -- show-config setup_postgres_cluster` | Shows the config each host gets |
| `cargo run -- job setup_postgres_cluster --step` | Shows each change and waits for your approval |
| `cargo run -- job setup_postgres_cluster --plain` | Prints the run as text, for scripts and CI |

## Layout

| Path | What it is |
| --- | --- |
| [src/main.rs](src/main.rs) | The hosts, their tags, and the cluster's config |
| [collection/](collection/) | `dejavu-postgres`: the job, its config and its templates |
| [compose.yaml](compose.yaml) | The three test hosts and their network |
| [test-host/](test-host/) | The test hosts' image and SSH key |

## Use it for your own hosts

Copy this project. Replace the hosts in `main.rs` with your own and point
`private_key` at your own key: the test key is public. Then describe your
cluster in an override for the tag its hosts share. Every host must be a
member, and the job finds which one by its IP address.

To use the collection in a project of your own instead, add it as a
dependency. Its [README](collection/README.md) lists what it has.
