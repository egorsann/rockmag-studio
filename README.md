# RockMag Studio

Unified pure-Rust desktop suite (`eframe` / `egui`) combining four rock-magnetic and palaeomagnetic analysis applications under an Excel-style top sheet switcher (`AMS` | `ARM` | `ARM Curve` | `TX`):

- **AMS** (`Ctrl+1`): Anisotropy of magnetic susceptibility (`.ams`, Safyr7, stereonets, P–Kmean / T–Pj / Hrouda plots, specimen browser, GIS map & vector overlays). Supersedes standalone [ams-studio](https://github.com/egorsann/ams-studio).
- **ARM** (`Ctrl+2`): Demagnetization & anisotropy of remanence (`.jr6`, `.jra`, `.rs3`, `.rsf`, Zijderveld, PCA / great-circle fits, Fisher statistics, AIRM/AARM vs AMS comparison). Supersedes standalone [arm-studio](https://github.com/egorsann/arm-studio).
- **ARM Curve** (`Ctrl+3`): AGICO JR-6A / REMA6W acquisition & AF demagnetization curves, DC-bias linearity rollover checks, AC saturation, volume normalization. Supersedes standalone [arm-curve-studio](https://github.com/egorsann/arm-curve-studio).
- **TX** (`Ctrl+4`): Thermomagnetic temperature–susceptibility (`T–χ`) viewer for AGICO KLY5 / MFK Kappabridges (`.cur` HT furnace, `.clw` LT cryostat, `.kht`/`.klt` records, automatic empty-holder subtraction & smoothing, paramagnetic Curie–Weiss hyperbola fits, monzogranite mineral reference model, annotations, tidy-up assistant, guarded `*_corr` exports). Pure-Rust port replacing Electron [TX-studio](https://github.com/egorsann/TX-studio).

> Built with respect for [AGICO](https://www.agico.com/) instruments and reference software (Anisoft 6, Remasoft 3.0, CurEval 8).

## Downloads & Installation

Prebuilt single-file executables for Linux (`rockmag-studio-linux-x64`) and Windows (`rockmag-studio-windows-x64.exe`, with SHA-256 checksums) are published on the [Releases](https://github.com/egorsann/rockmag-studio/releases/latest) page.

RockMag Studio includes a built-in update checker under **Settings → Check for updates now** (and at startup if enabled).

## Building from Source

```bash
cargo test --locked --workspace
cargo build --release --locked -p rockmag-studio
./target/release/rockmag-studio
```

CLI options:
- Pass a file or folder path to open directly into the matching tab.
- `--tab <ams|arm|arm-curve|tx>` opens the specified tab at startup.
- `--write-icons` regenerates `crates/rockmag-studio/assets/icon.ico`.

## License

MIT — see [LICENSE](LICENSE).
