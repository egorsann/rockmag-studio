# RockMag Studio

Unified pure-Rust desktop suite (`eframe` / `egui`) combining four rock-magnetic and palaeomagnetic analysis applications under an Excel-style top sheet switcher (`AMS` | `ARM` | `ARM Curve` | `TX`):

- **AMS** (`Ctrl+1`): Anisotropy of magnetic susceptibility (`.ams`, Safyr7, stereonets, P–Kmean / T–Pj / Hrouda plots, specimen browser, GIS map & vector overlays). Supersedes standalone [ams-studio](https://github.com/egorsann/ams-studio).
- **ARM** (`Ctrl+2`): Demagnetization & anisotropy of remanence (`.jr6`, `.jra`, `.rs3`, `.rsf`, Zijderveld, PCA / great-circle fits, Fisher statistics, AIRM/AARM vs AMS comparison). Supersedes standalone [arm-studio](https://github.com/egorsann/arm-studio).
- **ARM Curve** (`Ctrl+3`): AGICO JR-6A / REMA6W acquisition & AF demagnetization curves, DC-bias linearity rollover checks, AC saturation, volume normalization. Supersedes standalone [arm-curve-studio](https://github.com/egorsann/arm-curve-studio).
- **TX** (`Ctrl+4`): Thermomagnetic temperature–susceptibility (`T–χ`) viewer for AGICO KLY5 / MFK Kappabridges (`.cur` HT furnace, `.clw` LT cryostat, `.kht`/`.klt` records, automatic empty-holder subtraction & smoothing, paramagnetic Curie–Weiss hyperbola fits, monzogranite mineral reference model, annotations, tidy-up assistant, guarded `*_corr` exports). Pure-Rust port replacing Electron [TX-studio](https://github.com/egorsann/TX-studio).

> Built with respect for [AGICO](https://www.agico.com/) instruments and reference software (Anisoft 6, Remasoft 3.0, CurEval 8).

## ARM specimen setup

Open **ARM** with no data loaded to choose Cube, Cylinder or Other. **Ask later** skips the question for this session. Revisit the saved choice under **ARM → File → Specimen type and volume**. Volume correction starts off for new users. If the instrument assumed a different volume, enter that volume and either the measured volume in cm³ or the dimensions in mm. The correction scales absolute magnetisation across all ARM curves. Use a common volume only for specimens of the same volume. Tensor orientation still depends on measurement positions and orientation metadata.

## Comparing ARM acquisition tests

In **ARM → Acquisition test**, choose **New acquisition project**. Enter a prefix such as `ER26PB` or a full specimen ID such as `ER26PB002`. Choose the common data folder. The scanner checks all its subfolders for matching JR6 files and reads each subspecimen’s treatment tags in recording order.

Review each proposed stage before saving. Repeated `ARM180` tags suggest a DC sweep at a fixed AC field. The DC bias values are inferred from the M3Ore 8- or 11-step preset when the count matches. Check that preset against the lab protocol. Varying ARM tags indicate AC acquisition and AD/AF tags indicate demagnetisation. Expand a run to split at a step, join adjacent runs or change their stage. When several versions match, choose a filename marker such as `_corrected` or select individual runs.

**Save & compare** writes `ER26PB_ARM_rockmag_dependancy.json` alongside the data. The links are relative to that folder. Each range counts records for one subspecimen from a zero-based start to an exclusive end. The review screen displays one-based step numbers. The project records links and choices. Interactive fit and field edits last for the current session. Export a CSV to keep analysis results.

Select a subspecimen to see all three curves. Use **Q** and **E** to move through the filtered list. Select a phase to expand it and **All three** to return. Click a point or **Step data & fit** to inspect the values. Choose **Manage / rescan** when new measurements arrive. Other ARM pages with a subspecimen sidebar also offer **All specimens** for browsing across the current folder.

Use **Link NRM → Browse .jr6** beside a subspecimen to add alternative runs for that row. Select the source run explicitly, especially when the identifiers differ. Review the links and save. Files outside the NRM folder may be linked by absolute path. Green checks show assigned stages and links. Check the physical interpretation before fitting.

AMS specimen and setup files now end in `_rockmag_dependancy.json`. RockMag recognises the old names on access and renames them in place when possible. Existing new files take precedence. Source measurements stay in their original locations.

## Downloads & Installation

Prebuilt single-file executables for Linux (`rockmag-studio-linux-x64`) and Windows (`rockmag-studio-windows-x64.exe`, with SHA-256 checksums) are published on the [Releases](https://github.com/egorsann/rockmag-studio/releases/latest) page.

Starting with v0.1.10, RockMag Studio downloads newer stable GitHub releases at startup, verifies SHA-256 and installs the matching x64 executable in the background. Restart when convenient to use it. The installation folder must be writable. Disable this under **Settings → Install updates automatically at startup**. **Check for updates now** still lets you review an update before installing. Earlier versions need one manual update to enable this behaviour.

## Building from Source

```bash
cargo test --locked --workspace
cargo build --release --locked -p rockmag-studio
./target/release/rockmag-studio
```

CLI options:
- Pass a file or folder path to open directly into the matching tab. A folder is routed by what it holds:
  `.cur`/`.clw` → TX, `.rmg`/`.rsy` → ARM Curve, `.ams`/`.ran` → AMS, anything else → ARM.
- `--tab <ams|arm|arm-curve|tx>` opens the specified tab at startup.
- `--write-icons` regenerates `crates/rockmag-studio/assets/icon.ico`.
- `--theme <light|dark>` starts with a global theme and remembers it; the **Theme** menu in the sheet bar
  applies the same choice to every tab at once (each tab keeps its own light/dark toggle as well). Tabs created
  later start in the remembered theme.
- `--shot <file.png>` renders the window to a PNG file after three settled frames, prints the path and exits —
  useful for quick looks and bug reports without taking a screenshot by hand.

Dropping a file on the window opens it in its own tab even when another tab is in front; `Ctrl+1`..`Ctrl+4`
switch tabs at any time (except while typing in a text field).

Every tab carries an `(i)` menu in its top bar listing that tab's keyboard shortcuts (the TX tab had one all
along; AMS, ARM and ARM Curve now have one too), so the chords are discoverable without opening each menu.
The sheet bar's **Theme** menu applies Light/Dark to every tab at once and remembers the choice.

## License

MIT — see [LICENSE](LICENSE).
