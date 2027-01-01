//! The quick look at a file (Space), and what there is to know about it beside the list.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::*;
use gpui_kit::*;
use parking_lot::Mutex;
use vynk_core::disk::Space;
use vynk_core::film::{Film, Frame, Told};
use vynk_core::archive::ZipError;
use vynk_core::pdf::Pdf;
use vynk_core::session::Row;
use vynk_core::code::{self, Part};
use vynk_core::packed::{self, Leaf};
use vynk_core::{away, details, preview};

use crate::draw::{Seen, button, cross, cut_off, link, row};
use crate::engine::{self, Res, engine};
use crate::look::{face, c, file_icon, icon, is_light};
use crate::paths::ext;
use crate::shell::*;
use crate::words::{count, items, size, t, tf, tn, told, when};

pub enum Content {
    Loading,
    Text { lines: Arc<Vec<SharedString>>, parts: Arc<Vec<code::Line>>, more: bool, list: ListState },
    /// What is in an archive, the number of its files and their size, unless only a part was read.
    Archive { tree: Arc<Vec<Leaf>>, sum: Option<(usize, u64)>, more: bool, list: ListState },
    /// Why there is nothing to see.
    Said(String),
    Picture(ImageSource),
    Pdf { doc: Arc<Pdf>, pages: Vec<Option<Arc<Image>>>, asked: Vec<bool>, list: ListState },
    Film { film: Film, sound: bool },
    /// The file's icon: there is nothing to see of what is in it.
    Icon(Option<Arc<Image>>),
}
pub struct Peek {
    pub row: Row,
    pub pane: u32,
    pub content: Content,
    /// Tells apart what comes back late for a file that is no longer looked at.
    number: u32,
    frame: Option<Arc<RenderImage>>,
}

/// What was read of a file, away from the window.
enum Read {
    Text(Vec<SharedString>, Vec<code::Line>, bool),
    Archive(Vec<Leaf>, Option<(usize, u64)>, bool),
    Said(String),
    Png(Vec<u8>),
    File(PathBuf),
    Pdf(Pdf),
    Film(PathBuf, bool),
    Icon(Option<Vec<u8>>),
}

/// The most lines shown of an archive.
const LINES: usize = 5000;

fn read(path: PathBuf, dir: bool) -> Res<Read> {
    let path = if away::within(&path) && !dir { away::look(&path, &mut |_, _| true).map_err(|e| e.to_string())? } else { path };
    let seen = |p: &Path| preview::picture(p, 1400, false).ok().map(Read::Png);
    let sign = |p: &Path| Read::Icon(preview::picture(p, 128, true).ok());
    if dir {
        return Ok(sign(&path));
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if packed::is_archive(&name) {
        return Ok(match packed::glance(&path, Duration::from_secs(2)) {
            Ok((a, cut)) => {
                let tree = a.tree(LINES + 1);
                let more = cut || tree.len() > LINES;
                Read::Archive(tree.into_iter().take(LINES).collect(), (!cut).then(|| a.sum()), more)
            }
            Err(ZipError::Locked) => Read::Said("This archive has a password.".into()),
            Err(e) => Read::Said(e.to_string()),
        });
    }
    Ok(match ext(&path.to_string_lossy()).as_str() {
        // these may move, or are drawn at any size
        "gif" | "svg" => Read::File(path),
        "png" | "jpg" | "jpeg" | "jfif" | "webp" | "bmp" | "avif" | "ico" | "tif" | "tiff" | "heic" | "heif" => seen(&path).unwrap_or(Read::File(path)),
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "wmv" | "3gp" => Read::Film(path, false),
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "wma" | "ogg" | "opus" => Read::Film(path, true),
        "pdf" => match Pdf::open(&path) {
            Ok(p) if !p.pages.is_empty() => Read::Pdf(p),
            _ => sign(&path),
        },
        _ => match preview::text(&path, 256 << 10) {
            Ok(Some((text, more))) => {
                let lines: Vec<SharedString> = text.lines().map(|l| SharedString::from(l.replace('\t', "    "))).collect();
                let parts = code::colour(&name, lines.iter().map(|l| l.as_ref())).unwrap_or_default();
                Read::Text(lines, parts, more)
            }
            _ => seen(&path).unwrap_or_else(|| sign(&path)),
        },
    })
}

type Cx<'a> = Context<'a, Shell>;

impl Shell {
    /// Opens or closes the quick look.
    pub fn preview(&mut self, window: &mut Window, cx: &mut Cx) {
        if self.peek.is_some() {
            return self.close_peek(window, cx);
        }
        let p = self.pane();
        let Some(r) = p.focused() else { return };
        if p.away() && !p.is_bin() {
            if r.dir {
                return;
            }
            // it has to be brought here first, and may have a password
            return self.fetched(vec![r.id], true, act(move |s, w, cx| s.show_peek(r.clone(), w, cx)), window, cx);
        }
        self.show_peek(r, window, cx);
    }
    pub fn close_peek(&mut self, window: &mut Window, cx: &mut Cx) {
        if let Some(old) = self.peek.take().and_then(|p| p.frame) {
            let _ = window.drop_image(old);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }
    /// The item with the focus is another one now.
    pub fn follow(&mut self, window: &mut Window, cx: &mut Cx) {
        if let Some(k) = &self.peek
            && k.pane == self.pane().id
            && let Some(r) = self.pane().focused()
            && (r.id, r.modified) != (k.row.id, k.row.modified)
            && !(self.pane().away() && !self.pane().is_bin())
        {
            self.show_peek(r, window, cx);
        }
        self.learn(window, cx);
        self.set_columns(window, cx);
    }
    fn show_peek(&mut self, r: Row, window: &mut Window, cx: &mut Cx) {
        let p = self.pane();
        let (number, pane, s, id, dir) = (engine::number(), p.id, p.session.clone(), r.id, r.dir);
        // the last picture stays until the new one is there
        let (content, frame) = match self.peek.take() {
            Some(k) if !matches!(k.content, Content::Film { .. }) => (k.content, None),
            k => (Content::Loading, k.and_then(|k| k.frame)),
        };
        if let Some(old) = frame {
            let _ = window.drop_image(old);
        }
        self.peek = Some(Peek { row: r, pane, content, number, frame: None });
        cx.notify();
        self.run(window, cx, move || {
            let path = s.paths(&[id]).and_then(|mut p| p.pop()).ok_or_else(String::new)?;
            read(path, dir)
        }, move |s, r, w, cx| {
            if s.peek.as_ref().is_some_and(|k| k.number == number) {
                let content = s.content(r.unwrap_or(Read::Icon(None)), number, w, cx);
                if let Some(k) = &mut s.peek {
                    k.content = content;
                }
            }
        });
    }
    fn content(&mut self, r: Read, number: u32, window: &mut Window, cx: &mut Cx) -> Content {
        let png = |b| Arc::new(Image::from_bytes(ImageFormat::Png, b));
        match r {
            Read::Said(s) => Content::Said(told(&s)),
            Read::Archive(tree, sum, more) => {
                let list = ListState::new(tree.len(), ListAlignment::Top, px(600.));
                Content::Archive { tree: Arc::new(tree), sum, more, list }
            }
            Read::Text(lines, parts, more) => {
                let list = ListState::new(lines.len(), ListAlignment::Top, px(600.));
                Content::Text { lines: Arc::new(lines), parts: Arc::new(parts), more, list }
            }
            Read::Png(b) => Content::Picture(png(b).into()),
            Read::File(p) => Content::Picture(p.into()),
            Read::Icon(b) => Content::Icon(b.map(png)),
            Read::Pdf(doc) => {
                let n = doc.pages.len();
                Content::Pdf { doc: Arc::new(doc), pages: vec![None; n], asked: vec![false; n], list: ListState::new(n, ListAlignment::Top, px(900.)) }
            }
            Read::Film(path, sound) => {
                let (tell, mut told) = futures::channel::mpsc::unbounded();
                let next: Arc<Mutex<Option<Frame>>> = Arc::default();
                let slot = next.clone();
                let film = Film::play(&path, move |n| match n {
                    // only the newest picture counts; when one still waits, the window has been told already
                    Told::Frame(f) => {
                        if slot.lock().replace(f).is_none() {
                            let _ = tell.unbounded_send(true);
                        }
                    }
                    Told::Failed => _ = tell.unbounded_send(false),
                });
                let Ok(film) = film else { return Content::Icon(None) };
                cx.spawn_in(window, async move |this, cx| {
                    while let Some(good) = told.next().await {
                        let frame = next.lock().take();
                        let on = this.update_in(cx, |s, w, cx| {
                            let Some(k) = s.peek.as_mut().filter(|k| k.number == number) else { return false };
                            if !good {
                                k.content = Content::Icon(None);
                            } else if let Some(i) = frame.and_then(|f| image::RgbaImage::from_raw(f.width, f.height, f.pixels)) {
                                let new = Arc::new(RenderImage::new(vec![image::Frame::new(i)]));
                                if let Some(old) = k.frame.replace(new) {
                                    let _ = w.drop_image(old);
                                }
                            }
                            cx.notify();
                            true
                        });
                        if !on.unwrap_or(false) {
                            return;
                        }
                    }
                })
                .detach();
                // sound has no pictures that would move the clock
                cx.spawn_in(window, async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(250)).await;
                        let on = this.update(cx, |s, cx| {
                            cx.notify();
                            s.peek.as_ref().is_some_and(|k| k.number == number)
                        });
                        if !on.unwrap_or(false) {
                            return;
                        }
                    }
                })
                .detach();
                Content::Film { film, sound }
            }
        }
    }
    fn page(&mut self, n: usize, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let Some(Peek { content: Content::Pdf { doc, pages, asked, .. }, number, .. }) = &mut self.peek else { return div().into_any_element() };
        let (w, h) = doc.pages[n];
        let (wide, tall) = (760., 760. * h / w.max(1.));
        let there = pages[n].clone();
        if there.is_none() && !std::mem::replace(&mut asked[n], true) {
            let (doc, number) = (doc.clone(), *number);
            let points = (wide * window.scale_factor()) as u32;
            self.run(window, cx, move || doc.page(n, points), move |s, r, _, _| {
                if let (Some(Peek { content: Content::Pdf { pages, .. }, number: now, .. }), Ok(b)) = (&mut s.peek, r)
                    && *now == number
                {
                    pages[n] = Some(Arc::new(Image::from_bytes(ImageFormat::Png, b)));
                }
            });
        }
        div().w_full().flex().justify_center().pb(px(12.)).child(div().w(px(wide)).h(px(tall)).bg(white()).children(there.map(|i| img(i).size_full()))).into_any_element()
    }

    pub fn draw_peek(&self, k: &Peek, window: &Window, cx: &Cx) -> impl IntoElement {
        let col = c();
        let r = &k.row;
        let about = [if r.dir { t("Folder") } else { size(r.size) }, when(r.modified)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
        let head = row()
            .h(px(48.))
            .flex_none()
            .px(px(16.))
            .gap(px(12.))
            .border_b_1()
            .border_color(col.line)
            .child(cut_off(div()).font_weight(FontWeight::SEMIBOLD).child(face(r.name.clone())))
            .child(div().flex_1().whitespace_nowrap().text_color(col.soft).child(about))
            .child(button("open-peeked", t("Open"), false).press(cx.listener(|s, _, w, cx| if let Some(r) = s.pane().focused() { s.open_row(&r, w, cx) })))
            .child(cross("close-peek", t("Close (Space)")).press(cx.listener(|s, _, w, cx| s.close_peek(w, cx))));
        let stage = || div().flex_1().min_h_0().flex().flex_col().items_center().justify_center().p(px(16.)).gap(px(12.));
        let body = match &k.content {
            Content::Loading => stage().into_any_element(),
            Content::Said(s) => stage().child(file_icon(&r.name, r.dir, 96.)).child(div().id("peek-said").role(Role::Label).aria_label(s.clone()).text_color(col.soft).child(face(s.clone())).seen()).into_any_element(),
            Content::Archive { tree, sum, more, list } => {
                let (l, more, n) = (tree.clone(), *more, tree.len());
                let all = l.iter().take(400).map(|x| format!("{}{}", "  ".repeat(x.deep.min(DEEP)), x.name)).collect::<Vec<_>>().join("\n");
                let sum = sum.map(|(files, bytes)| format!("{}, {}", tn(files, "{0} file", "{0} files"), size(bytes)));
                div()
                    .id("peeked-archive")
                    .role(Role::Document)
                    .aria_label(all)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .p(px(16.))
                    .children(sum.map(|s| div().id("peek-sum").role(Role::Label).aria_label(s.clone()).flex_none().pb(px(10.)).text_color(col.soft).child(face(s)).seen()))
                    .child(div().flex_1().min_h_0().child(list_of(list, move |i| {
                        let x = &l[i];
                        let d = row().w_full().h(px(28.)).gap(px(10.)).pl(px(20. * x.deep.min(DEEP) as f32)).pr(px(16.)).child(file_icon(&x.name, x.dir, 17.)).child(cut_off(div()).flex_1().child(x.name.clone())).when(!x.dir, |d| d.child(div().flex_none().text_color(c().soft).child(size(x.size))));
                        if more && i + 1 == n { div().child(d).child(only_start()).into_any_element() } else { d.into_any_element() }
                    })))
                    .vertical_scrollbar(list)
                    .seen()
            }
            Content::Text { lines, parts, more, list } => {
                let (l, parts, more) = (lines.clone(), parts.clone(), *more);
                if lines.is_empty() {
                    stage().text_color(col.soft).child(face(t("This file is empty."))).into_any_element()
                } else {
                    let all = l.iter().take(400).map(|x| x.as_ref()).collect::<Vec<_>>().join("\n");
                    let n = l.len();
                    div()
                        .id("peeked-text")
                        .role(Role::Document)
                        .aria_label(all)
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .p(px(16.))
                        .font_family("Consolas")
                        .text_size(px(13.))
                        .child(list_of(list, move |i| {
                            let text = l[i].clone();
                            let d = div().w_full().min_h(px(18.)).map(|d| match parts.get(i).filter(|p| !p.is_empty()) {
                                Some(p) => d.child(StyledText::new(text).with_highlights(p.iter().map(|(r, p)| (r.clone(), HighlightStyle::color(part_colour(*p).into()))))),
                                None => d.child(text),
                            });
                            if more && i + 1 == n { d.child(only_start()) } else { d }.into_any_element()
                        }))
                        .vertical_scrollbar(list)
                        .seen()
                }
            }
            Content::Picture(i) => stage().child(img(i.clone()).max_w_full().max_h_full().object_fit(ObjectFit::ScaleDown)).into_any_element(),
            Content::Pdf { list, .. } => {
                let shell = cx.entity();
                div().relative().flex_1().min_h_0().p(px(12.)).bg(col.line).child(gpui_kit::list(list.clone(), move |i, w, cx| shell.update(cx, |s, cx| s.page(i, w, cx))).size_full()).vertical_scrollbar(list).into_any_element()
            }
            Content::Film { film, sound } => {
                let (at, all) = film.at();
                let part = if all.is_zero() { 0.0 } else { at.as_secs_f32() / all.as_secs_f32() };
                let clock = |d: Duration| format!("{}:{:02}", d.as_secs() / 60, d.as_secs() % 60);
                let playing = film.playing();
                stage()
                    .child(div().flex_1().min_h_0().w_full().flex().items_center().justify_center().map(|d| match &k.frame {
                        Some(f) => d.child(img(f.clone()).max_w_full().max_h_full().object_fit(ObjectFit::Contain)),
                        None if *sound => d.child(icon("music", 96., col.accent)),
                        None => d,
                    }))
                    .child(
                        row().w_full().gap(px(12.))
                            .child(div().id("play").role(Role::Button).aria_label(t(if playing { "Pause" } else { "Play" })).size(px(32.)).flex().items_center().justify_center().rounded(px(7.)).hover(|d| d.bg(c().hover)).child(icon(if playing { "pause" } else { "play" }, 18., col.text)).press(cx.listener(|s, _, _, cx| {
                                if let Some(Peek { content: Content::Film { film, .. }, .. }) = &s.peek {
                                    film.toggle();
                                }
                                cx.notify();
                            })))
                            .child(track(part, cx))
                            .child(div().id("clock").role(Role::Timer).aria_label(format!("{} / {}", clock(at), clock(all))).text_color(col.soft).child(face(format!("{} / {}", clock(at), clock(all)))).seen()),
                    )
                    .into_any_element()
            }
            Content::Icon(i) => stage()
                .child(match i {
                    Some(i) => img(i.clone()).size(px(96.)).into_any_element(),
                    None => file_icon(&r.name, r.dir, 96.).into_any_element(),
                })
                .when(!r.dir, |d| d.child(div().text_color(col.soft).child(face(t("There's no preview for this kind of file.")))))
                .into_any_element(),
        };
        let room = window.viewport_size();
        deferred(
            div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(black().opacity(0.5)).on_mouse_down(MouseButton::Left, cx.listener(|s, _, w, cx| s.close_peek(w, cx))).child(
                div().id("peek").role(Role::Dialog).aria_label(tf("Preview of {0}", &[&r.name])).w((room.width * 0.82).min(px(1100.))).h(room.height * 0.86).flex().flex_col().overflow_hidden().rounded(px(12.)).border_1().border_color(col.line).bg(col.panel).shadow_lg().occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(head).child(body).seen(),
            ),
        )
        .with_priority(1)
    }

    // -------------------------------------------------------------- details
    /// Finds out more about the one chosen item, for the place beside the list.
    fn learn(&mut self, window: &Window, cx: &mut Cx) {
        let p = self.pane();
        let one = p.one();
        let key = one.as_ref().map(|r| format!("{}/{}/{}/{}", p.id, r.id, r.modified, r.name)).unwrap_or_default();
        if !self.store.details || key == self.facts.key {
            return;
        }
        let (s, id, skip) = (p.session.clone(), one.as_ref().map_or(0, |r| r.id), one.is_none() || p.away() || p.is_bin());
        if let Some(job) = self.facts.job.take() {
            engine().cancel(job);
        }
        self.facts = Facts { key: key.clone(), ..Default::default() };
        if skip {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            // not for every item that is only passed by with the arrow keys
            cx.background_executor().timer(Duration::from_millis(120)).await;
            let _ = this.update_in(cx, |me, w, cx| {
                if me.facts.key != key {
                    return;
                }
                me.run(w, cx, move || engine::chosen(&s, &[id]).map(|mut p| details::details(&p.remove(0))), move |me, r, _, _| {
                    if let Ok(d) = r
                        && me.facts.key == key
                    {
                        me.facts.known = Some(d);
                    }
                });
            });
        })
        .detach();
    }
    /// Folders are added up only when asked for: it can take a while.
    fn add_up(&mut self, window: &Window, cx: &mut Cx) {
        let (s, ids, key, job) = (self.pane().session.clone(), self.pane().chosen(), self.facts.key.clone(), engine::number());
        self.facts.job = Some(job);
        self.run(window, cx, move || engine().job(job, |step| -> Res<Option<(u64, u64)>> {
            let (mut size, mut files) = (0, 0);
            for p in engine::chosen(&s, &ids)? {
                let meta = std::fs::symlink_metadata(vynk_core::paths::verbatim(&p)).map_err(|e| e.to_string())?;
                if meta.is_dir() {
                    let before = files;
                    let Some(v) = Space::read(&p, &|n| step(before + n, 0)).and_then(|s| s.view(0)) else { return Ok(None) };
                    (size, files) = (size + v.size, files + u64::from(v.files));
                } else {
                    (size, files) = (size + meta.len(), files + 1);
                }
            }
            Ok(Some((size, files)))
        }), move |me, r, _, cx| {
            if me.facts.key == key {
                me.facts.job = None;
                match r {
                    Ok(sum) => me.facts.sum = sum,
                    Err(e) => me.say(e, false, cx),
                }
            }
        });
    }
    pub fn draw_details(&mut self, cx: &Cx) -> AnyElement {
        let k = c();
        let p = self.pane();
        let (n, one, path, plain) = (p.ids.len(), p.one(), p.path().to_string(), p.away() && !p.is_bin());
        let side = div().id("details").role(Role::Complementary).aria_label(t("Details")).w(px(248.)).flex_none().h_full().p(px(16.)).overflow_y_scroll().border_l_1().border_color(k.line);
        if n == 0 {
            return side.text_color(k.soft).child(face(t("Choose a file to see more about it."))).into_any_element();
        }
        let mut facts: Vec<(String, AnyElement)> = Vec::new();
        let text = |s: String| div().id(SharedString::from(s.clone())).role(Role::Label).aria_label(s.clone()).child(s).seen();
        if let Some(r) = one.as_ref().filter(|r| !r.dir) {
            facts.push((t("Size"), text(size(r.size))));
        } else if !plain {
            facts.push((t("Size"), match (self.facts.sum, self.facts.job) {
                (Some((bytes, files)), _) => text(format!("{} {}", size(bytes), tn(files as usize, "in {0} file", "in {0} files"))),
                (_, Some(job)) => {
                    let done = self.steps.get(&job).copied().unwrap_or(0);
                    text(tf("Adding up… {0}", &[&if done > 0 { count(done as usize) } else { String::new() }]))
                }
                _ => link("add-up", t("Add it up")).press(cx.listener(|s, _, w, cx| {
                    s.add_up(w, cx);
                    cx.notify();
                })),
            }));
        }
        if let Some(d) = one.as_ref().map(|r| when(r.modified)).filter(|d| !d.is_empty()) {
            facts.push((t("Changed"), text(d)));
        }
        if let Some(f) = self.facts.known.as_ref().filter(|_| one.is_some()) {
            if let Some(d) = f.created.map(when).filter(|d| !d.is_empty()) {
                facts.push((t("Created"), text(d)));
            }
            facts.extend(f.facts.iter().map(|(n, v)| (t(n), text(v.clone()))));
        }
        let name = one.as_ref().map_or_else(|| items(n), |r| r.name.clone());
        let picture = one.map(|r| div().h(px(180.)).flex().items_center().justify_center().child(self.big(&path, plain, &r)));
        side.children(picture)
            .child(div().my(px(10.)).font_weight(FontWeight::SEMIBOLD).child(face(name)))
            .children(facts.into_iter().map(|(n, v)| div().mt(px(8.)).child(div().text_size(px(11.)).text_color(k.soft).child(face(n))).child(v)))
            .into_any_element()
    }
}

/// Folders deeper than this aren't set in any further.
const DEEP: usize = 12;

fn only_start() -> Div {
    div().mt(px(14.)).text_color(c().soft).child(face(t("\n\n… Only the beginning is shown.").trim().to_string()))
}
fn part_colour(p: Part) -> Rgba {
    let of = |dark, light| rgb(if is_light() { light } else { dark });
    match p {
        Part::Comment => c().soft,
        Part::Word => c().accent,
        Part::Text => of(0x4cc38a, 0x18794e),
        Part::Number => of(0xb197fc, 0x6a3fc4),
        Part::Name => of(0x74b0ff, 0x1f5fb8),
    }
}

fn list_of(state: &ListState, f: impl Fn(usize) -> AnyElement + 'static) -> impl IntoElement {
    gpui_kit::list(state.clone(), move |i, _, _| f(i)).size_full()
}

/// The line of a film; a press on it goes there.
fn track(part: f32, cx: &Cx) -> impl IntoElement {
    let shell = cx.weak_entity();
    let place: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>> = Default::default();
    let seen = place.clone();
    div()
        .id("track")
        .flex_1()
        .h(px(20.))
        .flex()
        .items_center()
        .relative()
        .child(canvas(move |b, _, _| seen.set(b), |_, _, _, _| {}).absolute().size_full())
        .child(div().w_full().h(px(5.)).rounded(px(3.)).bg(c().line).child(div().h_full().rounded(px(3.)).w(relative(part)).bg(c().accent)))
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
            let b = place.get();
            let to = ((e.position.x - b.origin.x) / b.size.width).clamp(0.0, 1.0);
            let _ = shell.update(cx, |s, cx| {
                if let Some(Peek { content: Content::Film { film, .. }, .. }) = &s.peek {
                    film.seek(film.at().1.mul_f32(to));
                }
                cx.notify();
            });
        })
}
