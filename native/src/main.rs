//! VynK Files, drawn straight to the graphics card with GPUI.
#![windows_subsystem = "windows"]
extern crate gpui_kit as gpui;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use vynk_core::places::{self, Place};
use vynk_core::session::Session;
use vynk_core::view::ViewSpec;

const BG: u32 = 0x000000;
const PANEL: u32 = 0x0d0c0b;
const TEXT: u32 = 0xf6f1ec;
const SOFT: u32 = 0xa89c92;
const HOVER: u32 = 0x1e1916;
const SEL: u32 = 0x45230a;
const ACCENT: u32 = 0xff7a1a;

struct Files {
    session: Arc<Session>,
    places: Vec<Place>,
    path: PathBuf,
    count: usize,
    loading: bool,
    selected: Option<u32>,
    scroll: UniformListScrollHandle,
}

fn size(n: u64) -> String {
    let (mut v, mut unit) = (n as f64, 0);
    while v >= 1000.0 && unit < 4 {
        v /= 1024.0;
        unit += 1;
    }
    let unit = ["bytes", "KB", "MB", "GB", "TB"][unit];
    if v < 10.0 && unit != "bytes" { format!("{v:.1} {unit}") } else { format!("{v:.0} {unit}") }
}

impl Files {
    fn new(first: PathBuf, cx: &mut Context<Self>) -> Self {
        // the engine tells from its own threads; the window looks when it is woken
        let (told, news) = std::sync::mpsc::channel::<()>();
        let news = Arc::new(std::sync::Mutex::new(news));
        let session = Session::new(1, Arc::new(move |_| _ = told.send(())));
        cx.spawn(async move |this, cx| {
            loop {
                let news = news.clone();
                let more = cx.background_executor().spawn(async move { news.lock().is_ok_and(|n| n.recv().is_ok()) }).await;
                let there = this.update(cx, |this, cx| {
                    let s = this.session.status();
                    (this.count, this.loading) = (s.count, s.loading);
                    cx.notify();
                });
                if !more || there.is_err() {
                    return;
                }
            }
        })
        .detach();
        let mut me = Self { session, places: places::places(), path: PathBuf::new(), count: 0, loading: false, selected: None, scroll: UniformListScrollHandle::new() };
        me.open(&first, cx);
        me
    }

    fn open(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.path = path.to_path_buf();
        self.selected = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        let (session, path) = (self.session.clone(), self.path.clone());
        std::thread::spawn(move || session.open(&path, ViewSpec::default()));
        cx.notify();
    }
}

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = div().w(px(208.)).p_2().flex().flex_col().children(self.places.iter().enumerate().map(|(n, p)| {
            let (path, on) = (p.path.clone(), p.path == self.path);
            div()
                .id(("place", n))
                .h(px(32.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .when(on, |d| d.bg(rgb(SEL)).text_color(rgb(ACCENT)))
                .hover(|d| d.bg(rgb(HOVER)))
                .child(p.name.clone())
                .on_click(cx.listener(move |this, _, _, cx| this.open(&path, cx)))
        }));
        let list = uniform_list(
            "files",
            self.count,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                this.session
                    .rows(range.start, range.end)
                    .rows
                    .into_iter()
                    .map(|r| {
                        let (id, dir, to) = (r.id, r.dir, this.path.join(&r.name));
                        div()
                            .id(("row", id as usize))
                            .h(px(30.))
                            .px_3()
                            .flex()
                            .items_center()
                            .when(this.selected == Some(id), |d| d.bg(rgb(SEL)))
                            .hover(|d| d.bg(rgb(HOVER)))
                            .child(div().flex_1().overflow_hidden().whitespace_nowrap().when(dir, |d| d.text_color(rgb(ACCENT))).child(r.name))
                            .child(div().w(px(90.)).text_right().text_color(rgb(SOFT)).child(if dir { String::new() } else { size(r.size) }))
                            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                                if e.click_count() == 2 && dir {
                                    this.open(&to, cx);
                                } else {
                                    this.selected = Some(id);
                                    cx.notify();
                                }
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1();
        let up = self.path.parent().map(Path::to_path_buf);
        div()
            .size_full()
            .flex()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(13.))
            .font_family("Segoe UI")
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded_tl(px(10.))
                    .bg(rgb(PANEL))
                    .child(
                        div()
                            .h(px(44.))
                            .px_3()
                            .gap_3()
                            .flex()
                            .items_center()
                            .child(div().id("up").px_2().rounded(px(7.)).hover(|d| d.bg(rgb(HOVER))).child("Up").on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(p) = &up {
                                    this.open(p, cx);
                                }
                            })))
                            .child(self.path.to_string_lossy().into_owned()),
                    )
                    .child(list)
                    .child(div().h(px(28.)).px_3().flex().items_center().text_color(rgb(SOFT)).child(if let Some(e) = self.session.status().error { e } else if self.loading { format!("Reading… {}", self.count) } else { format!("{} items", self.count) })),
            )
    }
}

fn main() {
    let first = std::env::args_os().nth(1).map(PathBuf::from).or_else(|| places::places().into_iter().next().map(|p| p.path)).unwrap_or_else(|| r"C:\".into());
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let options = WindowOptions { titlebar: Some(TitlebarOptions { title: Some("VynK Files".into()), ..Default::default() }), ..Default::default() };
        gpui_kit::open_window(options, cx, |_, cx| cx.new(|cx| Files::new(first, cx))).detach_and_log_err(cx);
    });
}
