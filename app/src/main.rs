//! VynK Files in a window of its own, drawn straight to the graphics card with GPUI.
#![windows_subsystem = "windows"]
#![recursion_limit = "256"]
extern crate gpui_kit as gpui;

mod columns;
mod draw;
mod engine;
mod keys;
mod lines;
mod look;
mod moved;
mod one;
mod paths;
mod peek;
mod sheets;
mod sheetviews;
mod shell;
mod store;
mod words;

use futures::StreamExt;
use gpui_kit::prelude::*;
use gpui_kit::*;
use vynk_core::{away, paths as real, places};

use engine::News;
use shell::Shell;
use store::Kept;

/// The windows that are open, the oldest first.
struct Windows(Vec<(AnyWindowHandle, WeakEntity<Shell>)>);
impl Global for Windows {}

/// What Windows hands over when a folder is to be opened: a folder, or a file to show.
fn asked_for(args: &[String]) -> Option<String> {
    let path = real::parse(args.iter().find(|a| !a.starts_with("--"))?)?;
    let folder = away::is_place(&path) || path.is_dir();
    Some(if folder { path } else { path.parent()?.into() }.to_string_lossy().into_owned())
}

/// Opens a window with these tabs, or with those of the last time.
pub fn open_window(tabs: Option<Vec<Kept>>, first: Vec<String>, at: Option<Point<Pixels>>, cx: &mut App) {
    let mut store = store::Store::read();
    store.second = !cx.global::<Windows>().0.is_empty();
    let size = size(px(1180.), px(760.));
    let bounds = at.map_or_else(|| Bounds::centered(None, size, cx), |origin| Bounds { origin, size });
    let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), window_min_size: Some(gpui_kit::size(px(640.), px(420.))), titlebar: Some(TitlebarOptions { title: Some("VynK Files".into()), ..Default::default() }), ..Default::default() };
    gpui_kit::open_window(options, cx, |w, cx| {
        let shell = cx.new(|cx| Shell::new(tabs, first, store, w, cx));
        let entry = (w.window_handle(), shell.downgrade());
        cx.global_mut::<Windows>().0.push(entry);
        shell
    })
    .detach_and_log_err(cx);
}

/// Tells the windows what is new. Some of it is only for the one in front.
fn tell(n: News, cx: &mut App) {
    let mut all: Vec<_> = cx.global::<Windows>().0.clone();
    if !matches!(n, News::Status(_) | News::Step { .. } | News::Picture(..) | News::Over(_) | News::Pausable(_)) {
        let front = cx.active_window().and_then(|a| all.iter().position(|w| w.0 == a)).unwrap_or(0);
        all = all.into_iter().skip(front).take(1).collect();
    }
    for (window, shell) in all {
        let n = n.clone();
        let _ = window.update(cx, |_, w, cx| shell.update(cx, |s, cx| s.heard(n, w, cx)));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // the part that understands files by meaning runs on its own, so that its memory is given back
    if args.first().is_some_and(|a| a == "--helper") {
        return vynk_core::brain::serve(std::path::Path::new(args.get(1).map_or("", String::as_str)));
    }
    let first = asked_for(&args);
    // when trying things out, each one is on its own
    let one = if places::practice().is_none() || std::env::var_os("VYNK_ONE").is_some() {
        match one::first(first.as_deref().unwrap_or_default()) {
            Some(o) => Some(o),
            None => return,
        }
    } else {
        None
    };
    let store = store::Store::read();
    words::start(args.iter().find_map(|a| a.strip_prefix("--lang=")).unwrap_or(&store.language));
    let (news, mut heard) = futures::channel::mpsc::unbounded();
    engine::Engine::start(news, store.check);
    if let Some(o) = one {
        o.listen();
    }
    gpui_kit::application().with_assets(look::Pictures).run(move |cx| {
        gpui_kit::init(cx);
        if let Err(e) = cx.text_system().add_fonts(vec![include_bytes!("../res/outfit.ttf").as_slice().into()]) {
            eprintln!("the heading font: {e}");
        }
        cx.set_global(Windows(Vec::new()));
        cx.on_window_closed(|cx, id| {
            cx.global_mut::<Windows>().0.retain(|w| w.0.window_id() != id);
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            while let Some(n) = heard.next().await {
                cx.update(|cx| tell(n, cx));
            }
        })
        .detach();
        open_window(None, first.into_iter().collect(), None, cx);
    });
}
