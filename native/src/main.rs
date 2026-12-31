//! VynK Files in a window of its own, drawn straight to the graphics card with GPUI.
#![windows_subsystem = "windows"]
extern crate gpui_kit as gpui;

mod columns;
mod draw;
mod engine;
mod keys;
mod lines;
mod look;
mod paths;
mod peek;
mod shell;
mod store;
mod words;

use gpui_kit::prelude::*;
use gpui_kit::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // the part that understands files by meaning runs on its own, so that its memory is given back
    if args.first().is_some_and(|a| a == "--helper") {
        return vynk_core::brain::serve(std::path::Path::new(args.get(1).map_or("", String::as_str)));
    }
    let store = store::Store::read();
    let lang = args.iter().find_map(|a| a.strip_prefix("--lang=")).unwrap_or(&store.language);
    words::start(lang);
    let first = args.iter().filter(|a| !a.starts_with("--")).map(|a| vynk_core::paths::resolve("", a).map_or_else(|| a.clone(), |p| p.to_string_lossy().into_owned())).collect();
    let (tell, news) = futures::channel::mpsc::unbounded();
    engine::Engine::start(tell);
    gpui_kit::application().with_assets(look::Pictures).run(move |cx| {
        gpui_kit::init(cx);
        look::set_light(store.light, cx);
        if let Err(e) = cx.text_system().add_fonts(vec![include_bytes!("../res/outfit.ttf").as_slice().into()]) {
            eprintln!("the heading font: {e}");
        }
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(1180.), px(760.)), cx);
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), window_min_size: Some(size(px(640.), px(420.))), titlebar: Some(TitlebarOptions { title: Some("VynK Files".into()), ..Default::default() }), ..Default::default() };
        gpui_kit::open_window(options, cx, |w, cx| cx.new(|cx| shell::Shell::new(first, store, news, w, cx))).detach_and_log_err(cx);
    });
}
