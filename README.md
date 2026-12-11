# SSHM (Rust)

[![Rust](https://img.shields.io/badge/Rust-2021-orange?style=for-the-badge&logo=rust)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue?style=for-the-badge)](LICENSE)
[![Updater: Velopack](https://img.shields.io/badge/Updater-Velopack-00ADD8?style=for-the-badge)](https://velopack.io/)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey?style=for-the-badge)](#installation)

> **A modern, interactive SSH Manager for your terminal — 1:1 Rust port of [Gu1llaum-3/sshm](https://github.com/Gu1llaum-3/sshm), featuring a fully rounded-corner TUI (`╭╮╰╯`), full CLI parity, comprehensive tests, and [Velopack](https://velopack.io/) auto-updates.**

---

## Features

### Interactive TUI (100% Rounded Borders)
- **Rounded-Corner Rendering** — Every panel, search box, host table, form, notification banner, and modal dialog renders with clean rounded borders (`BorderType::Rounded`: `╭ ╮ ╰ ╯`) instead of sharp corners.
- **Built-in Pure-Rust SSH + SFTP TUI Client (Default)** — Powered by `russh` + `russh-sftp` + `vt100` (merged from `sshftp-tui`): interactive `xterm-256color` PTY terminal, dual-pane Midnight Commander-style SFTP file manager (on-demand via `F3`), and live logs tab (`Ctrl+T` cycles tabs, `F10` exits back to `sshm`). Can be toggled anytime with `t` in the host table, `--system-ssh` / `--builtin-tui` CLI flags, or `use_builtin_tui` in `config.json`.
- **Quick Connect** — Connect to any host directly from search or the host table with `Enter`.
- **Smart Multi-Word Search** — Focused by default on startup; filters across host name, hostname/IP, user, and tags with space-separated intersection matching.
- **Full Host CRUD** — Add (`a`), Edit (`e`, including multi-host blocks with `Ctrl+A`/`Ctrl+D`), Move between included configs (`m`), Delete with confirmation (`d`), and View Details (`i`).
- **Port Forwarding** — Guided setup for Local (`-L`), Remote (`-R`), and Dynamic SOCKS (`-D`) forwarding with per-host history pre-fill (`f`).
- **Tag Organization & `hidden` Tag** — Organize hosts using `# Tags: prod, web`; tag sensitive hosts with `hidden` to exclude them from the TUI and `sshm search` while keeping them directly connectable (`H` toggles visibility).
- **Async Connectivity Status** — Background TCP + SSH banner (and `ProxyJump`/`ProxyCommand` via `ssh`) reachability checks with live indicators (`🟢` Online, `🟡` Connecting, `🔴` Offline, `⚫` Unknown).
- **Connection History & Sorting** — Tracks connection timestamps and counts; sort alphabetically (`n`) or by last login (`r` / `s`).
- **Velopack Auto-Update Integration** — Asynchronous update check at startup with a subtle rounded banner and in-TUI update modal (`U`).

### Full OpenSSH Compatibility
- **OpenSSH-Accurate Tokenizer** — Handles quoted values with spaces, escaped spaces, Windows paths (`C:\Users\me\id`), `Key=Value` syntax, trailing comments, and verbatim directives (`ProxyCommand`, `RemoteCommand`, `LocalCommand`, `KnownHostsCommand`).
- **`Include` Directives** — Supports glob patterns, quoted paths with spaces, relative and `~` paths, circular-include protection, and automatic skipping of non-SSH files.
- **`Match` Blocks & Negated Patterns** — Preserves `Match` blocks and `!pattern` negations intact across edits, deletes, and moves.
- **Multiple `IdentityFile` Support** — Preserves additional `IdentityFile` directives in file order on save.
- **Automatic Backups** — Creates a backup before every modification under `~/.config/sshm/backups/` (Unix/macOS) or `%APPDATA%\sshm\backups\` (Windows).

---

## Installation

### Build from Source

Requires Rust (`cargo` / `rustc`, edition 2021).

```bash
git clone https://github.com/emako/sshm.git
cd sshm
cargo build --release
```

The compiled binary will be at `target/release/sshm` (or `target\release\sshm.exe` on Windows).

### Packaging with Velopack

To distribute `sshm` with Velopack installers, delta packages, and automatic updates:

```bash
# Install the Velopack CLI tool
dotnet tool update -g vpk

# Build release binary
cargo build --release

# Pack a Velopack release (Windows example)
vpk pack -u sshm -v 1.12.0 -p target/release -e sshm.exe
```

Publish the generated release assets (`releases.<channel>.json`, `*.nupkg`, setup executable) to GitHub Releases or any static HTTP server, and installed clients will automatically check for and apply updates via Velopack.

---

## Usage

### Interactive TUI Mode

Launch without arguments to open the interactive TUI:

```bash
sshm
```

#### Search Bar (unfocused by default; press `S` / `Tab` / `/` to focus)
| Key | Action |
|---|---|
| Type text | Filter hosts by name, hostname, user, or tags (multi-word intersection) |
| `↑` / `↓` or `Ctrl+P` / `Ctrl+N` | Move host selection without leaving search |
| `Enter` | Connect to the selected host |
| `Esc` | Clear search text (or quit when search is empty, unless `disable_esc_quit: true`) |
| `Tab` | Switch focus to the host table |

#### Host Table Shortcuts
| Key | Action |
|---|---|
| `↑` / `↓` or `j` / `k` | Navigate hosts |
| `Enter` | Connect to selected host |
| `S` or `/` or `Ctrl+F` or `Tab` | Focus search bar |
| `a` | Add a new host (prompts for target file when `Include` files exist) |
| `e` | Edit selected host (works from search too; `Ctrl+T` switch tabs, `Ctrl+A`/`Ctrl+D` manage multi-host aliases, `Ctrl+S` save) |
| `Ctrl+C` | Copy selected host Hostname/IP to the clipboard |
| `i` / `→` | Show host information (`e`/`Enter` switches to edit; `←` returns) |
| `m` | Move host to another SSH config file (requires `Include` directives) |
| `d` | Delete selected host (with confirmation dialog) |
| `f` | Setup Local (`-L`), Remote (`-R`), or Dynamic (`-D`) port forwarding |
| `t` | Toggle built-in SSH/SFTP TUI client vs system `ssh` command (saved to `config.json`) |
| `p` | Re-check connectivity status for all visible hosts |
| `H` | Toggle visibility of `hidden`-tagged hosts |
| `n` / `r` | Sort by Name / sort by Last Login |
| `U` | Open Velopack updater modal (check / download & apply update) |
| `h` | Show keyboard shortcuts help |
| `q` / `Esc` | Quit |

---

### CLI Mode

```bash
# Open interactive TUI
sshm
sshm -c /path/to/custom/ssh_config
sshm -s                         # Force focus on search input at startup
sshm --no-update-check          # Skip Velopack update check
sshm --system-ssh               # Use system `ssh` command instead of built-in TUI
sshm --builtin-tui              # Force built-in SSH/SFTP TUI (default)

# Direct SSH connection (uses built-in SSH/SFTP TUI by default; records connection history)
sshm prod-server
sshm --system-ssh prod-server   # Connect using system `ssh` instead
sshm -c /path/to/config prod-server
sshm prod-server -c /path/to/config

# Open built-in SSH + SFTP TUI client directly
sshm tui
sshm tui deploy@10.0.0.5:2222

# Execute remote commands (propagates remote exit code)
sshm prod-server uptime
sshm prod-server ls -la /var/log
sshm -t prod-server sudo systemctl restart nginx

# Interactive host management subcommands
sshm add                        # Add a new host
sshm add my-new-host            # Add a new host with pre-filled name
sshm edit prod-server           # Edit an existing host
sshm move prod-server           # Move host to another included config file

# Search hosts from CLI (excludes hidden hosts)
sshm search
sshm search web
sshm search --tags prod
sshm search --names api
sshm search --format json prod
sshm search --format simple prod

# Machine-readable JSON host info (schema: sshm.info.v1)
# Exit codes: 0 = ok, 2 = NOT_FOUND, 1 = CONFIG_ERROR
sshm info prod-server
sshm info prod-server --pretty
sshm -c /path/to/config info prod-server

# Shell completion scripts
sshm completion bash
sshm completion zsh
sshm completion fish
sshm completion powershell

# Check or apply updates via Velopack
sshm update --check
sshm update
sshm update --source https://updates.example.com/sshm
sshm update --channel beta --prerelease
sshm update --no-restart

# Version & Help
sshm --version
sshm --help
```

---

## Configuration

### SSH Configuration (`~/.ssh/config`)

SSHM works directly with standard OpenSSH config files and adds optional `# Tags:` metadata comments:

```ssh
Include ~/.ssh/conf.d/*

# Tags: production, web
Host web-prod-01
    HostName 192.168.1.10
    User deploy
    Port 22
    IdentityFile ~/.ssh/production_key
    ServerAliveInterval 60

# Tags: hidden, bastion
Host internal-bastion
    HostName 10.0.0.1
    User ops
```

### Application Configuration (`config.json`)

- **Windows**: `%APPDATA%\sshm\config.json` (fallback: `%USERPROFILE%\.config\sshm\config.json`)
- **Linux / macOS**: `$XDG_CONFIG_HOME/sshm/config.json` (fallback: `~/.config/sshm/config.json`)

```json
{
  "check_for_updates": true,
  "focus_search_on_start": false,
  "ping_on_start": true,
  "use_builtin_tui": true,
  "update_url": "https://github.com/emako/sshm",
  "key_bindings": {
    "quit_keys": ["q"],
    "disable_esc_quit": false
  }
}
```

| Field | Default | Description |
|---|---|---|
| `check_for_updates` | `true` | Enable/disable background Velopack update check at TUI startup |
| `focus_search_on_start` | `false` | Focus search bar on startup (`true` starts in the search input) |
| `ping_on_start` | `true` | Automatically ping all visible hosts on startup |
| `use_builtin_tui` | `true` | Use the built-in SSH/SFTP TUI client (`true`) or system `ssh` command (`false`) for interactive connections |
| `update_url` | `https://github.com/emako/sshm` | Velopack feed URL or local directory (overridable via `SSHM_UPDATE_URL` or `--source`) |
| `key_bindings.quit_keys` | `["q"]` | Keys that quit the TUI (`Ctrl+C` copies the selected Hostname/IP instead) |
| `key_bindings.disable_esc_quit` | `false` | Prevent `Esc` from quitting (helpful for Vim users) |

---

## Testing

The project includes unit and integration tests covering OpenSSH config parsing/round-trip symmetry, `Include`/`Match`/negation handling, validation, history, connectivity ping, CLI subcommands & exit codes, real `velopack::UpdateManager` update checks, and TUI rendering assertions confirming rounded borders (`╭╮╰╯`) with zero sharp corners (`┌┐└┘`).

```bash
# Run all unit and integration tests
cargo test

# Run Clippy lints
cargo clippy --all-targets -- -D warnings
```

---

## Project Structure

```text
sshm/
├── Cargo.toml
├── LICENSE                          # MIT License
├── README.md
├── src/
│   ├── main.rs                      # VelopackApp startup hook + CLI dispatch
│   ├── lib.rs
│   ├── cli/mod.rs                   # Clap CLI subcommands & direct SSH execution
│   ├── config/
│   │   ├── appconfig.rs             # config.json loading/saving & key bindings
│   │   ├── permissions.rs           # Cross-platform 0600/0700 file permissions
│   │   ├── ssh.rs                   # OpenSSH parser, Include, Match, CRUD, backups
│   │   └── tokenize.rs              # OpenSSH-compatible line tokenizer
│   ├── connectivity/mod.rs          # Concurrent TCP/SSH banner & ProxyJump ping
│   ├── history/mod.rs               # Connection & port-forwarding history
│   ├── ui/                          # Ratatui TUI (all BorderType::Rounded)
│   │   ├── app.rs                   # State machine & key handling
│   │   ├── view.rs                  # List view, delete modal, Velopack modal
│   │   ├── styles.rs                # Theme & rounded_block helpers
│   │   ├── add_form.rs              # Add host form (General & Advanced)
│   │   ├── edit_form.rs             # Edit host form (single & multi-host)
│   │   ├── info_form.rs             # Read-only host details modal
│   │   ├── move_form.rs             # Move host between config files
│   │   ├── port_forward_form.rs     # Local/Remote/Dynamic forwarding setup
│   │   ├── file_selector.rs         # Included config file selector
│   │   ├── help_form.rs             # Shortcut reference modal
│   │   ├── sort.rs                  # Sorting & multi-word search
│   │   ├── table.rs                 # Dynamic column width calculation
│   │   ├── text_input.rs            # Single-line interactive input widget
│   │   └── utils.rs                 # Time-ago & status formatting
│   ├── validation/mod.rs            # Hostname, IP, port, identity validation
│   └── version/mod.rs               # Velopack UpdateManager integration
└── tests/
    ├── cli_integration.rs           # Binary & CLI subcommand tests
    ├── config_integration.rs        # OpenSSH syntax, Match, Include, CRUD tests
    ├── tui_rendering.rs             # Ratatui TestBackend & rounded-border checks
    └── velopack_integration.rs      # Real Velopack UpdateManager feed tests
```

---

## License

This project is licensed under the **MIT License** — see the [LICENSE](LICENSE) file for details.

## Acknowledgments

- [Gu1llaum-3/sshm](https://github.com/Gu1llaum-3/sshm) — Original Go SSHM design and implementation
- `sshftp-tui` by jenghow (MIT License) — Built-in pure-Rust SSH + SFTP TUI client (`russh`, `russh-sftp`, `vt100`)
- [Ratatui](https://ratatui.rs/) & [Crossterm](https://github.com/crossterm-rs/crossterm) — Terminal UI rendering
- [Clap](https://github.com/clap-rs/clap) — Command-line parsing and shell completions
- [Velopack](https://velopack.io/) — Cross-platform installer and auto-update framework
