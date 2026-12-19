# Command coverage map v0

Status: draft for review. Sits between item 3 (vocabulary) and item 4 (call format), because it adds actions to the vocabulary.

## Goal

Show that every kind of command on our OS has a home: a typed action, or `shell.run`. Then make variations for each home. "All commands" has no end, so coverage is measured by **family**, weighted by how often people need it.

## Sources and how they were used (2026-12-13)

| Source | Use | Licence / note |
|---|---|---|
| **Fedora 45 container** (`fedora:latest` + `@core @standard`, bootc, flatpak, toolbox, podman, NetworkManager, git, ssh, COSMIC packages) | **Truth list.** What really exists on our OS. | 1,332 programs in `/usr/bin` and `/usr/sbin`, 1,327 unique names |
| **[tldr-pages](https://github.com/tldr-pages/tldr)** (commit `7f2b5bc4`, 4,810 common + 2,141 Linux pages) | **Seed commands and example phrasing**, one short checked example per use | CC BY 4.0: credit needed in legal notices (D22). Scripts folder is MIT |
| **man pages** in the container | Arguments and exact behaviour when tldr is thin | Fedora packages, various licences; read only, never copied into data |
| **NL2Bash** (9,305 pairs) | Not used yet | Licence not confirmed; Ubuntu habits. Decide after reading its repo licence |

Windows commands: out of scope. The OS is Fedora (D23, D30). Windows words matter only as user phrasing.

**Not checked:** the real image will add packages (desktop apps, drivers, more COSMIC parts). Re-run the inventory when the track-2 image exists. Family counts below come from name rules, so they are approximate (±10%).

## Families

"tldr" = share of the family's programs that tldr has a page for.

| Family | Programs | tldr | Examples | How the agent does it |
|---|---:|---:|---|---|
| files: read content | 88 | 90% | cat head tail grep diff sort wc less | **Gap.** Add `files.read` (below). Pipelines go to shell |
| files: find, list | 27 | 92% | ls find stat du tree locate | `files.find`, `files.get` ✔ |
| files: change | 39 | 94% | cp mv rm mkdir ln chmod touch | `files.create/move/copy/delete` ✔. `chmod`, `chown`, `ln` → shell |
| files: archive | 29 | 86% | tar zip unzip gzip xz zstd | **Gap.** Add `files.compress`, `files.extract` |
| checksum | 15 | 60% | sha256sum md5sum | shell (read-only) |
| processes, shell utils | 113 | 82% | ps top kill pgrep nice sleep xargs | **Gap.** Add `processes.find`, `processes.close`. Rest → shell |
| system info | 51 | 80% | uname df free lscpu lsblk uptime id date | **Gap.** Add `system.get` |
| disks, mounts, filesystems | 149 | 38% | mount lsblk fdisk mkfs btrfs nfs | Mount and eject: **gap**, add `disks.*`. Partition, format, RAID, LVM → shell, risky |
| network | 113 | 45% | ip ss ping curl nmcli ssh nft firewall-cmd | Wi-Fi on/off ✔ `settings`. Join or list Wi-Fi: **gap**, add `network.*`. Rest → shell |
| services, logs, kernel | 87 | 70% | systemctl journalctl modprobe dracut tuned | **Gap.** Add `services.*`, `logs.find` (simulated until the VM, D30). Rest → shell |
| packages, containers, Flatpak, bootc | 58 | 41% | dnf rpm flatpak bootc toolbox podman | Desktop apps ✔ `apps.install/remove`. System packages, bootc, toolbox, podman → shell, risky |
| users and groups | 55 | 49% | useradd passwd usermod chage | shell, risky |
| security (SELinux, GPG, smartcards) | 94 | 26% | getenforce semanage gpg pkcs11-tool | shell. Most programs are rare |
| desktop, audio, display | 135 | 37% | wpctl pactl brightnessctl cosmic-* xdg-open | Volume, brightness, dark mode ✔ `settings`. Screenshot, notify → later |
| power | 9 | 100% | reboot shutdown rtcwake | **Gap.** Add `power.set` |
| docs and text tools | 87 | 41% | man groff gettext xmllint tput | shell (read-only), rare |
| developer tools | 23 | 17% | git perl python | shell |
| other / rare | 155 | 36% | hardware tests, kernel tuning, odd helpers | shell. Not worth variations |

Reading the table:
- Everyday families (files, processes, system info, services, power) are 70–100% covered by tldr. Rare families (security, developer, rare) are low, and they are the ones that matter least.
- Every Fedora-specific tool I checked has a tldr page: `bootc`, `rpm-ostree`, `toolbox`, `flatpak`, `dnf5`, `podman`, `systemctl`, `journalctl`, `nmcli`, `firewall-cmd`, `bluetoothctl`, `wpctl`, `brightnessctl`, `powerprofilesctl`, `btrfs`, `semanage`, `udisksctl`.
- Missing pages are mostly internal helpers (`fc-*`, `ebtables-*`, `systemd-vpick`). We skip them.

## Proposed additions to the vocabulary

Each gap comes from the table. A typed action exists when users ask for it often and a small model gets it wrong in shell. `shell.run` always needs approval (D23), so a common read-only task as shell would ask the user every time.

| New action | Arguments | Kind | Undo | Run | Replaces |
|---|---|---|---|---|---|
| `files.read` | `file`, `start?`, `limit?`, `match?` (only lines that contain this text) | read | – | R | cat head tail grep |
| `files.compress` | `source`, `dest`, `format?` (zip, tar.gz, tar.xz) | change | yes | R | tar zip gzip |
| `files.extract` | `file`, `dest?` | change | yes | R | tar -x unzip |
| `system.get` | `what` (os, cpu, memory, disk, battery, network, uptime, updates) | read | – | R/S | uname free df lscpu ip, `bootc status` |
| `processes.find` | `query?`, `sort?` (cpu, memory), `limit?` | read | – | R | ps top pgrep |
| `processes.close` | `process` | risky | no | R | kill pkill |
| `disks.find` | `query?` | read | – | S (VM later) | lsblk findmnt |
| `disks.open` | `disk` | change | no | S | mount, udisksctl |
| `disks.close` | `disk` | change | no | S | umount, eject |
| `network.find` | `query?` | read | – | S | nmcli device wifi list |
| `network.open` | `network`, `password?` | change | yes | S | nmcli connect |
| `services.find` | `query?`, `state?` (running, failed, any) | read | – | S (VM later) | systemctl list-units |
| `services.get` | `service` | read | – | S | systemctl status |
| `services.open` / `services.close` | `service` | risky | yes | S | systemctl start / stop |
| `logs.find` | `service?`, `since?`, `level?`, `limit?` | read | – | S | journalctl |
| `power.set` | `state` (lock, suspend, reboot, shutdown) | risky | no | S | reboot shutdown systemctl suspend |

That is 17 new actions, so 33 + 17 = 50. **Decided (D38): all 17 go into v0.** The final argument lists are in `01-action-vocabulary.md`, which wins if the two files differ (for example, there is no `network.close`: Wi-Fi off is `settings.set`). The retriever shows only 10–20 per request (D25), which is why a larger registry is acceptable.

## One policy question for item 6

D23 says shell always needs approval. That includes `df -h` or `wc -l file`. If a read-only command asks every time, the model learns to avoid shell, and the user gets tired of prompts. D24 says policy decides, so this is solvable without changing D23: let the policy auto-allow a short fixed list of read-only commands. This stays open for item 6.

## Variation plan

For each home (a typed action, or a shell family), cases are generated along fixed axes. Nothing is generated before the axes are agreed.

| Axis | Values |
|---|---|
| Phrasing | plain words, short, long, indirect ("it is too loud"), with typo, with command name ("run df") |
| Arguments | handle, path, name; one, none, many matches; odd names (spaces, unicode) |
| State | normal, target missing, name taken, unsaved work, permission blocked, already done |
| Outcome | ok, `not_found`, `ambiguous`, `conflict`, `needs_approval` then approved, `denied`, `failed` |
| Tools offered | right tool present, right tool missing, 10 / 30 / 100 offered (item 5) |
| Turn shape | one call, several calls, ask first, do nothing, suggest only |

Seeds for shell cases: tldr examples for the family's programs. A seed is kept only if the command runs in Fedora and the check passes (D30). Credit tldr in legal notices.

Typed actions need no seed. The generator uses the vocabulary table.

## Cross-check with open sources (2026-12-13)

The family table above only counts programs in `/usr/bin`. A desktop assistant also needs things that are not programs: clipboard, notifications, calendar, mail. So I compared v0 (50 actions) with what other open projects expose. Counts come from the cloned repos, not from memory.

| Source | What it shows | Size |
|---|---|---|
| [MCP filesystem server](https://github.com/modelcontextprotocol/servers) | Reference file tools: read, **write**, **edit**, move, search, tree, info | 14 tools |
| [MCP git, fetch, time, memory servers](https://github.com/modelcontextprotocol/servers) | Git, **web fetch**, **time and time zones**, agent memory | git 15, others 1–2 each |
| [Desktop Commander MCP](https://github.com/wonderwhy-er/DesktopCommanderMCP) | Files, **write/edit**, processes (start, list, kill, talk to), search | ~25 tools |
| [Windows-MCP](https://github.com/CursorTouch/Windows-MCP) (the Windows view) | App, Process, FileSystem, PowerShell, **Clipboard, Notification, Registry (settings), Screenshot, Snapshot (screen as text), Click, Type, Scroll, Shortcut**, DisplayInventory | ~20 tools |
| [TinyAgent](https://github.com/SqueezeAILab/TinyAgent) (MIT; closest prior work) | 16 tools, almost all **personal data**: email (compose, reply, forward, read), contacts, SMS, calendar, Zoom link, reminders, notes, maps, open file, summarise PDF | 16 tools |
| [XDG Desktop Portal](https://github.com/flatpak/xdg-desktop-portal) (Linux standard for sandboxed apps) | **Clipboard, Screenshot, ScreenCast, Notification, OpenURI, Email, Print, Camera, USB, Location, Wallpaper, Inhibit (keep awake), Secret, RemoteDesktop (input), Settings, Trash, NetworkMonitor** | 33 interfaces, ~110 methods |
| PowerShell approved verbs ([Microsoft](https://learn.microsoft.com/powershell/scripting/developer/cmdlet/approved-verbs-for-windows-powershell-commands)) | Verb groups: Common, Communications, Data, Diagnostic, Lifecycle, Other, Security | 7 groups (verb count not checked) |
| [OSWorld](https://os-world.github.io) | 369 real Ubuntu tasks: OS, Chrome, LibreOffice, GIMP, Thunderbird, VLC, VS Code, and 101 multi-app tasks | per-app counts differ between sources; not used here |

Capability areas seen in these sources, against v0 (50 actions):

| Area | Seen in | v0 |
|---|---|---|
| Files: read, find, move, copy, delete | MCP fs, Desktop Commander, Windows-MCP, TinyAgent | ✔ |
| Processes | Desktop Commander, Windows-MCP | ✔ |
| Shell | Desktop Commander, Windows-MCP | ✔ |
| Apps and windows | Windows-MCP | ✔ |
| Network | Portal NetworkMonitor | ✔ |
| Trash | Portal | ✔ |
| **File write and edit** | MCP fs, Desktop Commander | ✗ (only `create` with content: cannot change an existing file) |
| System settings | Portal Settings, Windows-MCP Registry, Windows Settings pages | partial (10 keys) |
| Time and time zones | MCP time | partial (only in state summary) |
| Wallpaper, appearance | Portal | partial (`dark_mode` only) |
| Agent memory | MCP memory | partial (`context`) |
| **Clipboard** | Portal (5 methods), Windows-MCP | ✗ |
| **Screen as text** (windows, buttons, text) | Windows-MCP Snapshot, Portal Screenshot | ✗ |
| **Notifications** (send, read) | Portal, Windows-MCP | ✗ |
| **Open or fetch a web page** | MCP fetch, Portal OpenURI | ✗ |
| **Email** | TinyAgent, Portal Email | ✗ |
| **Contacts** | TinyAgent | ✗ |
| **Calendar, reminders** | TinyAgent | ✗ |
| **Notes** | TinyAgent | ✗ |
| **Messages (SMS, chat)** | TinyAgent | ✗ |
| **Maps, location** | TinyAgent, Portal Location | ✗ |
| **Documents** (PDF, office files) | TinyAgent, OSWorld | ✗ |
| **Media playback** | OSWorld (VLC) | ✗ |
| **Printing** | Portal Print | ✗ |
| **Devices** (Bluetooth, USB, camera, displays) | Portal Camera/USB, Windows-MCP DisplayInventory | ✗ |
| **Keep awake** | Portal Inhibit | ✗ |
| **GUI input** (click, type, keys) | Windows-MCP, Portal RemoteDesktop | ✗ (D11: last resort) |
| Secrets and credentials | Portal Secret | ✗ by design (policy `blocked`) |
| Git and developer tools | MCP git (15 tools) | shell |

**Result:** 29 areas. v0 covers 6 fully, 4 in part, 1 through shell, and misses 18 (one by design). The user was right. v0 has more actions than any one source, but it misses whole areas. The inventory method (programs only) hid this, because most missing areas have no command-line program.

Verb gaps from PowerShell's groups: `send` (Communications), grant and revoke (Security), compare and convert (Data), restart (Lifecycle). Most fit existing verbs (`open` = connect or start, `close` = disconnect or stop). `send` is real: mail and messages need a send step that asks the user.

### Additions (decided: all added, D39; final argument lists are in `01-action-vocabulary.md`)

| Domain | Actions | Notes |
|---|---|---|
| `files` | `write` (`file`, `content`, `mode?` overwrite or append), `edit` (`file`, `find`, `replace`) | Also let `files.read` read PDF and office text |
| `clipboard` | `get`, `set` (`text`) | |
| `screen` | `get` (`what`: elements, text; `window?`) | **Text only.** Granite and Ling could not see images; the D56 base can, but image input waits for its own cases. Returns a list of elements with handles. Needs Linux accessibility (AT-SPI): not checked |
| `notifications` | `find` (recent), `create` (`title`, `text`) | `find` also feeds the attention work later |
| `web` | `open` (`url`), `get` (`url`) | `get` returns page text. Cloud and privacy rules (D16) apply |
| `email` | `find`, `get`, `create` (draft), `send` (risky) | One draft step, then a separate send that asks the user |
| `contacts` | `find`, `get` | |
| `calendar` | `find`, `create`, `delete` | |
| `reminders` | `find`, `create`, `close` (mark done) | |
| `notes` | `find`, `get`, `create`, `set` (append or replace) | |
| `media` | `get` (now playing), `set` (`state`: play, pause, next, previous) | Linux standard is MPRIS: not checked here |
| `print` / `printers` | `print.create` (`file`, `printer?`), `printers.find` | |
| `devices` | `find` (`kind`: bluetooth, usb, camera, audio, display), `get`, `open` (connect), `close` (disconnect) | Replaces the "Bluetooth pairing" gap |
| `gui` | `click` (`element`), `type` (`text`), `key` (`keys`) | Last resort (D11). Works on handles from `screen.get` |
| `settings` keys | add `wallpaper`, `keep_awake`, `timezone`, `keyboard_layout` | List grows by editing a table (D34) |
| `system.get` | add `what=time` | |

36 actions, so 86 in total. Messages and maps are left out: Linux has no standard backend, and `web.open` with a map link covers the basic case.

**Cost to accept:** email, calendar, contacts, reminders, notes, notifications, clipboard, screen and devices cannot run in the Fedora container (D30). They run in the simulator, like windows and settings. The model learns the contract, not the real backend. A real backend (for example Evolution Data Server) is a later choice for the OS.

## Not decided here

- How many cases per family. That follows from item 5 and the 40K plan in `docs/04-local-model-strategy.md` section 12.
- Which "proposed" actions enter v0. That is your call (see the question in chat).
