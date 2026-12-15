# Waka

A direct libalpm front-end for Arch Linux, inspired by nala.

![waka upgrade](screenshots/upgrade.png)

## Installation

### Arch package

Includes bash, zsh, and fish shell completions and the `waka.1` man page:

```bash
git clone https://github.com/Shisones/Waka
cd Waka
makepkg -si
```

### From source

Requires Rust and libalpm (`pacman`).

```bash
git clone https://github.com/Shisones/Waka
cd Waka
WAKA_GEN_DIR=target/assets cargo build --release --locked
sudo install -Dm755 target/release/waka /usr/local/bin/waka
```

To install shell completions and the man page manually:

```bash
sudo install -Dm644 target/assets/waka.bash /usr/share/bash-completion/completions/waka
sudo install -Dm644 target/assets/_waka /usr/share/zsh/site-functions/_waka
sudo install -Dm644 target/assets/waka.fish /usr/share/fish/vendor_completions.d/waka.fish
sudo install -Dm644 target/assets/waka.1 /usr/share/man/man1/waka.1
```

## Features

### Database sync and upgrades

`waka update` and `waka upgrade` talk directly to libalpm, syncing every configured repository with right-aligned progress bars and displaying a 5-column upgrade table before committing changes. Waka honors `CheckSpace`, runs `/usr/share/libalpm/hooks/` and `/etc/pacman.d/hooks/` (or configured `HookDir` entries), and supports forced refreshes (`-f`), per-run ignores (`--ignore`), and post-upgrade orphan removal (`--autoremove`).

![waka update](screenshots/update.png)

### Package installation and removal

`waka install` handles official packages, groups, `repo/pkg` targets, virtual providers (prompting when several providers match), and staged local `.pkg.tar.*` archives, along with `--needed` and `--asdeps`. Reinstalling or upgrading an already-installed package shows its current version and real size delta. `waka remove` removes targets, reverse dependencies, unused dependencies, and configuration files (`-Rcns`) while enforcing `HoldPkg`. `waka autoremove` leaves packages referenced as optional dependencies intact.

![waka install](screenshots/install.png)

### Parallel mirror ranking

`waka fetch` queries Arch's official mirror status feed, auto-detects your local country offline from `/etc/localtime` and `zone1970.tab` (falling back to nearby countries and Worldwide CDNs, or all regions with `--global`), benchmarks real `core.db` download speed and latency in parallel, and writes `/etc/pacman.d/mirrorlist` atomically after backing up the existing file to `.bak`. Pass `--dry-run` to benchmark without root, `-c <cc>` to filter countries explicitly, or `--auto` to write the fastest mirrors non-interactively.

![waka fetch](screenshots/fetch.png)

### Search and package inspection

`waka search` matches all terms across package names and descriptions, with `-n` for name-only matches and `-i` to limit results to installed packages. `waka info` formats package metadata in framed cards and accepts both `pkg` and `repo/pkg`.

![waka search](screenshots/search.png)

![waka info](screenshots/info.png)

### Transaction history, rollback, and file queries

Waka records transactions atomically to `/var/lib/waka/history.json` and falls back to `/var/log/pacman.log` when no journal exists yet. Inspect a transaction with `waka history info <id>`, reverse it with `waka history undo <id>`, or replay it with `waka history redo <id>`. Local query commands cover file ownership (`waka owns`, including binaries on `PATH`), package file lists (`waka files`), orphan and foreign filtering (`waka list -o` / `-f`), and install-reason updates (`waka mark`).

![waka owns, list, and history](screenshots/queries.png)

## Commands

| Command | Description | pacman | Flags |
|---|---|---|---|
| update | Sync databases | -Sy | -f |
| upgrade | Refresh and upgrade all packages | -Syu | --autoremove, -f, --ignore <pkg>, -y |
| install <pkg> | Install packages, groups, providers, or local .pkg.tar.* files | -S | --needed, --asdeps, -y |
| remove <pkg> | Remove packages, groups, reverse deps, unused deps, and configs | -Rcns | -y |
| autoremove | Remove orphaned packages | -Qdtq / -Rcs | -y |
| clean | Clear the package cache | -Sc | --all, -y |
| history | View, inspect, undo, redo, or clear transaction history | | -i <id>, info, undo, redo, clear |
| info <pkg> | Show package details (`pkg` or `repo/pkg`) | -Qi/-Si | |
| search <term> | Search package names and descriptions | -Ss | -n, -i |
| list | List packages | -Qe/-Q/-Qu/-Qdt/-Qm | -i, -u, -o, -f |
| owns <path> | Find which package owns a file or command on PATH | -Qo | |
| files <pkg> | List files owned by installed packages | -Ql | |
| mark <pkg> | Change install reason of installed packages | -D | --asexplicit, --asdeps |
| fetch | Benchmark and write the fastest Arch mirrors | | -c <cc>, -n <count>, --http, --global, --auto, --dry-run |
| meow | I beg, pls meow | | |

<details>
<summary>CLI help output</summary>

![waka help](screenshots/help.png)

</details>

## Configuration

Waka reads `/etc/pacman.conf` directly.

`[options]`:

- `RootDir`, `DBPath`, `LogFile`, `GPGDir`, `HookDir`, `CacheDir`
- `SigLevel`, `LocalFileSigLevel`, `RemoteFileSigLevel`
- `Architecture`, `Include`
- `CheckSpace`, `DisableDownloadTimeout`
- `ParallelDownloads`, `DownloadUser`, `DisableSandbox`
- `HoldPkg`, `IgnorePkg`, `IgnoreGroup`
- `NoUpgrade`, `NoExtract`

`[repo]`:

- `Server`, `SigLevel`, `Usage`, `Include`

Waka config (first match wins):

1. `$XDG_CONFIG_HOME/waka/waka.conf`
2. `$HOME/.config/waka/waka.conf`
3. `$HOME/.waka.conf`
4. `/etc/waka/waka.conf`
5. `/usr/etc/waka/waka.conf`

```toml
[waka]
assume_yes = false
auto_remove = false
fetch_country = ["US", "DE"]
fetch_count = 5
fetch_https_only = true
```

## License

GPL-3.0-only.
