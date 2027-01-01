//! How the screens of `sheets.rs` look.
use std::path::Path;

use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::*;
use gpui_kit::*;
use vynk_core::disk::{Block, KindRow};
use vynk_core::nearby::Question;
use vynk_core::rules::{FolderRule, Then, When};

use crate::draw::{Seen, button, cross, cut_off, link, row};
use crate::engine::engine;
use crate::keys;
use crate::look::{c, face, far, file_icon, flow, icon, kind_colour, letters, on_kind};
use crate::paths::*;
use crate::sheets::*;
use crate::shell::*;
use crate::words::{rtl, count, items, languages, size, t, tf, tn, told, when};

type Cx<'a> = Context<'a, Shell>;

pub const KINDS: [(&str, &str); 9] = [
    ("video", "Videos"), ("picture", "Pictures"), ("music", "Music and sound"), ("document", "Documents"), ("archive", "Zip files and disc images"), ("code", "Code and web files"), ("data", "App and game data"), ("app", "Apps and Windows files"), ("other", "Everything else"),
];
const RULE_KINDS: [(&str, &str); 9] = [("document", "Documents"), ("picture", "Pictures"), ("video", "Videos"), ("music", "Music"), ("archive", "Archives"), ("app", "Programs"), ("code", "Code"), ("data", "Data"), ("other", "Everything else")];
const CONDITIONS: [(&str, &str); 8] = [("ending", "Ending is"), ("name", "Name contains"), ("kind", "Kind is"), ("larger", "Larger than (MB)"), ("smaller", "Smaller than (MB)"), ("older", "Older than (days)"), ("newer", "Newer than (days)"), ("any", "Every file")];
const SUBS: [(&str, &str); 5] = [("", "Straight into it"), ("{kind}", "Into a folder for each kind"), ("{ending}", "Into a folder for each ending"), ("{year}", "Into a folder for each year"), ("{year}\\{month}", "Into a folder for each month")];

fn named(list: &[(&str, &str)], key: &str) -> String {
    list.iter().find(|x| x.0 == key).map_or_else(|| key.to_string(), |x| t(x.1))
}
fn share(part: u64, all: u64) -> String {
    let p = part as f64 / all.max(1) as f64 * 100.0;
    if p < 1.0 { "< 1%".into() } else { format!("{}%", p.round()) }
}
fn files(n: u32) -> String {
    tn(n as usize, "{0} file", "{0} files")
}

/// Can be reached with the Tab key, and shows it.
fn tabbed(d: Stateful<Div>) -> Stateful<Div> {
    d.focusable().tab_index(0).border_1().focus_visible(|d| d.border_color(c().text))
}
fn plain(id: impl Into<ElementId>, name: String, can: bool) -> Stateful<Div> {
    tabbed(button(id, name, false)).flex_none().border_color(c().line).when(!can, |d| d.opacity(0.4))
}
fn main(id: impl Into<ElementId>, name: String, can: bool) -> Stateful<Div> {
    tabbed(button(id, name, true)).flex_none().border_color(transparent_black()).when(!can, |d| d.opacity(0.4))
}
fn text(s: impl Into<SharedString>) -> Div {
    flow(&s.into()).text_color(c().soft)
}
/// Words that the tests and screen readers find.
fn said(id: impl Into<ElementId>, s: String, bad: bool) -> AnyElement {
    let k = c();
    div().id(id).role(Role::Status).aria_label(s.clone()).text_color(if bad { k.warn } else { k.soft }).child(flow(&s)).seen()
}
/// A square to tick.
fn check(id: impl Into<ElementId>, name: String, on: bool) -> Stateful<Div> {
    let k = c();
    tabbed(div().id(id)).role(Role::CheckBox).aria_label(name).aria_toggled(if on { Toggled::True } else { Toggled::False }).size(px(18.)).flex_none().flex().items_center().justify_center().rounded(px(5.)).border_color(if on { k.accent } else { k.soft }).when(on, |d| d.bg(k.accent).child(icon("check", 13., k.panel)))
}
fn labelled(name: String, what: impl IntoElement) -> Div {
    div().flex_1().min_w_0().flex().flex_col().gap(px(4.)).child(div().text_size(px(12.)).text_color(c().soft).child(face(name))).child(what)
}
fn typed(name: String, f: &Field) -> Div {
    labelled(name.clone(), Input::new(&f.input).aria_label(name))
}
fn line() -> Div {
    row().gap(px(12.)).mt(px(12.)).items_end()
}
fn title2(s: &str) -> Div {
    div().mt(px(18.)).mb(px(2.)).font_weight(FontWeight::SEMIBOLD).child(face(t(s)))
}
fn body() -> Div {
    div().flex().flex_col()
}
fn bar(part: f32, colour: Rgba) -> Div {
    div().w(px(150.)).h(px(6.)).flex_none().rounded(px(3.)).bg(c().line).child(div().h_full().rounded(px(3.)).bg(colour).w(relative(part.clamp(0.0, 1.0))))
}

/// How a screen is laid out: the middle scrolls, the ends stay.
struct Frame {
    name: String,
    title: String,
    wide: bool,
    /// Always as high as it may be: for lists of any length.
    tall: bool,
    top: Vec<AnyElement>,
    middle: AnyElement,
    /// The middle scrolls by itself.
    own: bool,
    end: Vec<AnyElement>,
}
impl Frame {
    fn new(title: String) -> Self {
        Self { name: title.clone(), title, wide: false, tall: false, top: Vec::new(), middle: div().into_any_element(), own: false, end: Vec::new() }
    }
}

impl Shell {
    /// Opens a list to choose one of, at the pointer.
    fn choice<T: Copy + PartialEq + 'static>(&self, id: impl Into<ElementId>, label: String, now: T, all: Vec<(T, String)>, set: impl Fn(&mut Shell, T, &mut Window, &mut Cx) + Clone + 'static, cx: &Cx) -> AnyElement {
        let k = c();
        let name = all.iter().find(|a| a.0 == now).map(|a| a.1.clone()).unwrap_or_default();
        tabbed(div().id(id)).role(Role::Button).aria_label(label).aria_value(name.clone()).h(px(32.)).min_w(px(140.)).px(px(10.)).gap(px(8.)).flex().when(rtl(), |d| d.flex_row_reverse()).items_center().rounded(px(7.)).border_color(k.line).hover(|d| d.bg(c().hover)).child(cut_off(div().flex_1()).child(face(name))).child(icon("chevron-down", 14., k.soft)).press(cx.listener(move |s, e: &ClickEvent, _, cx| {
            let list = all.iter().map(|(v, n)| {
                let (v, set) = (*v, set.clone());
                s.item(n, if v == now { "✓" } else { "" }, move |s, w, cx| {
                    set(s, v, w, cx);
                    cx.notify();
                })
            }).collect();
            s.open_menu(e.position(), list, false, cx);
        }))
    }

    pub fn draw_sheet(&self, o: &Open, window: &Window, cx: &Cx) -> impl IntoElement {
        let k = c();
        let room = window.viewport_size();
        let (max_w, max_h) = (room.width - px(40.), room.height - px(50.));
        let close = |name: &str| plain("close-sheet", t(name), o.busy.is_empty()).press(cx.listener(|s, _, w, cx| if s.sheet.as_ref().is_some_and(|o| o.busy.is_empty()) { s.close_sheet(w, cx) }));
        let wide = px(820.).min(max_w);
        let high = px(640.).min(max_h);
        let mut f = match &o.kind {
            Sheet::Settings { takes, asking } => self.settings(*takes, *asking, cx),
            Sheet::Keys { waiting } => self.shortcuts(*waiting, cx),
            Sheet::Versions { row, list, .. } => self.versions(row.as_ref(), list.as_deref(), cx),
            Sheet::Rename(r) => self.renames(r, cx),
            Sheet::Space(s) => self.fills(s, o, wide - px(46.), high - px(268.), cx),
            Sheet::Twins(d) => self.doubles(d, o, cx),
            Sheet::Rules(r) => self.sorting(r, cx),
            Sheet::Nearby(n) => self.near(n, o, cx),
            Sheet::Connect(w) => self.wishes(w, o, cx),
        };
        let mut end = Vec::new();
        let says = if o.note.is_empty() { o.busy.trim() } else { &o.note };
        end.push(div().flex_1().min_w_0().when(!says.is_empty(), |d| d.child(said("sheet-note", says.to_string(), !o.note.is_empty()))).into_any_element());
        end.append(&mut f.end);
        let edits = matches!(&o.kind, Sheet::Rules(r) if r.edited.is_some());
        if !edits {
            // the button that does something stands last
            let at = if matches!(o.kind, Sheet::Rename(_) | Sheet::Connect(_)) { end.len() - 1 } else { end.len() };
            end.insert(at, close(if matches!(o.kind, Sheet::Rename(_) | Sheet::Connect(_)) { "Cancel" } else { "Close" }));
        }
        let middle = if f.own {
            div().flex_1().min_h_0().child(f.middle).into_any_element()
        } else {
            div().relative().min_h_0().flex().flex_col().when(f.tall, |d| d.flex_1()).child(div().id("sheet-scroll").min_h_0().overflow_y_scroll().track_scroll(&o.scroll).pr(px(10.)).child(f.middle)).vertical_scrollbar(&o.scroll).into_any_element()
        };
        let small = matches!(o.kind, Sheet::Connect(_)) || !o.busy.is_empty();
        let window_ = div()
            .id("sheet").when(rtl(), |d| d.text_right())
            .role(Role::Dialog)
            .aria_label(f.name)
            .w(if f.wide { wide } else { px(560.).min(max_w) })
            .map(|d| if f.tall { d.h(high) } else { d.max_h(max_h) })
            .p(px(22.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(k.line)
            .bg(k.panel)
            .shadow_lg()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex_none().mb(px(10.)).overflow_hidden().child(letters(&f.title, 20.)))
            .children(f.top)
            .child(middle)
            .child(row().flex_none().mt(px(16.)).gap(px(8.)).children(end))
            .seen();
        // a press beside it closes it, but not when something was typed that would be lost
        deferred(div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(black().opacity(0.5)).when(!small && !edits, |d| d.on_mouse_down(MouseButton::Left, cx.listener(|s, _, w, cx| s.close_sheet(w, cx)))).child(window_)).with_priority(1)
    }

    // -------------------------------------------------------------- settings
    fn settings(&self, takes: bool, asking: bool, cx: &Cx) -> Frame {
        let st = &self.store;
        let part = |name: &str, what: AnyElement, more: Option<String>| {
            div().py(px(9.)).child(row().gap(px(12.)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(face(t(name)))).child(what)).children(more.map(|m| text(m).mt(px(3.)).pr(px(60.))))
        };
        let tick = |id: &'static str, name: &str, on: bool, f: fn(&mut Shell, bool, &mut Window, &mut Cx)| check(id, t(name), on).press(cx.listener(move |s, _, w, cx| {
            f(s, !on, w, cx);
            cx.notify();
        }));
        let theme = match st.theme.as_str() {
            "light" => "light",
            "system" => "system",
            _ => "",
        };
        let mut all: Vec<(&'static str, String)> = vec![("", t("Same as Windows"))];
        all.extend(languages().map(|(l, n)| (l, n.to_string())));
        let now = all.iter().find(|a| a.0 == st.language).map_or("", |a| a.0);
        let info = self.info.as_ref();
        let on = info.map(|i| i.settings).unwrap_or_default();
        let mut b = body()
            .child(part("Appearance", self.choice("theme", t("Appearance"), theme, vec![("", t("Black and orange")), ("light", t("Light and orange")), ("system", t("Same as Windows"))], |s, v, w, cx| s.set_theme(v, w, cx), cx), None))
            .child(part("Language", self.choice("language", t("Language"), now, all, |s, v, w, cx| s.set_language(v, w, cx), cx), None))
            .child(part("Animated text", tick("motion", "Animated text", !st.still, |s, on, w, cx| {
                s.store.still = !on;
                s.store.save();
                s.wear(w, cx);
            }), Some(t("Headings move when they appear. This also stays off when animation effects are off in Windows."))))
            .child(part("Recent files in search", tick("recent", "Recent files in search", st.recent, |s, on, _, _| {
                s.store.recent = on;
                s.store.save();
            }), Some(t("When you click the search box on Home, shows the files you opened last and what is new in your folders."))))
            .child(part("Open the last tabs again", tick("keep-tabs", "Open the last tabs again", st.keep_tabs, |s, on, _, _| {
                s.store.keep_tabs = on;
                s.store.save();
            }), Some(t("VynK Files starts with the tabs that were open when you closed it. Pinned tabs always come back."))))
            .child(part("Check copies", tick("check", "Check copies", st.check, |s, on, _, _| {
                s.store.check = on;
                s.store.save();
                crate::engine::engine().check.store(on, std::sync::atomic::Ordering::Relaxed);
            }), Some(t("Reads every copy back from the disk and compares it with the original. Large files take longer to copy."))))
            .child(part("Open folders with VynK Files", tick("take-over", "Open folders with VynK Files", takes, |s, on, w, cx| s.take_over(on, w, cx)), Some(t("Folders on the desktop and Windows key + E open here instead of in File Explorer. Turn it off at any time to go back."))))
            .child(part("Keyboard shortcuts", plain("change-keys", t("Change…"), true).press(cx.listener(|s, _, w, cx| s.open_keys(w, cx))), Some(t("See all of them, and choose your own keys."))))
            .child(text(t("The two features below look after Desktop, Documents, Downloads, Pictures, Music and Videos. What they store stays on this PC.")).py(px(9.)))
            .child(part("Smart search", tick("smart", "Smart search", on.smart, |s, on, w, cx| if let Some(mut n) = s.info.as_ref().map(|i| i.settings) {
                n.smart = on;
                s.set_library(n, w, cx);
            }), Some(t("Finds documents and pictures by the words in them, and by what they are about. The first time, it downloads a 23 MB language model. Turning it off deletes everything it has stored about your files."))))
            .when(on.smart, |d| d.child(said("smart-files", tf("{0} files can be searched.", &[&count(info.map_or(0, |i| i.files as usize))]), false)))
            .child(part("File history", tick("history", "File history", on.history, |s, on, w, cx| if let Some(mut n) = s.info.as_ref().map(|i| i.settings) {
                n.history = on;
                s.set_library(n, w, cx);
            }), Some(t("Keeps earlier versions of your documents while VynK Files is open, up to 50 of each file and 5 GB in all. To get one back, right-click a file and choose Previous versions. It is no backup: it won't survive a broken drive."))));
        if let Some(i) = info {
            if i.versions > 0 {
                let set = |on: bool| cx.listener(move |s: &mut Shell, _: &ClickEvent, _: &mut Window, cx: &mut Cx| {
                    if let Some(Open { kind: Sheet::Settings { asking, .. }, .. }) = &mut s.sheet {
                        *asking = on;
                    }
                    cx.notify();
                });
                let d = row().flex_wrap().gap(px(8.)).child(said("versions-kept", tf("{0} versions take up {1}.", &[&count(i.versions as usize), &size(i.stored)]), false));
                b = b.child(if asking {
                    d.child(text(t("Delete them all? This can't be undone."))).child(link("forget-versions", t("Delete all versions")).text_color(c().warn).press(cx.listener(|s, _, w, cx| s.forget_versions(w, cx)))).child(link("keep-versions", t("Keep them")).press(set(false)))
                } else {
                    d.child(link("ask-versions", t("Delete them…")).press(set(true)))
                });
            }
            if !i.doing.is_empty() {
                let what = match i.doing {
                    "looking" => "Looking through your folders…",
                    "reading" => "Reading files",
                    _ => "Learning what files are about",
                };
                b = b.child(div().mt(px(8.)).child(said("library-doing", format!("{}{}", t(what), if i.left > 0 { tf(": {0} to go", &[&count(i.left)]) } else { String::new() }), false)));
            }
            if let Some(p) = &i.problem {
                b = b.child(div().mt(px(8.)).child(said("library-problem", told(p), true)));
            }
        }
        Frame { middle: b.into_any_element(), ..Frame::new(t("Settings")) }
    }

    fn shortcuts(&self, waiting: Option<&'static str>, cx: &Cx) -> Frame {
        let or = format!(" {} ", t("or"));
        let list = body().children(keys::ALL.iter().map(|a| {
            let cm = a.0;
            let (name, mine) = (keys::name_of(cm), keys::keys_of(&self.store.keys, cm));
            let shown = if waiting == Some(cm) { t("Press the keys…") } else if mine.is_empty() { t("None") } else { mine.join(&or) };
            let none = mine.is_empty();
            row()
                .py(px(3.))
                .gap(px(8.))
                .child(div().flex_1().child(face(name.clone())))
                .child(tabbed(div().id(SharedString::from(format!("keys {cm}")))).role(Role::Button).aria_label(tf("Keys for {0}", &[&name])).aria_value(shown.clone()).min_w(px(190.)).h(px(30.)).px(px(12.)).flex().items_center().justify_center().rounded(px(7.)).border_color(if waiting == Some(cm) { c().accent } else { c().line }).hover(|d| d.bg(c().hover)).child(face(shown)).press(cx.listener(move |s, _, _, cx| {
                    if let Some(Open { kind: Sheet::Keys { waiting }, note, .. }) = &mut s.sheet {
                        *waiting = Some(cm);
                        note.clear();
                    }
                    cx.notify();
                })))
                .child(cross(SharedString::from(format!("no keys {cm}")), tf("No keys for {0}", &[&name])).when(none, |d| d.opacity(0.3)).press(cx.listener(move |s, _, _, cx| {
                    s.store.keys.insert(cm.into(), Vec::new());
                    s.store.save();
                    cx.notify();
                })))
        }));
        let changed = !self.store.keys.is_empty();
        let reset = plain("reset-keys", t("All as at first"), changed).press(cx.listener(|s, _, _, cx| {
            s.store.keys.clear();
            s.store.save();
            if let Some(o) = &mut s.sheet {
                o.note.clear();
            }
            cx.notify();
        }));
        Frame { wide: true, tall: true, top: vec![text(t("Click one, then press the new keys.")).mb(px(8.)).into_any_element()], middle: list.into_any_element(), end: vec![reset], ..Frame::new(t("Keyboard shortcuts")) }
    }

    fn versions(&self, r: Option<&vynk_core::session::Row>, list: Option<&[vynk_core::library::Version]>, cx: &Cx) -> Frame {
        let mut b = body();
        match list {
            Some([]) => b = b.child(text(t(if r.is_some() { "No versions of this file have been kept yet." } else { "File history knows of no deleted files here. Look in the Recycle Bin too." }))),
            Some(l) => {
                b = b.children(l.iter().map(|v| {
                    let id = v.id;
                    let (first, second) = if r.is_some() { (when(v.modified), size(v.size)) } else { (v.name.clone(), when(v.modified)) };
                    row().py(px(5.)).gap(px(14.)).border_b_1().border_color(c().line).child(cut_off(div().flex_1()).child(first)).child(div().text_color(c().soft).child(second)).child(if v.current {
                        div().text_color(c().soft).child(face(t("Current"))).into_any_element()
                    } else {
                        plain(("version", id as usize), t(if r.is_some() { "Save a copy" } else { "Bring back" }), true).press(cx.listener(move |s, _, w, cx| s.bring_back(id, w, cx)))
                    })
                }))
            }
            None => {}
        }
        if self.info.as_ref().is_some_and(|i| !i.settings.history) {
            b = b.child(row().mt(px(12.)).gap(px(8.)).child(said("history-off", t("File history is off, so changes aren't being kept."), false)).child(link("to-settings", t("Open settings")).press(cx.listener(|s, _, w, cx| s.open_settings(w, cx)))));
        }
        let title = r.map_or_else(|| t("Deleted files from this folder"), |r| tf("Previous versions of {0}", &[&r.name]));
        Frame { name: t(if r.is_some() { "Previous versions" } else { "Deleted files" }), middle: b.into_any_element(), ..Frame::new(title) }
    }

    /// Two or three ways to look at the same.
    fn ways<T: Copy + PartialEq + 'static>(&self, now: T, all: &[(T, &str)], set: impl Fn(&mut Shell, T, &mut Window, &mut Cx) + Clone + 'static, cx: &Cx) -> AnyElement {
        let k = c();
        row().flex_none().mb(px(12.)).gap(px(4.)).children(all.iter().enumerate().map(|(i, (v, name))| {
            let (v, set) = (*v, set.clone());
            tabbed(div().id(("way", i))).role(Role::Tab).aria_label(t(name)).aria_selected(v == now).h(px(30.)).px(px(13.)).flex().items_center().rounded(px(7.)).border_color(transparent_black()).when(v == now, |d| d.bg(k.sel).text_color(k.accent)).when(v != now, |d| d.hover(|d| d.bg(c().hover))).child(face(t(name))).press(cx.listener(move |s, _, w, cx| {
                set(s, v, w, cx);
                cx.notify();
            }))
        })).into_any_element()
    }

    fn renames(&self, r: &Renames, cx: &Cx) -> Frame {
        let k = c();
        let ways = self.ways(r.numbered, &[(false, "Change part of the names"), (true, "One name with numbers")], |s, v, w, cx| {
            if let Some(Open { kind: Sheet::Rename(r), .. }) = &mut s.sheet {
                r.numbered = v;
                r.case.clear();
                let f = if v { &r.base } else { &r.find };
                f.input.clone().update(cx, |i, cx| i.focus(w, cx));
            }
            s.plan_names(w, cx);
        }, cx);
        let case = ["", "lower", "upper"].into_iter().find(|x| *x == r.case).unwrap_or("");
        let letters_ = labelled(t("Letters"), self.choice("letters", t("Letters"), case, vec![("", t("As they are")), ("lower", t("all small")), ("upper", t("ALL LARGE"))], |s, v, w, cx| {
            if let Some(Open { kind: Sheet::Rename(r), .. }) = &mut s.sheet {
                r.case = v.into();
            }
            s.plan_names(w, cx);
        }, cx)).flex_none();
        let fields = if r.numbered {
            row().gap(px(10.)).child(typed(t("Name"), &r.base)).child(typed(t("Start at"), &r.start)).child(letters_)
        } else {
            row().gap(px(10.)).child(typed(t("Find"), &r.find)).child(typed(t("Replace with"), &r.replace)).child(typed(t("Add in front"), &r.before)).child(typed(t("Add at the end"), &r.after)).child(letters_)
        };
        let list = body().children(r.plan.iter().take(200).enumerate().map(|(i, p)| {
            let new = p.problem.as_ref().map_or_else(|| p.new.clone(), |e| told(e));
            row().py(px(4.)).gap(px(14.)).child(cut_off(div().flex_1()).text_color(k.soft).child(p.old.clone())).child(
                div().id(("new-name", i)).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().role(Role::Label).aria_label(new.clone()).text_color(if p.problem.is_some() { k.warn } else if p.new == p.old { k.soft } else { k.text }).child(face(new)).seen(),
            )
        })).when(r.plan.len() > 200, |d| d.child(text(tf("…and {0} more.", &[&count(r.plan.len() - 200)]))));
        let changed = r.plan.iter().filter(|p| p.new != p.old).count();
        let bad = r.plan.iter().filter(|p| p.problem.is_some()).count();
        let mut end = Vec::new();
        if bad > 0 {
            end.push(said("bad-names", tn(bad, "{0} name has a problem.", "{0} names have a problem."), true));
        }
        end.push(main("rename-all", if changed > 0 { tf("Rename {0}", &[&count(changed)]) } else { t("Rename") }, changed > 0 && bad == 0).press(cx.listener(|s, _, w, cx| s.rename_all(w, cx))));
        Frame { name: t("Rename items"), wide: true, tall: true, top: vec![ways, fields.flex_none().mb(px(12.)).into_any_element()], middle: list.into_any_element(), end, ..Frame::new(tf("Rename {0} items", &[&count(r.ids.len())])) }
    }

    // -------------------------------------------------------------- space
    fn fills(&self, f: &Fills, o: &Open, wide: Pixels, high: Pixels, cx: &Cx) -> Frame {
        let k = c();
        let mut places: Vec<(usize, String)> = self.home.drives.iter().enumerate().map(|(i, d)| (i, d.name.clone())).collect();
        let at = self.home.drives.iter().position(|d| d.path.to_string_lossy() == f.base).unwrap_or(usize::MAX);
        if at == usize::MAX {
            places.insert(0, (at, title(&f.base)));
        }
        let mut trail = row().flex_none().mb(px(12.)).gap(px(10.)).child(self.choice("where", t("Where"), at, places, |s, i, w, cx| {
            let Some(d) = s.home.drives.get(i).map(|d| d.path.to_string_lossy().into_owned()) else { return };
            if let Some(Open { kind: Sheet::Space(f), .. }) = &mut s.sheet {
                f.base = d;
            }
            s.read_space(w, cx);
        }, cx));
        if let Some(v) = &f.view {
            let (up, path) = (v.parent, v.path.to_string_lossy().into_owned());
            let to = path.clone();
            trail = trail
                .child(tabbed(div().id("space-up")).role(Role::Button).aria_label(t("Up")).size(px(30.)).flex_none().flex().items_center().justify_center().rounded(px(7.)).border_color(transparent_black()).when(up.is_none(), |d| d.opacity(0.35)).hover(|d| d.bg(c().hover)).child(icon("arrow-up", 16., k.text)).press(cx.listener(move |s, _, w, cx| if let Some(up) = up { s.space_at(up, w, cx) })))
                .child(div().id("space-path").role(Role::Label).aria_label(path.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(path).seen())
                .child(div().font_weight(FontWeight::SEMIBOLD).child(size(v.size)))
                .child(link("space-open", t("Open folder")).press(cx.listener(move |s, _, w, cx| s.leave_to(&to, "", w, cx))));
        }
        let ways = self.ways(f.way, &[(Way::Folders, "Folders"), (Way::Types, "File types"), (Way::Map, "Map")], |s, v, w, cx| {
            if let Some(Open { kind: Sheet::Space(f), .. }) = &mut s.sheet {
                f.way = v;
            }
            s.space_way(w, cx);
        }, cx);
        let mut own = false;
        let middle = match &f.view {
            None => {
                let done = o.job.and_then(|j| self.steps.get(&j)).copied().unwrap_or(0);
                said("adding-up", tf("Adding up sizes… {0}", &[&if done > 0 { tf("{0} files so far", &[&count(done as usize)]) } else { String::new() }]), false)
            }
            Some(v) if v.size == 0 => text(t("Nothing here takes up space, or VynK Files isn't allowed to look inside.")).into_any_element(),
            Some(v) if f.way == Way::Map => {
                own = true;
                f.map.as_ref().map_or_else(|| div().into_any_element(), |m| self.map(m, &v.path.to_string_lossy(), &f.over, wide, high, cx))
            }
            Some(_) if f.way == Way::Types => f.types.as_ref().map_or_else(|| div().into_any_element(), |r| self.types(r, f.open, wide, cx)),
            Some(v) => {
                let top = v.rows.first().map_or(1, |r| r.size).max(1);
                let folder = v.path.to_string_lossy().into_owned();
                body()
                    .children(v.rows.iter().map(|r| {
                        let (id, dir, name, folder) = (r.id, r.dir, r.name.clone(), folder.clone());
                        tabbed(row().id(("usage", id as usize))).border_color(transparent_black()).role(Role::Button).aria_label(format!("{}, {}", r.name, size(r.size))).h(px(32.)).px(px(6.)).gap(px(10.)).rounded(px(6.)).hover(|d| d.bg(c().hover)).child(file_icon(&r.name, r.dir, 17.)).child(cut_off(div().flex_1()).child(face(r.name.clone()))).when(r.dir, |d| d.child(div().text_size(px(12.)).text_color(k.soft).child(face(files(r.files))))).child(bar(r.size as f32 / top as f32, k.accent)).child(div().w(px(80.)).map(far).child(size(r.size))).press(cx.listener(move |s, _, w, cx| if dir { s.space_at(id, w, cx) } else { s.leave_to(&folder, &name, w, cx) }))
                    }))
                    .when(v.rest > 0, |d| d.child(row().h(px(32.)).px(px(7.)).gap(px(10.)).child(div().w(px(17.))).child(div().flex_1().child(face(t("Smaller files")))).child(bar(v.rest as f32 / top as f32, k.accent)).child(div().w(px(80.)).map(far).child(size(v.rest)))))
                    .into_any_element()
            }
        };
        Frame { wide: true, tall: true, own, top: vec![trail.into_any_element(), ways], middle, ..Frame::new(t("What takes up space")) }
    }
    /// Which sorts of files fill a folder: one bar for all of it, and a row for each that opens.
    fn types(&self, rows: &[KindRow], open: &str, wide: Pixels, cx: &Cx) -> AnyElement {
        let k = c();
        let all: u64 = rows.iter().map(|r| r.size).sum();
        let toggle = |kind: &'static str| cx.listener(move |s: &mut Shell, _: &ClickEvent, _: &mut Window, cx: &mut Cx| {
            if let Some(Open { kind: Sheet::Space(f), .. }) = &mut s.sheet {
                f.open = if f.open == kind { "" } else { kind };
            }
            cx.notify();
        });
        let room = f32::from(wide) - 10.0 - rows.len() as f32 * 2.0;
        // always in the same order, so a colour and its place mean the same in every folder
        let whole = row().h(px(24.)).mb(px(12.)).gap(px(2.)).children(KINDS.iter().filter_map(|(kind, name)| rows.iter().find(|r| r.kind == *kind).map(|r| (r, *name))).map(|(r, name)| {
            div().id(SharedString::from(format!("part {}", r.kind))).h_full().w(px((r.size as f32 / all.max(1) as f32 * room).max(3.0))).rounded(px(3.)).bg(kind_colour(r.kind)).hover(|d| d.opacity(0.75)).tooltip(crate::look::hint(format!("{}: {}, {}", t(name), size(r.size), share(r.size, all)))).on_click(toggle(r.kind))
        }));
        body()
            .child(whole)
            .children(rows.iter().map(|r| {
                let on = open == r.kind;
                let head = tabbed(row().id(SharedString::from(format!("kind {}", r.kind)))).border_color(transparent_black()).role(Role::Button).aria_label(named(&KINDS, r.kind)).aria_expanded(on).h(px(34.)).px(px(6.)).gap(px(10.)).rounded(px(6.)).hover(|d| d.bg(c().hover)).child(icon(if on { "chevron-down" } else { "chevron-right" }, 15., k.soft)).child(div().size(px(11.)).rounded(px(3.)).bg(kind_colour(r.kind))).child(div().child(face(named(&KINDS, r.kind)))).child(div().flex_1().text_size(px(12.)).text_color(k.soft).child(face(files(r.files)))).child(div().w(px(80.)).map(far).text_color(k.soft).child(share(r.size, all))).child(div().w(px(80.)).map(far).child(size(r.size))).press(toggle(r.kind));
                div().child(head).when(on, |d| {
                    d.child(div().pl(px(32.)).pb(px(10.)).children(r.types.iter().map(|y| {
                        row().h(px(26.)).px(px(6.)).gap(px(10.)).child(div().child(face(if y.ending.is_empty() { t("No file type") } else { format!(".{}", y.ending) }))).child(div().flex_1().text_size(px(12.)).text_color(k.soft).child(face(files(y.files)))).child(bar(y.size as f32 / r.size.max(1) as f32, kind_colour(r.kind))).child(div().w(px(80.)).map(far).child(size(y.size)))
                    })).when(!r.largest.is_empty(), |d| d.child(title2("Largest files").px(px(6.)))).children(r.largest.iter().enumerate().map(|(i, f)| {
                        let path = f.path.to_string_lossy().into_owned();
                        let (folder, name) = (parent(&path), title(&path));
                        let (to, which) = (folder.clone(), name.clone());
                        tabbed(row().id(("large", i))).border_color(transparent_black()).role(Role::Button).aria_label(name.clone()).tooltip(crate::look::hint(tf("{0}\nShow in its folder", &[&path]))).h(px(30.)).px(px(6.)).gap(px(10.)).rounded(px(6.)).hover(|d| d.bg(c().hover)).child(file_icon(&name, false, 16.)).child(cut_off(div().max_w(px(260.))).child(face(name))).child(cut_off(div().flex_1()).text_size(px(12.)).text_color(k.soft).child(folder)).child(div().w(px(80.)).map(far).child(size(f.size))).press(cx.listener(move |s, _, w, cx| s.leave_to(&to, &which, w, cx)))
                    })))
                })
            }))
            .into_any_element()
    }
    /// A folder as a picture: the larger the block, the more space it takes. Folders open on a click.
    fn map(&self, top: &Block, path: &str, over: &str, wide: Pixels, high: Pixels, cx: &Cx) -> AnyElement {
        let k = c();
        let mut placed = Vec::new();
        layout(top, path, (0.0, 0.0, wide.into(), high.into()), &mut placed);
        let there: Vec<(&str, &str)> = KINDS.iter().copied().filter(|(kind, _)| placed.iter().any(|p| !p.block.dir && p.block.kind == *kind)).collect();
        let blocks = placed.into_iter().map(|p| {
            let b = p.block;
            let (id, dir, name, folder) = (b.id, b.dir, b.name.clone(), p.folder.clone());
            let says = format!("{}  {}", size(b.size), join(&p.folder, &b.name));
            let (x, y, w, h) = p.place;
            div().id(("block", id as usize)).role(Role::Button).aria_label(format!("{}, {}", b.name, size(b.size))).absolute().left(px(x)).top(px(y)).w(px(w - 2.0)).h(px(h - 2.0)).overflow_hidden().rounded(px(3.)).text_size(px(12.)).whitespace_nowrap()
                .map(|d| if b.dir { d.bg(k.bg).border_1().border_color(k.line).text_color(k.text).hover(|d| d.border_color(c().accent)) } else { d.bg(kind_colour(b.kind)).text_color(on_kind(b.kind)).hover(|d| d.opacity(0.8)) })
                .when(w > 46.0 && h > 17.0, |d| d.px(px(5.)).child(face(b.name.clone())))
                .on_mouse_move(cx.listener(move |s, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Open { kind: Sheet::Space(f), .. }) = &mut s.sheet
                        && f.over != says
                    {
                        f.over = says.clone();
                        cx.notify();
                    }
                }))
                .press(cx.listener(move |s, _, w, cx| {
                    cx.stop_propagation();
                    if dir { s.space_at(id, w, cx) } else { s.leave_to(&folder, &name, w, cx) }
                }))
        });
        div()
            .child(div().relative().w(wide).h(high).children(blocks))
            .child(cut_off(div().h(px(26.)).pt(px(6.))).text_color(k.soft).child(face(if over.is_empty() { t("Point at a block to see what it is. Click a folder to go into it.") } else { over.to_string() })))
            .child(row().flex_wrap().gap(px(14.)).text_size(px(12.)).children(there.into_iter().map(|(kind, name)| row().gap(px(6.)).child(div().size(px(10.)).rounded(px(3.)).bg(kind_colour(kind))).child(face(t(name))))))
            .into_any_element()
    }

    fn doubles(&self, d: &Doubles, o: &Open, cx: &Cx) -> Frame {
        let name = if d.path.is_empty() { t("Duplicate files") } else { tf("Duplicate files in {0}", &[&title(&d.path)]) };
        let mut f = Frame { wide: true, tall: true, ..Frame::new(name) };
        let Some(groups) = &d.groups else {
            let done = o.job.and_then(|j| self.steps.get(&j)).copied().unwrap_or(0);
            f.middle = said("looking-twins", tf("Comparing files… {0}", &[&if done > 0 { tf("{0} looked at", &[&count(done as usize)]) } else { String::new() }]), false);
            return f;
        };
        if groups.is_empty() {
            f.middle = said("no-twins", t("No duplicates here."), false);
            return f;
        }
        let wasted: u64 = groups.iter().map(|g| g.size * (g.files.len() as u64 - 1)).sum();
        let freed: u64 = groups.iter().map(|g| g.size * g.files.iter().filter(|f| d.picked.contains(&f.id)).count() as u64).sum();
        let mut says = tf("These files have exactly the same content. Extra copies take up {0}. Tick the ones you don't need; one of each always stays.", &[&size(wasted)]);
        if d.path.is_empty() {
            says = format!("{says} {}", t("Looked in Desktop, Documents, Downloads, Pictures, Music and Videos."));
        }
        let pick = |all: bool| cx.listener(move |s: &mut Shell, _: &ClickEvent, _: &mut Window, cx: &mut Cx| {
            if let Some(Open { kind: Sheet::Twins(d), .. }) = &mut s.sheet {
                d.picked = if all { d.groups.iter().flat_map(|g| g.iter()).flat_map(|g| g.files.iter().skip(1)).map(|f| f.id).collect() } else { Default::default() };
            }
            cx.notify();
        });
        let n = d.picked.len();
        f.top = vec![
            text(says).mb(px(10.)).into_any_element(),
            row().flex_none().mb(px(10.)).gap(px(16.)).child(link("tick-all", t("Tick all but the oldest")).press(pick(true))).child(link("untick-all", t("Untick all")).press(pick(false))).child(div().flex_1()).child(main("recycle-twins", if n > 0 { tf("Move {0} to Recycle Bin ({1})", &[&count(n), &size(freed)]) } else { t("Move to Recycle Bin") }, n > 0 && !d.busy).press(cx.listener(|s, _, w, cx| s.recycle_twins(w, cx)))).into_any_element(),
        ];
        f.own = true;
        f.middle = div()
            .relative()
            .size_full()
            .child(
                uniform_list("twins", d.lines.len(), cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                    let k = c();
                    let Some(Open { kind: Sheet::Twins(d), .. }) = &s.sheet else { return Vec::new() };
                    let Some(groups) = &d.groups else { return Vec::new() };
                    range.filter_map(|i| d.lines.get(i)).map(|&(g, which)| {
                        let group = &groups[g];
                        let Some(f) = which.and_then(|i| group.files.get(i)) else {
                            return row().h(px(34.)).w_full().px(px(6.)).pt(px(8.)).gap(px(10.)).child(cut_off(div()).font_weight(FontWeight::SEMIBOLD).child(title(&group.files[0].path.to_string_lossy()))).child(div().text_color(k.soft).child(face(format!("{} × {}", group.files.len(), size(group.size))))).into_any_element();
                        };
                        let (id, on, path) = (f.id, d.picked.contains(&f.id), f.path.to_string_lossy().into_owned());
                        let (folder, name) = (parent(&path), title(&path));
                        row().h(px(34.)).w_full().px(px(6.)).gap(px(10.)).child(check(("twin", id as usize), path.clone(), on).press(cx.listener(move |s, _, _, cx| s.tick_twin(g, id, cx)))).child(cut_off(div().flex_1()).when(on, |d| d.text_color(k.soft).line_through()).child(path)).child(div().text_size(px(12.)).text_color(k.soft).child(face(when(f.modified)))).child(link(("twin-folder", id as usize), t("Open folder")).press(cx.listener(move |s, _, w, cx| s.leave_to(&folder, &name, w, cx)))).into_any_element()
                    }).collect()
                }))
                .track_scroll(&o.list)
                .size_full()
                .pr(px(10.)),
            )
            .vertical_scrollbar(&o.list)
            .into_any_element();
        f
    }

    // -------------------------------------------------------------- folder rules
    fn sorting(&self, r: &Sorting, cx: &Cx) -> Frame {
        let k = c();
        let base = Frame { wide: true, tall: true, ..Frame::new(t("Folder rules")) };
        if let Some(e) = &r.edited {
            return Frame {
                middle: self.edit(e, cx),
                end: vec![
                    plain("no-rule", t("Cancel"), true).press(cx.listener(|s, _, w, cx| {
                        if let Some(Open { kind: Sheet::Rules(r), note, .. }) = &mut s.sheet {
                            r.edited = None;
                            note.clear();
                        }
                        s.focus.focus(w, cx);
                        cx.notify();
                    })),
                    main("save-rule", t("Save the rule"), true).press(cx.listener(|s, _, w, cx| s.save_rule(w, cx))),
                ],
                ..base
            };
        }
        let mut b = body().children(r.rules.iter().enumerate().map(|(i, rule)| {
            let name = if rule.name.is_empty() { tf("Rule {0}", &[&(i + 1).to_string()]) } else { rule.name.clone() };
            let auto = rule.auto;
            let change = move |s: &mut Shell, w: &mut Window, cx: &mut Cx, f: &dyn Fn(&mut Vec<FolderRule>)| {
                let Some(Open { kind: Sheet::Rules(r), .. }) = &s.sheet else { return };
                let mut all = r.rules.clone();
                f(&mut all);
                s.save_rules(all, w, cx);
            };
            row()
                .py(px(4.))
                .gap(px(12.))
                .border_b_1()
                .border_color(k.line)
                .child(tabbed(div().id(("rule", i))).border_color(transparent_black()).role(Role::Button).aria_label(name.clone()).flex_1().min_w_0().px(px(8.)).py(px(5.)).rounded(px(7.)).hover(|d| d.bg(c().hover)).child(div().font_weight(FontWeight::SEMIBOLD).child(face(name.clone()))).child(cut_off(div()).text_size(px(12.)).text_color(k.soft).child(summary(rule))).press(cx.listener(move |s, _, w, cx| s.edit_rule(Some(i), w, cx))))
                .child(check(("auto", i), format!("{}: {name}", t("By itself")), auto).tooltip(crate::look::hint(t("Checks the folder every few seconds while VynK Files is open"))).press(cx.listener(move |s, _, w, cx| change(s, w, cx, &|all| all[i].auto = !auto))))
                .child(div().child(face(t("By itself"))))
                .child(cross(("drop-rule", i), tf("Remove {0}", &[&name])).press(cx.listener(move |s, _, w, cx| change(s, w, cx, &|all| _ = all.remove(i)))))
        }));
        if r.rules.is_empty() {
            b = b.child(text(t("There are no rules yet.")));
        }
        let steps = r.plan.as_ref().map_or(0, Vec::len);
        if let Some(p) = &r.plan {
            b = b.child(title2(if p.is_empty() { "No file fits a rule right now." } else { "This would happen" })).children(p.iter().take(500).map(|s| {
                let from = s.from.to_string_lossy();
                let to = s.to.as_ref().map_or_else(|| t("Recycle Bin"), |to| if to.parent() == s.from.parent() { title(&to.to_string_lossy()) } else { join(&title(&parent(&to.to_string_lossy())), &title(&to.to_string_lossy())) });
                row().py(px(4.)).gap(px(14.)).child(cut_off(div().flex_1()).text_color(k.soft).child(title(&from))).child(cut_off(div().flex_1()).child(to))
            })).when(p.len() > 500, |d| d.child(text(tf("…and {0} more.", &[&count(p.len() - 500)]))));
        }
        let mut end = vec![plain("new-rule", t("New rule…"), true).press(cx.listener(|s, _, w, cx| s.edit_rule(None, w, cx)))];
        if steps > 0 {
            end.push(main("do-rules", tf("Do it: {0}", &[&items(steps)]), true).press(cx.listener(|s, _, w, cx| s.apply_rules(w, cx))));
        } else if !r.rules.is_empty() {
            end.push(plain("plan-rules", t("See what would happen"), true).press(cx.listener(|s, _, w, cx| s.plan_rules(w, cx))));
        }
        Frame { top: vec![text(t("Sort files as they arrive: move, rename or recycle them. Files are never deleted for good or replaced, and it can be undone.")).mb(px(10.)).into_any_element()], middle: b.into_any_element(), end, ..base }
    }
    fn edit(&self, e: &Edited, cx: &Cx) -> AnyElement {
        fn edited(s: &mut Shell) -> Option<&mut Edited> {
            match &mut s.sheet {
                Some(Open { kind: Sheet::Rules(r), .. }) => r.edited.as_mut(),
                _ => None,
            }
        }
        let folder = |id: &'static str, label: &str, f: &Field, which: fn(&Edited) -> &Field| {
            let label = t(label);
            line().child(typed(label.clone(), f)).child(plain(id, t("Choose…"), true).aria_label(tf("Choose: {0}", &[&label])).press(cx.listener(move |s, _, w, cx| s.pick_folder(move |s, p, w, cx| if let Some(e) = edited(s) {
                which(e).input.clone().update(cx, |i, cx| i.set_value(p.to_string_lossy().into_owned(), w, cx));
            }, w, cx))))
        };
        let one = e.when.len() == 1;
        let conditions = e.when.iter().enumerate().map(|(i, w)| {
            let value = match w.what {
                "any" => div().flex_1().into_any_element(),
                "kind" => {
                    let now = RULE_KINDS.iter().find(|x| x.0 == w.kind).map_or("other", |x| x.0);
                    div().flex_1().child(self.choice(("which-kind", i), t("Kind"), now, RULE_KINDS.iter().map(|x| (x.0, t(x.1))).collect(), move |s, v, _, _| if let Some(e) = edited(s) { e.when[i].kind = v.into() }, cx)).into_any_element()
                }
                what => div().flex_1().child(Input::new(&w.value.input).aria_label(t(if what == "name" || what == "ending" { "Text" } else { "Number" }))).into_any_element(),
            };
            row().mt(px(8.)).gap(px(10.)).child(self.choice(("condition", i), t("Condition"), w.what, CONDITIONS.iter().map(|x| (x.0, t(x.1))).collect(), move |s, v, w, cx| s.set_condition(Some(i), v, w, cx), cx)).child(value).child(cross(("no-condition", i), t("Remove this condition")).when(one, |d| d.opacity(0.3)).press(cx.listener(move |s, _, _, cx| {
                if let Some(e) = edited(s)
                    && e.when.len() > 1
                {
                    e.when.remove(i);
                }
                cx.notify();
            })))
        });
        let mut b = body()
            .pr(px(4.))
            .child(line().mt_0().child(typed(t("Name of the rule"), &e.name)))
            .child(folder("choose-watched", "Look after this folder", &e.folder, |e| &e.folder))
            .child(title2("For files where all of this is so"))
            .children(conditions)
            .child(row().mt(px(8.)).child(link("add-condition", t("Add a condition")).press(cx.listener(|s, _, w, cx| s.set_condition(None, "name", w, cx)))))
            .child(title2("Do this"));
        let what = self.choice("what-to-do", t("What to do"), e.then, vec![("move", t("Move them to a folder")), ("rename", t("Give them a new name")), ("recycle", t("Move them to the Recycle Bin"))], |s, v, _, _| if let Some(e) = edited(s) { e.then = v }, cx);
        let mut subs: Vec<(usize, String)> = SUBS.iter().enumerate().map(|(i, x)| (i, t(x.1))).collect();
        let now = SUBS.iter().position(|x| x.0 == e.sub).unwrap_or(SUBS.len());
        if now == SUBS.len() {
            subs.push((now, e.sub.clone()));
        }
        b = b.child(row().mt(px(8.)).gap(px(10.)).child(what).when(e.then == "move", |d| d.child(self.choice("how-to-sort", t("How to sort"), now, subs, |s, i, _, _| if let (Some(e), Some(x)) = (edited(s), SUBS.get(i)) { e.sub = x.0.into() }, cx))));
        match e.then {
            "move" => b = b.child(folder("choose-target", "Move to", &e.to, |e| &e.to)),
            "rename" => b = b.child(line().child(typed(t("New name"), &e.new_name))).child(text(t("{name}, {date}, {year}, {month}, {day} and {kind} are filled in for each file. The ending stays.")).mt(px(6.))),
            _ => {}
        }
        let says = t("Do this by itself while VynK Files is open, also with files that are there already");
        let auto = e.auto;
        b.child(row().mt(px(16.)).mb(px(4.)).gap(px(10.)).child(check("rule-auto", says.clone(), auto).press(cx.listener(move |s, _, _, cx| {
            if let Some(e) = edited(s) {
                e.auto = !auto;
            }
            cx.notify();
        }))).child(div().flex_1().child(face(says)))).into_any_element()
    }

    // -------------------------------------------------------------- other PCs, connections
    fn near(&self, n: &Near, o: &Open, cx: &Cx) -> Frame {
        let k = c();
        let free = o.busy.is_empty();
        let mut f = Frame { name: t("Send to another PC"), ..Frame::new(t(if n.parcel.is_some() { "Send to another PC" } else { "Your other PCs" })) };
        if let Some((_, _, what)) = &n.parcel {
            f.top.push(text(what.clone()).mb(px(10.)).into_any_element());
        }
        let Some(s) = &n.state else { return f };
        let turn = |on: bool| cx.listener(move |s: &mut Shell, _: &ClickEvent, w: &mut Window, cx: &mut Cx| s.set_nearby(|n| n.on = on, w, cx));
        if !s.on {
            f.middle = body().gap(px(10.)).child(text(t("Send files straight to your other PCs on the same network. They are encrypted on the way, go through no server, and the other PC always asks before it takes them."))).child(text(t("VynK Files has to be open on both PCs with this turned on. Windows may ask whether VynK Files may use the network: allow it on private networks."))).into_any_element();
            f.end = vec![main("near-on", t("Turn on"), free).press(turn(true))];
            return f;
        }
        let light = |on: bool| div().size(px(9.)).flex_none().rounded_full().bg(if on { rgb(0x46a758) } else { k.line });
        let mut b = body().children(s.devices.iter().filter(|d| d.paired).map(|d| {
            let (id, name, gone) = (d.id.clone(), d.name.clone(), d.id.clone());
            row().py(px(6.)).gap(px(12.)).child(light(d.address.is_some())).child(div().flex_1().child(div().font_weight(FontWeight::SEMIBOLD).child(face(d.name.clone()))).child(text(t(if d.address.is_some() { "On the network" } else { "Not seen right now, but you can try" })).text_size(px(12.)))).when(n.parcel.is_some(), |r| r.child(main(SharedString::from(format!("send {id}")), t("Send"), true).press(cx.listener(move |s, _, w, cx| s.send_near(id.clone(), name.clone(), w, cx))))).child(cross(SharedString::from(format!("forget {gone}")), tf("Forget {0}", &[&d.name])).press(cx.listener(move |s, _, w, cx| s.forget_pc(gone.clone(), w, cx))))
        }));
        b = b.children(s.devices.iter().filter(|d| !d.paired).filter_map(|d| {
            let to = d.address.clone()?;
            Some(row().py(px(6.)).gap(px(12.)).child(light(true)).child(div().flex_1().child(div().font_weight(FontWeight::SEMIBOLD).child(face(d.name.clone()))).child(text(t("Not paired yet")).text_size(px(12.)))).child(plain(SharedString::from(format!("pair {}", d.id)), t("Pair"), free).press(cx.listener(move |s, _, w, cx| s.pair(to.clone(), w, cx)))))
        }));
        if s.devices.is_empty() {
            b = b.child(text(t("Looking for other PCs with VynK Files…")));
        }
        let where_ = s.address.as_ref().map_or_else(|| t("This PC is on no network."), |a| tf("Its address: {0}", &[a]));
        b = b
            .child(line().child(typed(t("Not in the list? Type the other PC’s address"), &n.address)).child(plain("pair-typed", t("Pair"), free).press(cx.listener(|s, _, w, cx| s.pair_typed(w, cx)))))
            .child(line().child(typed(t("This PC is called"), &n.name)).child(plain("name-pc", t("Rename"), free).press(cx.listener(|s, _, w, cx| s.name_this_pc(w, cx)))))
            .child(div().mt(px(8.)).child(said("own-address", where_, false)))
            .child(row().mt(px(12.)).gap(px(8.)).child(text(tf("What arrives goes to {0}.", &[&title(&s.folder.to_string_lossy())]))).child(link("near-folder", t("Change…")).press(cx.listener(|s, _, w, cx| s.pick_folder(|s, p, w, cx| s.set_nearby(|n| n.folder = p, w, cx), w, cx)))));
        f.middle = b.into_any_element();
        f.end = vec![plain("near-off", t("Turn off"), free).press(turn(false))];
        f
    }
    fn wishes(&self, w: &Wishes, o: &Open, cx: &Cx) -> Frame {
        let k = c();
        let kind = CONNECTIONS.iter().find(|x| x.0 == w.kind).map_or("sftp", |x| x.0);
        let choose = labelled(t("Kind"), self.choice("wish-kind", t("Kind"), kind, CONNECTIONS.iter().map(|x| (x.0, t(x.1))).collect(), |s, v, w, cx| s.wish_kind(v, w, cx), cx));
        let mut b = body().child(line().mt_0().child(choose).child(typed(t("Name to show"), &w.name)));
        if w.server() {
            b = b.child(line().child(typed(t("Address"), &w.host)).child(typed(t("Port"), &w.port).flex_none().w(px(90.)))).child(line().child(typed(t("User name"), &w.user)).child(typed(t(if w.key.text(cx).is_empty() { "Password" } else { "Password of the key" }), &w.password)));
            if w.kind == "sftp" {
                b = b.child(line().child(typed(t("Key file, if you use one instead of a password"), &w.key)));
            } else {
                let on = w.tls;
                b = b.child(row().mt(px(14.)).gap(px(10.)).child(check("tls", t("Encrypt the connection"), on).press(cx.listener(move |s, _, w, cx| {
                    if let Some(Open { kind: Sheet::Connect(x), .. }) = &mut s.sheet {
                        x.tls = !on;
                    }
                    s.wish_changed(w, cx);
                }))).child(face(t("Encrypt the connection"))));
                if !on {
                    b = b.child(div().mt(px(8.)).child(said("no-tls", t("Without encryption, others on the network can read your password and files. Use this only when the server can’t do better."), true)));
                }
            }
        } else {
            b = b.child(text(tf("Your browser opens so that you can sign in with {0} itself. VynK Files never sees your password.", &[&connection_name(&w.kind)])).mt(px(12.)));
            if w.kind == "drive" {
                b = b.child(text(t("Google is ending the shared sign-in that this uses. If signing in is refused, make a free client ID in Google’s Cloud Console and enter it here.")).mt(px(12.))).child(line().child(typed(t("Client ID (optional)"), &w.client)).child(typed(t("Client secret"), &w.secret)));
            }
        }
        if !w.identity.is_empty() {
            b = b.child(div().mt(px(14.)).p(px(12.)).rounded(px(8.)).border_1().border_color(k.accent).child(div().font_weight(FontWeight::SEMIBOLD).child(face(t("Is this the right server?")))).child(text(t("It identifies itself with the codes below. If you got a code from whoever runs it, one of them must match. VynK Files remembers them and warns you if they ever change."))).child(div().mt(px(8.)).font_family("Consolas").text_size(px(12.)).child(said("identity", w.identity.clone(), false))));
        }
        if !w.ready {
            b = b.child(text(t("The first time, VynK Files downloads a free helper called rclone (32 MB) from rclone.org and checks it.")).mt(px(12.)));
        }
        b = b.child(text(t("Passwords are kept encrypted on this PC, for your Windows account only.")).mt(px(12.)));
        let can = o.busy.is_empty() && !(w.server() && w.host.text(cx).trim().is_empty());
        let go = main("connect", t(if !w.identity.is_empty() { "Yes, connect" } else if w.server() { "Connect" } else { "Sign in" }), can).press(cx.listener(|s, _, w, cx| s.connect(w, cx)));
        Frame { name: t("Add a connection"), middle: b.into_any_element(), end: vec![go], ..Frame::new(t("Add a server or cloud account")) }
    }

    /// What another PC asks.
    pub fn draw_question(&self, id: u32, q: &Question, cx: &Cx) -> impl IntoElement {
        let k = c();
        let answer = |yes: bool| cx.listener(move |s: &mut Shell, _: &ClickEvent, w: &mut Window, cx: &mut Cx| s.answer_pc(id, yes, w, cx));
        let (name, title, b, yes) = match q {
            Question::Pair { name, code } => (t("Pair"), tf("Pair with {0}?", &[name]), body().child(text(t("Both PCs must show this code. Say yes only if they are the same."))).child(div().id("code").role(Role::Label).aria_label(code.clone()).my(px(14.)).text_size(px(30.)).text_center().font_family("Consolas").text_color(k.accent).child(code.clone()).seen()), t("The codes are the same")),
            Question::Take { name, files, bytes, first } => (t("Take files"), tf("{0} is sending you something", &[name]), body().child(said("what-comes", format!("{}, {}: {}", tn(*files, "{0} file", "{0} files"), size(*bytes), first.join(", ")), false)), t("Take it")),
        };
        deferred(div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(black().opacity(0.5)).child(div().id("question").when(rtl(), |d| d.text_right()).role(Role::AlertDialog).aria_label(name).w(px(460.)).p(px(22.)).rounded(px(12.)).border_1().border_color(k.line).bg(k.panel).shadow_lg().child(div().mb(px(12.)).child(letters(&title, 19.))).child(b).child(row().mt(px(16.)).justify_end().gap(px(8.)).child(plain("say-no", t("No"), true).press(answer(false))).child(main("say-yes", yes, true).press(answer(true)))).seen())).with_priority(4)
    }

    /// Says when a search can't see inside files: smart search is off, or still reading them.
    pub fn draw_smart_notice(&self, cx: &Cx) -> Option<AnyElement> {
        let i = self.info.as_ref()?;
        let k = c();
        let plate = |head: String, more: String| {
            let all = format!("{head} {more}");
            row().id("smart-notice").role(Role::Note).aria_label(all).flex_none().gap(px(14.)).px(px(14.)).py(px(9.)).rounded(px(9.)).border_1().border_color(k.line).bg(k.bg).child(div().flex_1().min_w_0().child(div().font_weight(FontWeight::SEMIBOLD).child(face(head))).when(!more.is_empty(), |d| d.child(text(more))))
        };
        if !i.settings.smart {
            return Some(plate(t("Only file names are searched."), t("Turn on smart search to find documents, photos and scans by what's in them. It downloads 23 MB once, and your files stay on this PC.")).child(main("smart-on", t("Turn on"), true).press(cx.listener(|s, _, w, cx| if let Some(mut n) = s.info.as_ref().map(|i| i.settings) {
                n.smart = true;
                if let Some(i) = &mut s.info
                    && i.doing.is_empty()
                {
                    i.doing = "looking";
                }
                s.set_library(n, w, cx);
            }))).seen());
        }
        if !i.doing.is_empty() {
            let head = format!("{}{}.", t(if i.doing == "learning" { "Learning what your files are about" } else { "Reading your files" }), if i.left > 0 { tf(": {0} to go", &[&count(i.left)]) } else { String::new() });
            return Some(plate(head, t("Searches may miss some until this is done.")).seen());
        }
        i.problem.as_ref().map(|p| plate(told(p), String::new()).seen())
    }
    pub fn answer_pc(&mut self, id: u32, yes: bool, window: &mut Window, cx: &mut Cx) {
        self.asked.retain(|q| q.0 != id);
        engine().answer(id, yes);
        self.focus.focus(window, cx);
        cx.notify();
    }
    /// The entries below the tags.
    pub fn draw_tools(&self, side: impl Fn(&'static str, &str) -> Stateful<Div>, cx: &Cx) -> Vec<AnyElement> {
        vec![
            side("chart-pie", "Disk space").press(cx.listener(|s, _, w, cx| s.open_space(String::new(), w, cx))),
            side("copy", "Duplicate files").press(cx.listener(|s, _, w, cx| s.open_twins(String::new(), w, cx))),
            side("arrow-down-wide-narrow", "Folder rules").press(cx.listener(|s, _, w, cx| {
                let here = s.pane().path().to_string();
                s.open_rules(here, w, cx);
            })),
            side("monitor-smartphone", "Other PCs").press(cx.listener(|s, _, w, cx| s.open_nearby(false, w, cx))),
            div().h(px(10.)).into_any_element(),
            side("settings", "Settings").press(cx.listener(|s, _, w, cx| s.open_settings(w, cx))),
        ]
    }
}

fn worded(w: &When) -> String {
    let n = |v: &f64| v.to_string();
    let (what, value) = match w {
        When::Any => return t("Every file"),
        When::Name(s) => ("name", s.clone()),
        When::Ending(s) => ("ending", s.clone()),
        When::Kind(k) => ("kind", named(&RULE_KINDS, k)),
        When::Larger(v) => ("larger", n(v)),
        When::Smaller(v) => ("smaller", n(v)),
        When::Older(v) => ("older", n(v)),
        When::Newer(v) => ("newer", n(v)),
    };
    format!("{} {value}", named(&CONDITIONS, what))
}
fn summary(r: &FolderRule) -> String {
    let last = |p: &Path| title(&p.to_string_lossy());
    let then = match &r.then {
        Then::Recycle => t("Recycle Bin"),
        Then::Rename { name } => name.clone(),
        Then::Move { to, sub } if sub.is_empty() => last(to),
        Then::Move { to, sub } => format!("{}\\{sub}", last(to)),
    };
    format!("{}: {} → {then}", last(&r.folder), r.when.iter().map(worded).collect::<Vec<_>>().join(", "))
}

type Box_ = (f32, f32, f32, f32);
struct Placed<'a> {
    block: &'a Block,
    folder: String,
    place: Box_,
}
const HEAD: f32 = 20.0;

/// Fills a box with blocks whose areas are as their sizes, as near to squares as they can be (Bruls, Huizing, van Wijk).
fn place(blocks: &[Block], whole: u64, (mut x, mut y, mut w, mut h): Box_) -> Vec<(&Block, Box_)> {
    let mut out = Vec::new();
    let scale = f64::from(w * h) / whole.max(1) as f64;
    let area = |b: &Block| (b.size as f64 * scale) as f32;
    let mut i = 0;
    while i < blocks.len() && w > 1.0 && h > 1.0 {
        let side = w.min(h);
        let (mut sum, mut worst, mut n) = (0.0, f32::INFINITY, i);
        // one more in this row for as long as that makes the blocks squarer
        while n < blocks.len() {
            let s = sum + area(&blocks[n]);
            let now = (side * side * area(&blocks[i]) / (s * s)).max(s * s / (side * side * area(&blocks[n])));
            if now > worst || now.is_nan() {
                break;
            }
            (worst, sum, n) = (now, s, n + 1);
        }
        if n == i {
            break;
        }
        let (thick, mut at) = (sum / side, 0.0);
        for b in &blocks[i..n] {
            let long = area(b) / thick;
            out.push((b, if w <= h { (x + at, y, long, thick) } else { (x, y + at, thick, long) }));
            at += long;
        }
        i = n;
        if w <= h {
            (y, h) = (y + thick, h - thick);
        } else {
            (x, w) = (x + thick, w - thick);
        }
    }
    out
}
/// Folders come before what is in them, so that it is drawn over them.
fn layout<'a>(b: &'a Block, path: &str, room: Box_, all: &mut Vec<Placed<'a>>) {
    for (block, p) in place(&b.inside, b.size, room) {
        let (x, y, w, h) = p;
        // files with two names are counted in both places, so that a folder may hold more than its own size
        let (w, h) = (w.min(room.0 + room.2 - x), h.min(room.1 + room.3 - y));
        if w < 3.0 || h < 3.0 {
            continue;
        }
        all.push(Placed { block, folder: path.into(), place: (x, y, w, h) });
        if !block.inside.is_empty() && w > 24.0 && h > HEAD + 12.0 {
            layout(block, &join(path, &block.name), (x + 3.0, y + HEAD, w - 6.0, h - HEAD - 3.0), all);
        }
    }
}


#[cfg(test)]
mod tests {
    use super::{place, Block};
    #[test]
    fn blocks_fill_their_box() {
        let leaf = |id, size| Block { id, name: id.to_string(), dir: false, size, kind: "other", inside: Vec::new() };
        let all = [leaf(1, 60), leaf(2, 25), leaf(3, 10), leaf(4, 5)];
        let placed = place(&all, 100, (0.0, 0.0, 200.0, 100.0));
        assert_eq!(placed.len(), 4);
        for (b, (x, y, w, h)) in &placed {
            assert!((w * h - b.size as f32 * 200.0).abs() < 1.0, "the area is as the size");
            assert!(*x >= 0.0 && *y >= 0.0 && x + w <= 200.01 && y + h <= 100.01, "inside the box");
        }
    }
}
