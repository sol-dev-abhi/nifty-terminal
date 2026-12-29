# Install

You need a terminal window about **160 columns × 42 rows** or bigger. Smaller works, with fewer panels (`v` → MINIMAL).

## Option 1: download a build

Get the file for your computer from [the latest release](https://github.com/sol-dev-abhi/nifty-terminal/releases/latest) and unzip
it. `SHA256SUMS.txt` on the same page lets you check the download.

### macOS

```bash
cd ~/Downloads
tar -xzf nifty-terminal-macos-arm64.tar.gz
cd nifty-terminal-macos-arm64
./nifty-terminal tour
```

The build isn't signed by Apple. If macOS says it can't be opened: **System Settings → Privacy & Security**, scroll
down, **Open Anyway**. Do this only for a file you downloaded from this repository's releases page. If you'd rather not, build it yourself (below).

Intel Mac: use `macos-x86_64`. Not sure? Apple menu → About This Mac → Chip.

### Windows

1. Right-click the `.zip` → **Extract All**.
2. Open the folder, right-click an empty spot → **Open in Terminal**.
3. Run `.\nifty-terminal.exe tour`

If SmartScreen appears: **More info → Run anyway**. Use [Windows Terminal](https://aka.ms/terminal), not the old console, so that colours and
symbols look right.

### Linux

```bash
tar -xzf nifty-terminal-linux-x86_64.tar.gz
cd nifty-terminal-linux-x86_64
./nifty-terminal tour
```

Needs glibc 2.35 or newer and OpenSSL 3 (Ubuntu 22.04+, Debian 12+, Fedora 36+). Otherwise build from source.

### Run it from anywhere (macOS, Linux)

```bash
sudo install nifty-terminal /usr/local/bin/
```

## Option 2: build from source

1. Install the latest Rust from [rustup.rs](https://rustup.rs). On Linux also: `sudo apt install build-essential pkg-config libssl-dev`
2. Then:

```bash
git clone https://github.com/sol-dev-abhi/nifty-terminal.git
cd nifty-terminal
cargo run --release -- tour
```

The first build takes a minute or two. The program is then `./target/release/nifty-terminal`.

Or install it straight into your Rust folder: `cargo install --locked --git https://github.com/sol-dev-abhi/nifty-terminal`

## Where your files go

| How you run it | Folder with `.env`, login and saved data |
|---|---|
| downloaded build | `~/.nifty-terminal` (Windows: `C:\Users\you\.nifty-terminal`) |
| inside the source folder | the source folder |
| `NIFTY_TERMINAL_HOME=/some/folder` | that folder |

`nifty-terminal home` prints it.

## Update and remove

Update: download the new build and replace the old program, or `git pull && cargo build --release`. Your data folder stays.
Remove: delete the program and the data folder.

## Next

[Connect Kite for live data](KITE_SETUP.md) · [Connect your AI tool](AI_TOOLS.md) · [Controls](CONTROLS.md)
