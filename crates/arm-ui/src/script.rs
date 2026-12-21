//! Test driver for off-screen runs: `ARM_STUDIO_SCRIPT="cmd;cmd;..."` runs one command every few frames, so the
//! window can be checked without any simulated input. Commands: `open:<path>[,<path>]`, `browse:<dir>`, `file:<i>`,
//! `mode:preview|browser|group|aniso`, `tab:<0-5>`, `coord:<0-3>`, `limits:<a>,<b>` (positions among the
//! demagnetization steps), `pca`, `gc`, `group:<file>[,<file>]`, `states:all`, `aniso:<jr6>`, `ams:<ams>`,
//! `all`, `geo`, `phase` (in- / out-of-phase AMS), `win:rotation|plane|angle|inclination|vgp|about|settings|ged`, `shot:<png>`, `quit`.

use crate::app::{App, Mode, Tab};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Script {
    cmds: Vec<String>,
    pos: usize,
    wait: u32,
    loaded: bool,
    shot: Option<(String, Arc<Mutex<Option<Arc<egui::ColorImage>>>>)>,
}

fn paths(s: &str) -> Vec<std::path::PathBuf> {
    s.split(',').map(|x| std::path::PathBuf::from(x.trim())).collect()
}

pub fn step(app: &mut App, ctx: &egui::Context) {
    let s = &mut app.script;
    if !s.loaded {
        s.loaded = true;
        if let Ok(t) = std::env::var("ARM_STUDIO_SCRIPT") {
            s.cmds = t.split(';').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        }
    }
    if s.cmds.is_empty() {
        return;
    }
    ctx.request_repaint();
    if let Some((path, slot)) = &s.shot {
        let img = slot.lock().unwrap().take();
        if let Some(img) = img {
            let [w, h] = img.size;
            let mut buf = image::RgbaImage::new(w as u32, h as u32);
            for (i, c) in img.pixels.iter().enumerate() {
                buf.put_pixel((i % w) as u32, (i / w) as u32, image::Rgba(c.to_srgba_unmultiplied()));
            }
            let _ = buf.save(path);
            s.shot = None;
        } else {
            return;
        }
    }
    if s.wait > 0 {
        s.wait -= 1;
        return;
    }
    let Some(cmd) = s.cmds.get(s.pos).cloned() else { return };
    s.pos += 1;
    s.wait = 6;
    let (c, arg) = cmd.split_once(':').unwrap_or((cmd.as_str(), ""));
    match c {
        "open" => app.open_paths(paths(arg)),
        "browse" => {
            app.set_browser_dir(arg.into());
            app.mode = Mode::Browser;
        }
        "file" => app.select_file(arg.parse().unwrap_or(0)),
        "mode" => {
            app.mode = match arg {
                "preview" => {
                    app.tab = Tab::Overview;
                    Mode::Browser
                }
                "group" => Mode::Group,
                "aniso" => Mode::Aniso,
                _ => Mode::Browser,
            }
        }
        "tab" => app.tab = Tab::ALL[arg.parse::<usize>().unwrap_or(0).min(5)],
        "coord" => app.coord = arm_core::orient::Coord::ALL[arg.parse::<usize>().unwrap_or(1).min(3)],
        "limits" => {
            let d = app.demag_idx();
            let mut it = arg.split(',').filter_map(|x| x.trim().parse::<usize>().ok());
            let a = it.next().and_then(|k| d.get(k).copied());
            let b = it.next().and_then(|k| d.get(k).copied());
            app.set_limits(a, b);
        }
        "pca" => app.calculate_pca(),
        "gc" => app.calculate_gc(),
        "group" => {
            app.group.load(paths(arg));
            app.mode = Mode::Group;
        }
        "states" => {
            for st in app.group.states.iter_mut() {
                st.1 = arg == "all" || st.0 == arg;
            }
        }
        "aniso" => {
            let p = app.prefs.clone();
            app.aniso.load(paths(arg), &p);
            app.mode = Mode::Aniso;
        }
        "ams" => app.aniso.load_ams(arg.into()),
        "all" => app.aniso.all = !app.aniso.all,
        // select every record of the open cube, so shots show the selected-marker highlight
        "selall" => {
            let n = app.cur_spec().map(|sp| sp.records.len()).unwrap_or(0);
            app.sel = vec![true; n];
        },
        "geo" => app.aniso.geo = !app.aniso.geo,
        "phase" => app.aniso.out_phase = !app.aniso.out_phase,
        "win" => match arg {
            "settings" => app.tools.settings = Some(app.prefs.clone()),
            "ged" => app.tools.open_ged(None, Default::default()),
            w => {
                use crate::tools::Win::*;
                let x = match w {
                    "rotation" => Rotation,
                    "plane" => Plane,
                    "angle" => Angle,
                    "inclination" => Inclination,
                    "vgp" => Vgp,
                    "records" => Records,
                    _ => About,
                };
                app.tools.open(x);
            }
        },
        "close" => {
            app.tools.open.clear();
            app.tools.settings = None;
            app.tools.ged = None;
            app.info = None;
        }
        "shot" => {
            let slot: Arc<Mutex<Option<Arc<egui::ColorImage>>>> = Default::default();
            let s2 = slot.clone();
            ctx.request_screenshot(move |img| *s2.lock().unwrap() = Some(img));
            app.script.shot = Some((arg.to_string(), slot));
        }
        "quit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        _ => eprintln!("unknown script command {cmd}"),
    }
}
