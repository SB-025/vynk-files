//! How the window looks. What it does is in `shell.rs`.
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Sizable, v_virtual_list};
use gpui_kit::prelude::*;
use gpui_kit::*;
use vynk_core::session::Row;
use vynk_core::tags;
use vynk_core::view::SortKey;

use crate::keys;
use crate::lines::Line;
use crate::look::{c, face, far, file_icon, flow, hint, icon, letters, place_icon, tag_colour, DISPLAY};
use crate::paths::*;
use crate::shell::*;
use crate::words::{count, rtl, size, t, told, tf, when};

/// Things beside each other, from the right in languages that are read that way.
pub fn row() -> Div {
    let d = div().flex().items_center();
    if rtl() { d.flex_row_reverse() } else { d }
}
type Cx<'a> = Context<'a, Shell>;

/// The end of what is said about something: it can also be found by the tests.
pub trait Seen: Sized {
    fn seen(self) -> AnyElement;
    fn press(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement;
}
impl Seen for Stateful<Div> {
    fn seen(self) -> AnyElement {
        self.test_support().into_any_element()
    }
    fn press(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
        self.on_click(f).seen()
    }
}

/// A button with only a picture.
fn tool(id: impl Into<ElementId>, picture: &str, name: String, on: bool, can: bool) -> Stateful<Div> {
    let k = c();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name.clone())
        .size(px(32.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .when(can, |d| d.hover(|d| d.bg(c().hover)))
        .when(!can, |d| d.opacity(0.35))
        .child(icon(picture, 17., if on { k.accent } else { k.text }))
        .tooltip(hint(name))
}
/// A button with words.
pub fn button(id: impl Into<ElementId>, name: String, main: bool) -> Stateful<Div> {
    let k = c();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name.clone())
        .h(px(32.))
        .px(px(14.))
        .flex()
        .items_center()
        .rounded(px(7.))
        .when(main, |d| d.bg(k.accent).text_color(k.panel).font_weight(FontWeight::SEMIBOLD))
        .when(!main, |d| d.border_1().border_color(k.line))
        .hover(|d| d.opacity(0.85))
        .child(face(name))
}
pub fn link(id: impl Into<ElementId>, name: String) -> Stateful<Div> {
    div().id(id).role(Role::Button).aria_label(name.clone()).flex_none().text_color(c().accent).hover(|d| d.opacity(0.8)).child(face(name))
}
pub fn cross(id: impl Into<ElementId>, name: String) -> Stateful<Div> {
    small(id, "x", name)
}
fn small(id: impl Into<ElementId>, picture: &str, name: String) -> Stateful<Div> {
    div().id(id).role(Role::Button).aria_label(name.clone()).size(px(22.)).flex_none().flex().items_center().justify_center().rounded(px(5.)).hover(|d| d.bg(c().line)).child(icon(picture, 13., c().soft)).tooltip(hint(name))
}
pub fn cut_off(d: Div) -> Div {
    d.overflow_hidden().whitespace_nowrap().text_ellipsis()
}
fn target(d: StyleRefinement) -> StyleRefinement {
    d.bg(c().sel).border_color(c().accent)
}

impl Shell {
    fn with_key(&self, text: &str, command: &str) -> String {
        let k = keys::key_of(&self.store.keys, command);
        if k.is_empty() { t(text) } else { format!("{} ({k})", t(text)) }
    }
    /// Takes files that are let go over it.
    pub fn takes(&self, d: Stateful<Div>, to: &str, cx: &Cx) -> Stateful<Div> {
        if to.is_empty() || parse_search(to).is_some() {
            return d;
        }
        let (a, b) = (to.to_string(), to.to_string());
        let (x, y) = (a.clone(), a.clone());
        d.on_drag_move(cx.listener(move |s, e: &DragMoveEvent<Dragged>, _, cx| if e.bounds.contains(&e.event.position) { s.hover(&x, true, cx) }))
            .on_drag_move(cx.listener(move |s, e: &DragMoveEvent<ExternalPaths>, _, cx| if e.bounds.contains(&e.event.position) { s.hover(&y, false, cx) }))
            .drag_over::<Dragged>(|d, _, _, _| target(d))
            .drag_over::<ExternalPaths>(|d, _, _, _| target(d))
            .on_drop(cx.listener(move |s, d: &Dragged, w, cx| {
                cx.stop_propagation();
                s.dropped_inside(d, a.clone(), w, cx);
            }))
            .on_drop(cx.listener(move |s, d: &ExternalPaths, w, cx| {
                cx.stop_propagation();
                s.dropped(d.paths().to_vec(), b.clone(), false, w, cx);
            }))
    }

    fn hover(&mut self, to: &str, inside: bool, cx: &mut Cx) {
        let new = Some((to.to_string(), inside));
        if self.over != new {
            self.over = new;
            cx.notify();
        }
    }

    // -------------------------------------------------------------- tabs
    fn draw_tabs(&self, cx: &Cx) -> impl IntoElement {
        let k = c();
        row().h(px(40.)).px_2().pt(px(6.)).gap(px(2.)).flex_none().children(self.tabs.iter().enumerate().map(|(i, tab)| {
            let (id, on, pinned) = (tab.id, i == self.active, tab.pinned);
            let name = tab.panes.iter().map(|p| title(p.path())).collect::<Vec<_>>().join(" | ");
            let full = tab.panes.iter().map(|p| if p.path().is_empty() || p.searching() { title(p.path()) } else { p.path().into() }).collect::<Vec<_>>().join("\n");
            let to = tab.panes[tab.focus].path().to_string();
            let d = div()
                .id(("tab", id as usize))
                .role(Role::Tab)
                .aria_label(name.clone())
                .aria_selected(on)
                .h(px(34.))
                .min_w(px(60.))
                .max_w(px(200.))
                .flex_1()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(12.))
                .pr(px(6.))
                .rounded_t(px(8.))
                .border_1()
                .border_color(transparent_black())
                .text_color(if on { k.text } else { k.soft })
                .when(on, |d| d.bg(k.panel))
                .when(!on, |d| d.hover(|d| d.bg(c().hover)))
                .child(cut_off(div().flex_1()).child(face(name.clone())))
                .child(if pinned {
                    small(("unpin", id as usize), "pin", t("Unpin tab")).press(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.pin(id, w, cx);
                    }))
                } else {
                    cross(("close", id as usize), t("Close tab")).press(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.close_tab(id, w, cx);
                    }))
                })
                .tooltip(hint(full))
                .on_drag(DraggedTab(id, name.clone().into()), {
                    let shell = cx.weak_entity();
                    move |d, _, _, cx| {
                        let (id, name) = (d.0, d.1.clone());
                        let _ = shell.update(cx, |s, _| s.pulled = Some(id));
                        cx.new(|_| Ghost(name))
                    }
                })
                .drag_over::<DraggedTab>(|d, _, _, _| d.bg(c().sel))
                .on_drop(cx.listener(move |s, d: &DraggedTab, w, cx| s.move_tab(d.0, id, w, cx)))
                .on_mouse_down(MouseButton::Left, cx.listener(move |s, _, w, cx| {
                    if let Some(i) = s.tabs.iter().position(|t| t.id == id) {
                        s.show_tab(i, w, cx);
                    }
                }))
                .on_mouse_down(MouseButton::Right, cx.listener(move |s, e: &MouseDownEvent, _, cx| s.tab_menu(id, e.position, cx)))
                .on_mouse_down(MouseButton::Middle, cx.listener(move |s, _, w, cx| if !pinned { s.close_tab(id, w, cx) }));
            self.takes(d, &to, cx).seen()
        }))
        .child(tool("new-tab", "plus", self.with_key("New tab", "newTab"), false, true).press(cx.listener(|s, _, w, cx| s.command("newTab", w, cx))))
    }

    // -------------------------------------------------------------- the side
    fn side(&self, path: &str, name: String, picture: &str, cx: &Cx) -> Stateful<Div> {
        let k = c();
        let on = self.pane().path() == path;
        let (to, tab) = (path.to_string(), path.to_string());
        let d = row()
            .id(SharedString::from(format!("side {path}")))
            .role(Role::Button)
            .aria_label(name.clone())
            .h(px(29.))
            .flex_none()
            .px(px(10.))
            .gap(px(10.))
            .rounded(px(7.))
            .border_1()
            .border_color(transparent_black())
            .when(on, |d| d.bg(k.sel))
            .when(!on, |d| d.hover(|d| d.bg(c().hover)))
            .child(icon(picture, 17., if on { k.accent } else { k.soft }))
            .child(cut_off(div().flex_1()).when(rtl(), |d| d.text_right()).child(face(name)))
            .on_click(cx.listener(move |s, _, w, cx| s.go(to.clone(), w, cx)))
            .on_mouse_down(MouseButton::Middle, cx.listener(move |s, _, w, cx| s.open_tab(&tab, w, cx)));
        self.takes(d, path, cx)
    }
    fn draw_side(&self, cx: &Cx) -> impl IntoElement {
        let head = |text: &str| div().mx(px(10.)).mt(px(14.)).mb(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(c().soft).when(rtl(), |d| d.text_right()).child(face(t(text)));
        let mut all: Vec<AnyElement> = vec![self.side("", t("Home"), "house", cx).seen()];
        let s = &self.store;
        if !s.favourites.is_empty() {
            all.push(head("Favourites").into_any_element());
        }
        for p in &s.favourites {
            let gone = p.clone();
            all.push(self.side(p, title(p), "folder", cx).child(cross(SharedString::from(format!("unstar {p}")), t("Remove from favourites. The folder isn't deleted.")).press(cx.listener(move |s, _, _, cx| {
                cx.stop_propagation();
                s.favourite(gone.clone(), cx);
            }))).seen());
        }
        all.push(head("Folders").into_any_element());
        for p in &self.home.places {
            all.push(self.side(&p.path.to_string_lossy(), t(&p.name), place_icon(p.kind), cx).seen());
        }
        all.push(self.side(BIN, t("Recycle Bin"), "trash", cx).seen());
        all.push(head("Drives").into_any_element());
        for d in &self.home.drives {
            let line = self.side(&d.path.to_string_lossy(), d.name.clone(), place_icon(d.kind), cx);
            let path = d.path.clone();
            all.push(if self.home.discs.contains(&d.path) {
                line.child(cross(SharedString::from(format!("eject {}", d.name)), t("Eject. The disc image file stays.")).press(cx.listener(move |s, _, w, cx| {
                    cx.stop_propagation();
                    s.eject(path.clone(), w, cx);
                }))).seen()
            } else {
                line.seen()
            });
        }
        if !self.phones.is_empty() {
            all.push(head("Phones").into_any_element());
        }
        for p in &self.phones {
            all.push(self.side(&p.path.to_string_lossy(), p.name.clone(), "smartphone", cx).seen());
        }
        all.push(head("Cloud and servers").into_any_element());
        for p in &self.home.clouds {
            all.push(self.side(&p.path.to_string_lossy(), p.name.clone(), place_icon(p.kind), cx).seen());
        }
        for p in &self.home.remotes {
            let (path, name) = (p.path.to_string_lossy().into_owned(), p.name.clone());
            all.push(self.side(&path, p.name.clone(), place_icon(p.kind), cx).child(cross(SharedString::from(format!("disconnect {name}")), tf("Remove the connection {0}", &[&name])).press(cx.listener({
                let path = path.clone();
                move |s, _, _, cx| {
                    cx.stop_propagation();
                    s.disconnect(name.clone(), path.clone(), cx);
                }
            }))).seen());
        }
        let plain = |picture: &'static str, name: &str| row().id(SharedString::from(format!("tool {name}"))).role(Role::Button).aria_label(t(name)).h(px(29.)).flex_none().px(px(11.)).gap(px(10.)).rounded(px(7.)).hover(|d| d.bg(c().hover)).child(icon(picture, 17., c().soft)).child(cut_off(div().flex_1()).when(rtl(), |d| d.text_right()).child(face(t(name))));
        all.push(plain("circle-plus", "Add…").press(cx.listener(|s, _, w, cx| s.open_connect(w, cx))));
        let smart = self.smart();
        if !smart.is_empty() {
            all.push(head("Smart folders").into_any_element());
        }
        for f in &smart {
            let path = f.path.clone();
            all.push(self.side(&f.path, f.name.clone(), "sparkles", cx).child(cross(SharedString::from(format!("forget {}", f.path)), t("Remove from this list. No files are deleted.")).press(cx.listener(move |s, _, _, cx| {
                cx.stop_propagation();
                let left = s.smart().into_iter().filter(|x| x.path != path).collect();
                s.keep_smart(left, cx);
            }))).seen());
        }
        all.push(head("Tags").into_any_element());
        all.push(row().px(px(10.)).py(px(6.)).gap(px(10.)).children(tags::COLOURS.iter().map(|n| {
            let path = search_path("", &format!("tag:{n}"));
            dot(n, tf("Everything tagged {0}", &[&colour_name(n)]), self.pane().path() == path).press(cx.listener(move |s, _, w, cx| s.go(path.clone(), w, cx)))
        })).into_any_element());
        all.push(head("Tools").into_any_element());
        all.extend(self.draw_tools(plain, cx));
        div().relative().w(px(224.)).flex_none().h_full().child(div().id("sidebar").size_full().p_2().overflow_y_scroll().track_scroll(&self.sidebar).flex().flex_col().children(all)).vertical_scrollbar(&self.sidebar)
    }

    // -------------------------------------------------------------- a pane
    fn draw_toolbar(&self, p: &Pane, cx: &Cx) -> impl IntoElement {
        let k = c();
        let (id, home) = (p.id, p.path().is_empty());
        let half = self.tab().panes.len() == 2;
        let can = !home && !p.searching() && !p.fixed() && !p.is_bin();
        let go = |n: &'static str| cx.listener(move |s: &mut Shell, _: &ClickEvent, w: &mut Window, cx: &mut Cx| {
            s.focus_pane(id, cx);
            s.command(n, w, cx);
        });
        let (back, forth) = if rtl() { ("arrow-right", "arrow-left") } else { ("arrow-left", "arrow-right") };
        row()
            .h(px(48.))
            .flex_none()
            .px_2()
            .gap(px(2.))
            .child(tool("back", back, self.with_key("Back", "back"), false, p.at > 0).press(go("back")))
            .child(tool("forward", forth, self.with_key("Forward", "forward"), false, p.at + 1 < p.history.len()).press(go("forward")))
            .child(tool("up", "arrow-up", self.with_key("Up", "up"), false, !home).press(go("up")))
            .when(!half, |d| d.child(tool("refresh", "rotate-cw", self.with_key("Refresh", "refresh"), false, !home).press(go("refresh"))))
            .child(self.draw_address(p, cx))
            .when(!home, |d| {
                let tiles = p.look == Look::Tiles;
                let dim = !p.spec.show_hidden;
                let d = d.child(self.draw_search(p, false, cx));
                if half {
                    return d.child(tool("more", "ellipsis", t("More options…"), false, true).press(cx.listener(move |s, e: &ClickEvent, _, cx| {
                        s.focus_pane(id, cx);
                        s.more_menu(e.position(), cx);
                    })));
                }
                d.child(tool("new-folder", "folder-plus", self.with_key("New folder", "newFolder"), false, can).press(go("newFolder")))
                    .child(tool("hidden", if dim { "eye-off" } else { "eye" }, self.with_key(if dim { "Show hidden items" } else { "Hide hidden items" }, "hidden"), !dim, true).press(go("hidden")))
                    .child(tool("look", if tiles { "list" } else { "layout-grid" }, self.with_key(if tiles { "Show as a list" } else { "Show as pictures" }, if tiles { "list" } else { "tiles" }), false, true).press(go(if tiles { "list" } else { "tiles" })))
                    .child(tool("columns", "columns-3", self.with_key(if p.look == Look::Columns { "Show as a list" } else { "Show in columns" }, "columns"), p.look == Look::Columns, true).press(go(if p.look == Look::Columns { "list" } else { "columns" })))
                    .child(tool("group", "rows-3", t("Group the items"), p.grouped(), true).press(cx.listener(move |s, e: &ClickEvent, _, cx| {
                        s.focus_pane(id, cx);
                        s.group_menu(e.position(), cx);
                    })))
                    .child(tool("details-button", "info", self.with_key(if self.store.details { "Hide details" } else { "Show details" }, "details"), self.store.details, true).press(go("details")))
            })
            .when(self.tab().panes.len() == 2, |d| {
                let on = self.tab().comparing;
                d.child(tool("compare", "git-compare-arrows", self.with_key(if on { "Stop comparing" } else { "Compare the two folders" }, "compare"), on, true).press(go("compare")))
            })
            .child({
                let two = self.tab().panes.len() == 2;
                tool("panes", "columns-2", self.with_key(if two { "Close the other pane" } else { "Two panes side by side" }, "panes"), two, true).press(go("panes"))
            })
            .text_color(k.text)
    }
    fn draw_address(&self, p: &Pane, cx: &Cx) -> impl IntoElement {
        let k = c();
        let id = p.id;
        let frame = row().id("address").flex_1().min_w(px(80.)).h(px(32.)).mx(px(6.)).px(px(6.)).overflow_hidden().rounded(px(7.)).border_1().border_color(k.line).bg(k.bg);
        if p.typing_path {
            return frame.border_color(k.accent).child(div().flex_1().child(Input::new(&p.address).appearance(false).small().aria_label(t("Type a folder or path")))).into_any_element();
        }
        let crumb = |i: usize, name: String, to: Option<String>, cx: &Cx| {
            let d = div().id(("crumb", i)).role(Role::Button).aria_label(name.clone()).px(px(6.)).h(px(24.)).flex().items_center().rounded(px(5.)).border_1().border_color(transparent_black()).whitespace_nowrap().hover(|d| d.bg(c().hover)).child(face(name));
            match to {
                Some(to) => {
                    let go = to.clone();
                    self.takes(d, &to, cx).press(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.focus_pane(id, cx);
                        s.go(go.clone(), w, cx);
                    }))
                }
                None => d.seen(),
            }
        };
        let house = div().id("to-home").role(Role::Button).aria_label(t("Home")).p(px(5.)).rounded(px(5.)).hover(|d| d.bg(c().hover)).child(icon("house", 15., k.soft));
        let mut parts = vec![house.press(cx.listener(move |s, _, w, cx| {
            cx.stop_propagation();
            s.focus_pane(id, cx);
            s.go("", w, cx);
        }))];
        let path = parse_search(p.path()).map_or(p.path(), |s| s.1);
        let all = if path.is_empty() { Vec::new() } else { crumbs(path) };
        // the last ones say the most, so in a deep folder the first go
        let mut room = p.width - if self.tab().panes.len() == 2 { 380. } else { 640. };
        let mut skip = all.len().saturating_sub(1);
        for (i, (name, _)) in all.iter().enumerate().rev() {
            room -= name.chars().count() as f32 * 7.2 + 28.;
            if room < 0. {
                break;
            }
            skip = i;
        }
        for (i, (name, to)) in all.into_iter().enumerate().skip(skip) {
            parts.push(icon("chevron-right", 13., k.soft).into_any_element());
            parts.push(crumb(i + 1, name, Some(to), cx).into_any_element());
        }
        if p.searching() {
            parts.push(icon("chevron-right", 13., k.soft).into_any_element());
            parts.push(crumb(99, title(p.path()), None, cx).into_any_element());
        }
        frame.children(parts).press(cx.listener(move |s, _, w, cx| {
            s.focus_pane(id, cx);
            s.type_path(w, cx);
        }))
    }
    fn draw_search(&self, p: &Pane, wide: bool, cx: &Cx) -> Div {
        let k = c();
        let full = !p.search.read(cx).value().is_empty();
        row()
            .w(px(if wide { 560. } else if self.tab().panes.len() == 2 { 112. } else { 200. }))
            .h(px(if wide { 44. } else { 32. }))
            .flex_none()
            .px(px(8.))
            .gap(px(6.))
            .rounded(px(if wide { 10. } else { 7. }))
            .border_1()
            .border_color(k.line)
            .bg(k.bg)
            .child(icon("search", 15., k.soft))
            .child(div().flex_1().min_w_0().child(Input::new(&p.search).appearance(false).small().aria_label(t("Search"))))
            .when(full, |d| d.child(cross("clear-search", t("Clear search")).press(cx.listener(|s, _, w, cx| s.clear_search(w, cx)))))
    }

    fn draw_home(&self, p: &Pane, cx: &Cx) -> impl IntoElement {
        let k = c();
        let head = |text: &str| div().mt(px(24.)).mb(px(10.)).child(letters(&t(text), 17.));
        let card = |path: String, name: String, picture: &str, cx: &Cx| {
            let go = path.clone();
            let d = row()
                .id(SharedString::from(format!("card {path}")))
                .role(Role::Button)
                .aria_label(name.clone())
                .w(px(210.))
                .min_h(px(54.))
                .px(px(14.))
                .py(px(8.))
                .gap(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(k.line)
                .bg(k.bg)
                .hover(|d| d.border_color(c().accent))
                .child(icon(picture, 22., k.accent))
                .on_click(cx.listener(move |s, _, w, cx| s.go(go.clone(), w, cx)));
            (self.takes(d, &path, cx), cut_off(div()).child(face(name)))
        };
        let mut body = div().id("home").size_full().overflow_y_scroll().px(px(28.)).pt(px(26.)).pb(px(30.)).child(row().justify_center().child(self.draw_finder(p, cx))).children(self.draw_smart_notice(cx).map(|n| row().justify_center().mt(px(16.)).child(div().w(px(620.)).child(n)))).child(head("Favourites"));
        body = if self.store.favourites.is_empty() {
            body.child(div().text_color(k.soft).child(face(t("Right-click a folder you use a lot and choose “Add to favourites”. It will be here and in the sidebar."))))
        } else {
            body.child(row().flex_wrap().gap(px(10.)).children(self.store.favourites.iter().map(|f| {
                let (d, name) = card(f.clone(), title(f), "folder", cx);
                d.child(name)
            })))
        };
        body.child(head("Folders"))
            .child(row().flex_wrap().gap(px(10.)).children(self.home.places.iter().map(|p| {
                let (d, name) = card(p.path.to_string_lossy().into_owned(), t(&p.name), place_icon(p.kind), cx);
                d.child(name)
            })))
            .child(head("Drives"))
            .child(row().flex_wrap().gap(px(10.)).children(self.home.drives.iter().map(|v| {
                let (d, name) = card(v.path.to_string_lossy().into_owned(), v.name.clone(), place_icon(v.kind), cx);
                let used = if v.total > 0 { 1.0 - v.free as f32 / v.total as f32 } else { 0.0 };
                d.child(div().flex_1().min_w_0().flex().flex_col().gap(px(5.)).child(name).when(v.total > 0, |d| {
                    d.child(div().h(px(4.)).w_full().rounded(px(2.)).bg(k.line).child(div().h_full().rounded(px(2.)).w(relative(used)).bg(if used > 0.9 { k.warn } else { k.accent })))
                        .child(div().text_size(px(11.)).text_color(k.soft).child(face(tf("{0} free of {1}", &[&size(v.free), &size(v.total)]))))
                }))
            })))
    }
    /// The search box on Home, with the files used last or the names found below it.
    fn draw_finder(&self, p: &Pane, cx: &Cx) -> impl IntoElement {
        let k = c();
        let (names, list) = self.found(cx);
        let drop = (!list.is_empty()).then(|| {
            let lines = list.iter().enumerate().map(|(i, h)| {
                let path = h.path.to_string_lossy().into_owned();
                let (name, dir) = (title(&path), parent(&path));
                let at = dir.clone();
                row()
                    .id(("found", i))
                    .role(Role::Button)
                    .aria_label(name.clone())
                    .h(px(44.))
                    .px(px(10.))
                    .gap(px(12.))
                    .rounded(px(7.))
                    .when(self.finder.on == Some(i), |d| d.bg(k.sel))
                    .hover(|d| d.bg(c().hover))
                    .child(file_icon(&name, h.dir, 22.))
                    .child(div().flex_1().min_w_0().child(cut_off(div()).child(face(name))).child(cut_off(div()).text_size(px(11.)).text_color(k.soft).child(if names { dir } else { format!("{} · {}", title(&dir), when(h.at)) })))
                    .child(tool(("in-folder", i), "folder-open", t("Show in its folder"), false, true).press(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.go(at.clone(), w, cx);
                    })))
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .press(cx.listener(move |s, _, w, cx| s.finder_open(i, w, cx)))
            });
            deferred(
                div().absolute().top(px(50.)).left_0().w_full().p(px(6.)).rounded(px(10.)).border_1().border_color(k.line).bg(k.bg).shadow_lg().occlude()
                    .child(div().px(px(8.)).py(px(6.)).child(letters(&t(if names { "On this PC" } else { "Recent files" }), 14.)))
                    .children(lines)
                    .when(names, |d| d.child(div().px(px(10.)).py(px(6.)).text_size(px(12.)).text_color(k.soft).child(face(t("Press Enter for everything, also by what is in files.")))))
                    .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                        s.finder.open = false;
                        cx.notify();
                    })),
            )
        });
        div().relative().child(self.draw_search(p, true, cx)).children(drop)
    }

    fn draw_notes(&self, p: &Pane, cx: &Cx) -> Vec<AnyElement> {
        let id = p.id;
        let line = |text: String| row().id(SharedString::from(text.clone())).role(Role::Note).aria_label(text.clone()).px(px(14.)).pb(px(8.)).gap(px(12.)).flex_none().text_color(c().soft).child(face(text));
        let mut out = Vec::new();
        if p.searching()
            && let Some(n) = self.draw_smart_notice(cx)
        {
            out.push(div().id("smart-place").px(px(14.)).pb(px(8.)).flex_none().child(n));
        }
        if let Some(a) = p.packed().filter(|_| p.status.error.as_deref() != Some("password")) {
            out.push(line(tf("You’re looking inside {0}.", &[&title(a)])).child(link("unpack", t("Unpack all")).press(cx.listener(|s, _, w, cx| s.zip(true, "zip", w, cx)))));
        }
        if p.is_bin() && p.status.total > 0 {
            out.push(line(t("What you deleted stays here until you empty the Recycle Bin.")).child(link("restore-all", t("Restore everything")).press(cx.listener(|s, _, w, cx| s.restore(true, w, cx)))).child(link("empty-bin", t("Empty the Recycle Bin…")).press(cx.listener(|s, _, _, cx| s.erase(true, cx)))));
        }
        if !p.spec.filter.is_empty() {
            out.push(line(t("Showing matches in this folder only.")).when(!p.far(), |d| d.child(link("deeper", t("Search subfolders too (Enter)")).press(cx.listener(move |s, _, w, cx| {
                s.focus_pane(id, cx);
                s.search_deep(w, cx);
            })))));
        }
        if let Some((text, _)) = parse_search(p.path()).filter(|s| !s.0.starts_with("tag:")) {
            let known = self.smart().iter().any(|f| f.path == p.path());
            let d = line(told(&p.understood));
            out.push(if known {
                d.child(face(t("Saved as a smart folder")))
            } else {
                let f = crate::store::Smart { name: text.into(), path: p.path().into() };
                d.child(link("keep-search", t("Save as a smart folder")).press(cx.listener(move |s, _, _, cx| {
                    let mut all = s.smart();
                    all.push(f.clone());
                    s.keep_smart(all, cx);
                })))
            });
        }
        if self.tab().comparing
            && let Some(o) = self.tab().panes.iter().find(|o| o.id != p.id).filter(|o| !o.path().is_empty() && !o.searching() && !p.searching())
        {
            let n = |how: &str| Self::differ(p, how).len();
            let told: Vec<String> = [("only", "{0} only here"), ("newer", "{0} newer here"), ("older", "{0} older here"), ("differs", "{0} different")].iter().filter(|w| n(w.0) > 0).map(|w| tf(w.1, &[&count(n(w.0))])).collect();
            let name = title(o.path());
            let d = line(if told.is_empty() { tf("Everything here is in {0} too.", &[&name]) } else { told.join(", ") + "." });
            out.push(if n("only") + n("newer") > 0 {
                d.child(link("lacks", tf("Select what {0} lacks", &[&name])).press(cx.listener(move |s, _, w, cx| {
                    if let Some(p) = s.find(id) {
                        p.ids = Self::differ(p, "only").into_iter().chain(Self::differ(p, "newer")).collect();
                    }
                    s.focus_pane(id, cx);
                    s.focus.focus(w, cx);
                    cx.notify();
                })))
            } else {
                d
            });
        }
        out.into_iter().map(Seen::seen).collect()
    }

    fn draw_head(&self, p: &Pane, cx: &Cx) -> impl IntoElement {
        let k = c();
        let id = p.id;
        let place = p.searching() || p.is_bin();
        let head = |key: SortKey, name: &str, wide: Option<f32>, cx: &Cx| {
            let on = p.spec.sort == key;
            row().id(SharedString::from(format!("sort {name}"))).role(Role::Button).aria_label(t(name)).gap(px(4.)).h_full().hover(|d| d.text_color(c().text)).child(face(t(name))).when(on, |d| d.child(icon(if p.spec.desc { "arrow-down" } else { "arrow-up" }, 13., k.accent))).map(|d| match wide {
                    Some(n) => d.w(px(n)),
                    None => d.flex_1(),
                })
                .when(key == SortKey::Size, |d| d.justify_end())
                .press(cx.listener(move |s, _, w, cx| s.sort_by(id, key, w, cx)))
        };
        row()
            .h(px(30.))
            .flex_none()
            .px(px(14.))
            .border_b_1()
            .border_color(k.line)
            .text_color(k.soft)
            .child(head(SortKey::Name, "Name", None, cx))
            .when(!p.in_columns(), |d| d.child(head(SortKey::Modified, if p.is_bin() { "Deleted" } else { "Modified" }, Some(MODIFIED), cx))
            .when(place || p.width >= SLIM, |d| d.child(if place { div().w(px(PLACE)).child(face(t(if p.is_bin() { "Was in" } else { "Location" }))).into_any_element() } else { head(SortKey::Type, "Type", Some(KIND), cx) }))
            .child(head(SortKey::Size, "Size", Some(SIZE), cx)))
    }

    /// The picture of a file: its content, its icon, or a drawn one until that is there.
    fn thumb(&mut self, p: &Path_, r: &Row, px_: f32) -> AnyElement {
        let plain = file_icon(&r.name, r.dir, px_ * if px_ > 40. { 0.8 } else { 0.9 });
        let full = join(r.folder.as_deref().unwrap_or(&p.path), &r.name);
        let kind = ext(&r.name);
        // programs show their own sign, and pictures and films themselves
        let own = matches!(kind.as_str(), "exe" | "lnk" | "ico" | "msi" | "url" | "appref-ms");
        let seen = vynk_core::ask::IMAGES.contains(&kind.as_str()) || matches!(kind.as_str(), "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" | "pdf" | "psd" | "cr2" | "nef" | "arw" | "dng" | "docx" | "pptx" | "xlsx");
        let picture = if r.dir || p.plain || !(own || (seen && kind != "svg")) { None } else { self.picture(full, r.modified, if px_ > 100. { 352 } else if px_ > 40. { 176 } else { 40 }, own) };
        div()
            .size(px(px_))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(match picture {
                Some(i) => img(i).max_w(px(px_)).max_h(px(px_)).rounded(px(if px_ > 40. { 4. } else { 2. })).object_fit(ObjectFit::Contain).into_any_element(),
                None => plain.into_any_element(),
            })
            .into_any_element()
    }

    pub fn big(&mut self, path: &str, plain: bool, r: &Row) -> AnyElement {
        self.thumb(&Path_ { pane: 0, path: path.into(), plain, active: false }, r, 176.)
    }
    fn draw_item(&mut self, info: &Path_, at: usize, r: Row, tiles: bool, cx: &Cx) -> AnyElement {
        let k = c();
        let pane = info.pane;
        let picture = self.thumb(info, &r, if tiles { 88. } else { 20. });
        let Some(p) = self.find(pane) else { return div().into_any_element() };
        let (on, focused, mark) = (p.ids.contains(&r.id), p.focus.is_some_and(|f| f.1 == r.id), p.marks.get(&r.id).copied());
        let (bin, away, found) = (p.is_bin(), p.away(), p.searching());
        let (columns, broad) = (p.in_columns(), p.width >= SLIM);
        let full = p.full(&r);
        let renaming = self.renaming.as_ref().filter(|e| e.pane == pane && e.row.id == r.id).map(|e| e.input.clone());
        let drag = Dragged { pane, text: if on && self.find(pane).is_some_and(|p| p.ids.len() > 1) { crate::words::items(self.find(pane).map_or(0, |p| p.ids.len())).into() } else { r.name.clone().into() } };
        let name = match &renaming {
            Some(i) => div().flex_1().min_w_0().w_full().rounded(px(4.)).border_1().border_color(k.accent).bg(k.panel).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(Input::new(i).appearance(false).small().aria_label(t("New name"))),
            None if tiles => div().w_full().text_center().line_height(px(16.)).line_clamp(2).text_ellipsis().child(face(r.name.clone())),
            None => cut_off(div()).child(face(r.name.clone())),
        };
        let extra = [
            r.tag.map(|c| div().size(px(9.)).flex_none().rounded_full().bg(tag_colour(c)).into_any_element()),
            mark.map(|m| div().flex_none().text_size(px(11.)).text_color(if m == "older" { k.soft } else { k.accent }).child(face(t(match m { "only" => "only here", "newer" => "newer", "older" => "older", _ => "different" }))).into_any_element()),
        ];
        let label = r.name.clone();
        let (row1, row2) = (r.clone(), r.clone());
        let d = row()
            .id(("item", r.id as usize))
            .role(Role::ListBoxOption)
            .aria_label(label)
            .aria_selected(on)
            .rounded(px(5.))
            .border_1()
            .border_color(if focused && info.active { k.accent } else { transparent_black().into() })
            .when(on, |d| d.bg(k.sel))
            .when(!on, |d| d.hover(|d| d.bg(c().hover)))
            .when(r.hidden, |d| d.opacity(0.6));
        let d = if tiles {
            d.w(px(TILE.0 - 6.)).h(px(TILE.1 - 6.)).flex_col().p(px(6.)).gap(px(6.))
                .relative()
                .child(picture)
                .child(name)
                // in the corner, so that both lines of a long name fit
                .child(row().absolute().top(px(6.)).right(px(6.)).gap(px(4.)).px(px(3.)).rounded(px(4.)).bg(k.panel).children(extra.into_iter().flatten()))
        } else {
            let kind = if bin { r.note.clone().unwrap_or_default() } else if let Some(f) = &r.folder { f.clone() } else if r.dir { t("Folder") } else { Some(ext(&r.name).to_uppercase()).filter(|e| !e.is_empty()).unwrap_or_else(|| t("File")) };
            let wide = if bin || found { PLACE } else { KIND };
            let note = r.note.clone().filter(|_| !bin && renaming.is_none());
            d.w_full()
                .h_full()
                .px(px(9.))
                .child(row().flex_1().min_w_0().gap(px(10.)).pr(px(12.)).child(picture).child(name).children(extra.into_iter().flatten()).children(note.map(|n| cut_off(div().flex_1()).text_size(px(12.)).text_color(k.soft).child(face(n)))))
                .when(!columns, |d| d.child(cut_off(div().w(px(MODIFIED)).flex_none()).text_color(k.soft).child(when(r.modified)))
                .when(bin || found || broad, |d| d.child(cut_off(div().w(px(wide)).flex_none()).pr(px(8.)).text_color(k.soft).child(face(kind))))
                .child(div().w(px(SIZE)).flex_none().text_color(k.soft).map(far).child(if r.dir { String::new() } else { size(r.size) })))
        };
        let press = cx.listener(move |s, e: &MouseDownEvent, w, cx| {
            s.on_item = true; // the list behind it hears of this press as well; stopping it here would stop dragging too
            s.mouse_down(pane, at, &row1, e, w, cx);
        });
        let press = Rc::new(press);
        let (a, b) = (press.clone(), press.clone());
        let d = d
            .on_mouse_down(MouseButton::Left, move |e, w, cx| press(e, w, cx))
            .on_mouse_down(MouseButton::Middle, move |e, w, cx| a(e, w, cx))
            .on_mouse_down(MouseButton::Right, move |e, w, cx| b(e, w, cx))
            .on_mouse_up(MouseButton::Left, cx.listener(|s, _, w, cx| s.mouse_up(w, cx)))
            .on_mouse_up(MouseButton::Right, cx.listener(move |s, e: &MouseUpEvent, _, cx| {
                cx.stop_propagation();
                s.file_menu(Some(row2.clone()), e.position, cx);
            }));
        let d = if found || bin { d.tooltip(hint(full.clone())) } else { d };
        let d = if bin || renaming.is_some() {
            d
        } else {
            let shell = cx.weak_entity();
            d.on_drag(drag, |d, _, _, cx| cx.new(|_| Ghost(d.text.clone()))).external_drag_payload(move |d: &Dragged, _, cx| {
                // things that aren't on the disk have to be brought there first
                let s = shell.upgrade()?;
                let p = s.read(cx).tabs.iter().flat_map(|t| &t.panes).find(|p| p.id == d.pane).filter(|_| !away)?;
                let files = p.session.paths(&p.chosen())?;
                Some(ExternalDragPayload::Files(FileDragPaths::new(files.into_iter().map(|f| {
                    let dir = f.is_dir();
                    (f, dir)
                }))))
            })
        };
        if r.dir && !bin { self.takes(d, &full, cx).seen() } else { d.seen() }
    }
    fn draw_lines(&mut self, info: &Path_, range: Range<usize>, tiles: bool, cx: &Cx) -> Vec<AnyElement> {
        let Some(p) = self.find(info.pane) else { return Vec::new() };
        let lines: Vec<Line> = range.map(|l| p.lines.at(l)).collect();
        let span = lines.iter().filter_map(|l| if let Line::Items(r) = l { Some(r.clone()) } else { None }).reduce(|a, b| a.start.min(b.start)..a.end.max(b.end)).unwrap_or(0..0);
        let mut rows: Vec<Option<Row>> = p.session.rows(span.start, span.end).rows.into_iter().map(Some).collect();
        lines
            .into_iter()
            .map(|l| match l {
                Line::Heading(word) => row().id(SharedString::from(format!("group-{word}"))).role(Role::Heading).aria_label(group_name(&word)).w_full().h(px(ROW)).px(px(14.)).items_end().pb(px(4.)).font_family(DISPLAY).text_color(c().accent).child(face(group_name(&word))).test_support().into_any_element(),
                Line::Items(r) => {
                    let d = row().w_full().h(px(if tiles { TILE.1 } else { ROW })).px(px(if tiles { 8. } else { 4. }));
                    d.when(tiles, |d| d.gap(px(6.)))
                        .children(r.filter_map(|at| {
                            let one = rows.get_mut(at - span.start)?.take()?;
                            Some(self.draw_item(info, at, one, tiles, cx))
                        }))
                        .into_any_element()
                }
            })
            .collect()
    }
    fn draw_empty(&self, p: &Pane, cx: &Cx) -> Option<AnyElement> {
        let s = p.shown().filter(|s| !s.loading && s.count == 0)?;
        let mut again = None;
        let text = if let Some(e) = &s.error {
            if e == "password" {
                t("This archive has a password.")
            } else {
                again = Some(button("again", t("Try again"), false).press(cx.listener(|s, _, w, cx| s.refresh(w, cx))));
                told(e)
            }
        } else if let Some((text, base)) = parse_search(p.path()) {
            let a = tf(if base.is_empty() { "Nothing called “{0}” was found on this PC." } else { "Nothing called “{0}” was found in this folder or its subfolders." }, &[text]);
            if p.spec.show_hidden { a } else { format!("{a} {}", t("Hidden items weren’t searched.")) }
        } else if !p.spec.filter.is_empty() {
            tf("Nothing in this folder matches “{0}”.", &[&p.spec.filter])
        } else if s.total > 0 {
            t("Everything in this folder is hidden.")
        } else {
            t(if p.is_bin() { "The Recycle Bin is empty." } else { "This folder is empty." })
        };
        Some(div().absolute().inset_0().flex().flex_col().gap_3().items_center().justify_center().text_color(c().soft).child(div().id("nothing").role(Role::Label).aria_label(text.clone()).max_w(px(460.)).text_center().child(flow(&text)).test_support()).children(again).into_any_element())
    }
    fn draw_list(&self, p: &Pane, active: bool, cx: &Cx) -> impl IntoElement {
        let id = p.id;
        let info = Path_ { pane: id, path: p.path().into(), plain: p.away() && !p.is_bin(), active };
        let tiles = p.tiled();
        let list = if tiles {
            let sizes = Rc::new((0..p.lines.count).map(|l| gpui_kit::size(px(0.), px(if matches!(p.lines.at(l), Line::Heading(_)) { ROW } else { TILE.1 }))).collect::<Vec<_>>());
            v_virtual_list(cx.entity(), ("tiles", id as usize), sizes, move |s: &mut Shell, r, _, cx| s.draw_lines(&info, r, true, cx)).track_scroll(&p.tiles).size_full().into_any_element()
        } else {
            uniform_list(("list", id as usize), p.lines.count, cx.processor(move |s, r, _, cx| s.draw_lines(&info, r, false, cx))).track_scroll(&p.list).size_full().into_any_element()
        };
        let shell = cx.weak_entity();
        let old = p.width;
        // how much room there is decides how many pictures stand beside each other
        let measure = canvas(
            move |b, w, _| {
                let now = f32::from(b.size.width);
                if (now - old).abs() > 1.0 {
                    w.on_next_frame(move |_, cx| {
                        let _ = shell.update(cx, |s, cx| {
                            if let Some(p) = s.find(id) {
                                p.width = now;
                                p.lay_out();
                            }
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let d = div()
            .id(("files", id as usize))
            .role(Role::ListBox)
            .aria_label(tf("Files in {0}", &[&title(p.path())]))
            .relative()
            .flex_1()
            .min_h_0()
            .border_1()
            .border_color(transparent_black())
            .child(measure)
            .child(list)
            .children(self.draw_empty(p, cx))
            .on_mouse_down(MouseButton::Left, cx.listener(move |s, _, w, cx| {
                if std::mem::take(&mut s.on_item) {
                    return;
                }
                s.focus_pane(id, cx);
                s.focus.focus(w, cx);
                s.pane_mut().ids.clear();
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Right, cx.listener(move |s, e: &MouseUpEvent, w, cx| {
                s.focus_pane(id, cx);
                s.focus.focus(w, cx);
                s.pane_mut().ids.clear();
                s.file_menu(None, e.position, cx);
            }));
        let bare = |d: StyleRefinement| d.bg(transparent_black()).border_color(c().accent);
        let d = self.takes(d, p.path(), cx).drag_over::<Dragged>(move |d, _, _, _| bare(d)).drag_over::<ExternalPaths>(move |d, _, _, _| bare(d));
        let d = if tiles { d.vertical_scrollbar(&p.tiles) } else { d.vertical_scrollbar(&p.list) };
        d.seen()
    }
    fn draw_pane(&self, p: &Pane, i: usize, aside: Option<AnyElement>, cx: &Cx) -> impl IntoElement {
        let k = c();
        let active = self.tab().focus == i;
        let two = self.tab().panes.len() == 2;
        let id = p.id;
        let d = div()
            .id(("pane", id as usize))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(i == 1, |d| d.border_l_1().border_color(k.line))
            .when(two, |d| d.child(div().h(px(2.)).flex_none().bg(if active { k.accent } else { transparent_black().into() })))
            .capture_any_mouse_down(cx.listener(move |s, _, _, cx| {
                s.on_item = false;
                s.focus_pane(id, cx);
            }))
            .child(self.draw_toolbar(p, cx));
        if p.path().is_empty() {
            return d.child(self.draw_home(p, cx));
        }
        let listing = div().flex().flex_col().h_full().min_w_0().when(!p.tiled(), |d| d.child(self.draw_head(p, cx))).child(self.draw_list(p, active, cx));
        let body = if p.in_columns() {
            // the folder ahead comes last
            let before = p.columns.len() - usize::from(p.ahead.is_some());
            let mut all: Vec<AnyElement> = p.columns[..before].iter().map(|c| self.draw_column(c, cx)).collect();
            all.push(listing.w(px(280.)).flex_none().border_color(k.line).map(|d| if rtl() { d.border_l_1() } else { d.border_r_1() }).into_any_element());
            all.extend(p.columns[before..].iter().map(|c| self.draw_column(c, cx)));
            row().id("strip").flex_1().min_w_0().h_full().items_stretch().overflow_x_scroll().track_scroll(&p.strip).children(all).into_any_element()
        } else {
            listing.flex_1().into_any_element()
        };
        d.children(self.draw_notes(p, cx))
            .child(row().flex_1().min_h_0().items_stretch().child(body).children(aside))
            .child(row().id("foot").role(Role::Status).aria_label(Self::foot(p)).h(px(28.)).flex_none().px(px(14.)).gap(px(16.)).border_t_1().border_color(k.line).text_size(px(12.)).text_color(k.soft).child(Self::foot(p)).when(!p.ids.is_empty(), |d| d.child(face(tf("{0} selected", &[&count(p.ids.len())])))).seen())
    }

    // -------------------------------------------------------------- what lies over it
    fn draw_menu(&self, m: &crate::shell::Menu, high: Pixels, cx: &Cx) -> impl IntoElement {
        let k = c();
        let lines = m.list.iter().enumerate().map(|(i, item)| match item {
            None => div().h(px(1.)).my(px(5.)).bg(k.line).into_any_element(),
            Some(it) => {
                let run = it.run.clone();
                row()
                    .id(("menu", i))
                    .role(Role::MenuItem)
                    .aria_label(it.name.clone())
                    .h(px(29.))
                    .flex_none()
                    .px(px(12.))
                    .gap(px(28.))
                    .rounded(px(6.))
                    .when(m.on == Some(i), |d| d.bg(k.sel))
                    .hover(|d| d.bg(c().hover))
                    .child(div().flex_1().whitespace_nowrap().child(face(it.name.clone())))
                    .child(div().text_size(px(12.)).text_color(k.soft).whitespace_nowrap().child(it.key.clone()))
                    .press(cx.listener(move |s, _, w, cx| {
                        s.menu = None;
                        run(s, w, cx);
                        cx.notify();
                    }))
            }
        });
        let dots = m.dots.then(|| {
            let set = |c: Option<&'static str>| cx.listener(move |s: &mut Shell, _: &ClickEvent, w: &mut Window, cx: &mut Cx| {
                s.menu = None;
                s.tag(c, w, cx);
                cx.notify();
            });
            div().child(div().h(px(1.)).my(px(5.)).bg(k.line)).child(row().px(px(12.)).py(px(5.)).gap(px(10.)).children(tags::COLOURS.iter().map(|n| dot(n, tf("Tag: {0}", &[&colour_name(n)]), false).press(set(Some(n))))).child(cross("no-tag", t("Remove the tag")).press(set(None))))
        });
        let close = |s: &mut Shell, _: &MouseDownEvent, _: &mut Window, cx: &mut Cx| {
            s.menu = None;
            cx.notify();
        };
        deferred(
            div().absolute().inset_0().occlude().on_mouse_down(MouseButton::Left, cx.listener(close)).on_mouse_down(MouseButton::Right, cx.listener(close)).child(
                anchored().position(m.at).snap_to_window_with_margin(px(8.)).child(div().id("menu-box").when(rtl(), |d| d.text_right()).max_h(high).overflow_y_scroll().min_w(px(220.)).p(px(5.)).rounded(px(9.)).border_1().border_color(k.line).bg(k.bg).shadow_lg().occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).children(lines).children(dots)),
            ),
        )
        .with_priority(2)
    }
    fn draw_dialog(&self, d: &Dialog, cx: &Cx) -> impl IntoElement {
        let k = c();
        let yes = cx.listener(|s: &mut Shell, _: &ClickEvent, w: &mut Window, cx: &mut Cx| s.answer(true, w, cx));
        let no = cx.listener(|s: &mut Shell, _: &ClickEvent, w: &mut Window, cx: &mut Cx| s.answer(false, w, cx));
        let body = match d {
            Dialog::Ask { title, text, yes: y, no: n, .. } => div()
                .child(letters(title, 19.))
                .child(flow(text).my(px(14.)).text_color(k.soft))
                .child(row().justify_end().gap(px(8.)).child(button("no", n.clone(), false).press(no)).child(button("yes", y.clone(), false).border_color(k.warn).text_color(k.warn).press(yes))),
            Dialog::Password { title, input, wrong, .. } => div()
                .child(letters(&t("This archive has a password"), 19.))
                .child(div().mt(px(14.)).mb(px(6.)).text_color(k.soft).child(face(title.clone())))
                .child(Input::new(input).aria_label(title.clone()))
                .when(*wrong, |d| d.child(div().mt(px(6.)).text_color(k.warn).child(face(t("That isn’t the right password.")))))
                .child(row().mt(px(14.)).justify_end().gap(px(8.)).child(button("no", t("Cancel"), false).press(no)).child(button("yes", t("Open"), true).press(yes))),
        };
        deferred(div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(black().opacity(0.5)).child(div().id("dialog").when(rtl(), |d| d.text_right()).role(Role::Dialog).w(px(440.)).p(px(22.)).rounded(px(12.)).border_1().border_color(k.line).bg(k.panel).shadow_lg().child(body))).with_priority(3)
    }
    fn draw_news(&self, cx: &Cx) -> impl IntoElement {
        let k = c();
        let plate = || row().px(px(14.)).py(px(9.)).gap(px(12.)).rounded(px(9.)).border_1().border_color(k.line).bg(k.bg).shadow_lg().occlude();
        let mut all: Vec<AnyElement> = Vec::new();
        if let Some((to, inside)) = self.over.as_ref().filter(|_| cx.has_active_drag()) {
            all.push(plate().child(face(tf(if to == BIN || *inside { "Move to {0} (hold Ctrl to copy)" } else { "Copy to {0} (hold Shift to move)" }, &[&title(to)]))).into_any_element());
        }
        for (copy, name, archive) in &self.copies {
            let copy = *copy;
            all.push(plate().child(face(tf("You changed “{0}”.", &[name]))).child(button(("save", copy as usize), t(if *archive { "Save it in the archive" } else { "Save it back" }), true).press(cx.listener(move |s, _, w, cx| s.save_back(copy, w, cx)))).child(button(("leave", copy as usize), t("Not now"), false).press(cx.listener(move |s, _, _, cx| {
                s.copies.retain(|c| c.0 != copy);
                cx.notify();
            }))).into_any_element());
        }
        for n in &self.halted {
            let press = |on: bool| {
                let id = n.id.clone();
                cx.listener(move |s: &mut Shell, _: &ClickEvent, w: &mut Window, cx: &mut Cx| s.go_on(&id, on, w, cx))
            };
            let name = title(&n.dest.to_string_lossy());
            all.push(plate().child(face(tf("Copying to {0} was cut short.", &[&name]))).child(button(SharedString::from(format!("go on {}", n.id)), t("Continue"), true).press(press(true))).child(button(SharedString::from(format!("leave {}", n.id)), t("Leave it as it is"), false).press(press(false))).into_any_element());
        }
        // Windows shows its own progress for some; those say so with a huge number
        for w in self.works.iter().filter(|w| w.since.elapsed() > Duration::from_millis(400) && w.done < 1 << 63) {
            let job = w.job;
            let part = if w.total > 0 { (w.done as f32 / w.total as f32).min(1.0) } else { 0.0 };
            all.push(plate().child(cut_off(div().max_w(px(300.))).child(face(if w.stopping { t("Stopping…") } else if w.paused { t("Paused") } else { w.label.clone() }))).child(div().w(px(160.)).h(px(5.)).rounded(px(3.)).bg(k.line).child(div().h_full().rounded(px(3.)).w(relative(part)).bg(k.accent))).when(w.pausable && w.total > 0 && !w.stopping, |d| {
                let on = !w.paused;
                d.child(link(("pause", job as usize), t(if on { "Pause" } else { "Continue" })).press(cx.listener(move |s, _, _, cx| {
                    crate::engine::engine().pause(job, on);
                    s.works.iter_mut().filter(|w| w.job == job).for_each(|w| w.paused = on);
                    cx.notify();
                })))
            }).child(link(("stop", job as usize), t("Cancel")).press(cx.listener(move |s, _, _, cx| {
                crate::engine::engine().cancel(job);
                s.works.iter_mut().filter(|w| w.job == job).for_each(|w| w.stopping = true);
                cx.notify();
            }))).into_any_element());
        }
        if let Some(x) = &self.toast {
            all.push(
                plate()
                    .id("toast")
                    .role(Role::Alert)
                    .aria_label(x.text.clone())
                    .child(flow(&x.text).max_w(px(560.)))
                    .when(x.undo, |d| d.child(link("undo", t("Undo")).press(cx.listener(|s, _, w, cx| s.undo(false, w, cx)))))
                    .child(cross("dismiss", t("Dismiss")).press(cx.listener(|s, _, _, cx| {
                        s.toast = None;
                        cx.notify();
                    })))
                    .seen(),
            );
        }
        deferred(div().absolute().bottom(px(40.)).left_0().w_full().flex().flex_col().items_center().gap(px(8.)).children(all)).with_priority(1)
    }
}

const MODIFIED: f32 = 150.;
const KIND: f32 = 90.;
const PLACE: f32 = 230.;
const SIZE: f32 = 84.;
/// Narrower than this, a list does without the kind of its files.
const SLIM: f32 = 560.;

/// What a line needs to know about its pane.
struct Path_ {
    pane: u32,
    path: String,
    /// Only drawn icons: the files aren't on the disk.
    plain: bool,
    active: bool,
}

fn dot(name: &str, hint_: String, on: bool) -> Stateful<Div> {
    div().id(SharedString::from(format!("dot {name}"))).role(Role::Button).aria_label(hint_.clone()).size(px(16.)).rounded_full().bg(tag_colour(name)).border_2().border_color(if on { c().text } else { transparent_black().into() }).hover(|d| d.opacity(0.7)).tooltip(hint(hint_))
}

/// A tab on its way: its number and name.
struct DraggedTab(u32, SharedString);

/// What hangs at the pointer while files are dragged.
struct Ghost(SharedString);
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px_3().py_1().rounded(px(7.)).bg(c().accent).text_color(c().panel).child(self.0.clone())
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let k = c();
        // the bar of long work shows up a moment after it began
        if self.works.iter().any(|w| w.since.elapsed() < Duration::from_millis(400)) {
            window.request_animation_frame();
        }
        let mut aside = (self.store.details && !self.pane().path().is_empty()).then(|| self.draw_details(cx));
        let front = self.tab().focus;
        let panes: Vec<_> = self.tab().panes.iter().enumerate().map(|(i, p)| self.draw_pane(p, i, if i == front { aside.take() } else { None }, cx).into_any_element()).collect();
        div()
            .id("vynk")
            .track_focus(&self.focus)
            .key_context("Files")
            .on_key_down(cx.listener(|s, e, w, cx| s.key(e, w, cx)))
            // a tab that is let go outside gets a window of its own there
            .on_mouse_up_out(MouseButton::Left, cx.listener(|s, e: &MouseUpEvent, w, cx| if let Some(id) = s.pulled.take() {
                let all = w.viewport_size();
                let p = e.position;
                if p.x < px(0.) || p.y < px(-40.) || p.x > all.width || p.y > all.height {
                    let at = w.bounds().origin + p - point(px(80.), px(20.));
                    s.pull_out(id, Some(at), w, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, _| (s.pulled, s.over) = (None, None)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(k.bg)
            .text_color(k.text)
            .text_size(px(13.))
            .font_family("Segoe UI")
            .when(rtl(), |d| d.text_right())
            .child(self.draw_tabs(cx))
            .child(row().flex_1().min_h_0().items_stretch().child(self.draw_side(cx)).child(row().flex_1().min_w_0().h_full().overflow_hidden().bg(k.panel).rounded_tl(px(10.)).children(panes)))
            .children(self.sheet.as_ref().map(|o| self.draw_sheet(o, window, cx)))
            .children(self.asked.first().map(|(id, q)| self.draw_question(*id, q, cx)))
            .children(self.peek.as_ref().map(|k| self.draw_peek(k, window, cx)))
            .child(self.draw_news(cx))
            .children(self.menu.as_ref().map(|m| self.draw_menu(m, window.viewport_size().height - px(16.), cx)))
            .children(self.dialog.as_ref().map(|d| self.draw_dialog(d, cx)))
    }
}
