# Waka

A libalpm front-end for Arch Linux, inspired by nala.

## Screenshots

### Update
![waka update](screenshots/update.png)

### Upgrade
![waka upgrade](screenshots/upgrade.png)

### Install
![waka install](screenshots/install.png)

### Search
![waka search](screenshots/search.png)

### Package info
![waka info](screenshots/info.png)

### Mirror ranking (`waka fetch`)
![waka fetch](screenshots/fetch.png)

### Queries & history
![waka owns, list, and history](screenshots/queries.png)

### Help menu
![waka help](screenshots/help.png)

## Installation

```
git clone https://github.com/Shisones/Waka
cd Waka
WAKA_GEN_DIR=target/assets cargo build --release
sudo install -Dm755 target/release/waka /usr/local/bin/waka
```

Or build the Arch package (includes bash/zsh/fish completions and the `waka.1` man page):

```
makepkg -si
```

Requires Rust and libalpm.

## Commands

| Command | Description | pacman | Flags |
|---|---|---|---|
| update | Sync databases | -Sy | -f |
| upgrade | Refresh and upgrade all packages | -Syu | --autoremove, -f, --ignore <pkg>, -y |
| install <pkg> | Install packages, groups, providers, or local .pkg.tar.* files | -S | --needed, --asdeps, -y |
| remove <pkg> | Remove packages, groups, reverse deps, unused deps, and configs | -Rcns | -y |
| autoremove | Remove orphaned packages | -Qdtq / -Rs | -y |
| clean | Clear the package cache | -Sc | --all, -y |
| history | View, inspect, undo, redo, or clear transaction history | | -i <id>, info, undo, redo, clear |
| info <pkg> | Show package details (`pkg` or `repo/pkg`) | -Qi/-Si | |
| search <term> | Search package names and descriptions | -Ss | -n, -i |
| list | List packages | -Qe/-Q/-Qu/-Qdt/-Qm | -i, -u, -o, -f |
| owns <path> | Find which package owns a file or command on PATH | -Qo | |
| files <pkg> | List files owned by installed packages | -Ql | |
| mark <pkg> | Change install reason of installed packages | -D | --asexplicit, --asdeps |
| fetch | Benchmark and write the fastest Arch mirrors | | -c <cc>, -n <count>, --http, --auto, --dry-run |
| meow | I beg, pls meow | | |

## Configuration

Waka reads `/etc/pacman.conf` directly.

`[options]`:

- RootDir, DBPath, LogFile, GPGDir, HookDir, CacheDir
- SigLevel, LocalFileSigLevel, RemoteFileSigLevel
- Architecture, Include
- CheckSpace, DisableDownloadTimeout
- ParallelDownloads, DownloadUser, DisableSandbox
- HoldPkg, IgnorePkg, IgnoreGroup
- NoUpgrade, NoExtract

`[repo]`:

- Server, SigLevel, Usage, Include

Waka config, first match wins:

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
