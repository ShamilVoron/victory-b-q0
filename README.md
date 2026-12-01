# VIctory

Xbox Series compatibility layer, Rust workspace, run on an NVIDIA RTX machine.
This repository contains no game files. You supply your own dump.

GPL-3.0. See [LICENSE](LICENSE) and [docs/asset-policy.md](docs/asset-policy.md).

## Requirements

| | |
|---|---|
| OS | Windows 10 or 11, 64-bit |
| CPU | AMD Ryzen 7 5700X (8 cores / 16 threads) |
| GPU | NVIDIA GeForce RTX 5060 8 GB, plus RTX 3050 6 GB for auxiliary textures |
| RAM | 40 GB |
| Disk | SSD |

Run profile: Series S, the title's 30 fps cap, DLSS off.

## Folder layout

| Path | What it is |
|---|---|
| `apps/victory` | the program |
| `crates/` | the layer |
| `launcher/` | the Foxhound launcher source |
| `scripts/` | `play-build.ps1` and the other run scripts |
| `docs/` | notes that ship with the source |
| `tests/`, `xtask/` | tests and the policy check |
| `Play-Build.cmd` | double-click run for this profile |
| `Play-VIctory.cmd` | the original pareto-residency script |

## Quick start

1. Download `victory-build.exe` from [Releases](https://github.com/ShamilVoron/victory-b-q0/releases) and put it in this folder.
   SHA-256 `17F9DD152B16F1A35A157382D5D57CA5207C64DDDF6ADAFC8DFA82A4EB3FFD6F`.
2. Set `VICTORY_GAME_DIR` to the folder that contains `game_scarlett_master.exe`.
3. Run `Play-Build.cmd`.

From PowerShell, the same profile is `.\scripts\play-build.ps1 -Exe <path to game_scarlett_master.exe>`.

`Play-Build.cmd` selects the RTX 5060 and uses the RTX 3050 for textures. Change `VICTORY_ADAPTER` and `VICTORY_AUX_ADAPTER` in that script if the card names differ.

## Build it yourself

Install Rust (the toolchain in `rust-toolchain.toml`) and the Visual Studio C++ build tools. Then, from this folder:

```powershell
cargo build --profile diag -p victory --features diagnostics
```

The program is `target\diag\victory.exe`. `Play-Build.cmd` uses that file when `victory-build.exe` is not beside it.
A plain release build is `cargo build --release --locked -p victory`.

The file attached to the release is the build that was run on the machine above. Compiling this tree again produces a new `victory.exe`.

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). Not affiliated with Microsoft or NVIDIA.
