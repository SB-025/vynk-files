//! The view with columns: the folders on the way to the open one stand beside it, and so does the chosen folder.
use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::*;
use gpui_kit::*;
use vynk_core::session::Session;
use vynk_core::view::{GroupBy, ViewSpec};

use crate::draw::{Seen, cut_off, row};
use crate::engine::{self, engine};
use crate::look::{face, c, file_icon, icon};
use crate::paths::*;
use crate::shell::*;
use crate::words::{rtl, t};

pub struct Column {
    pub id: u32,
    pub path: String,
    pub session: Arc<Session>,
    spec: ViewSpec,
    /// The folder in it that leads on.
    child: Option<String>,
    list: UniformListScrollHandle,
    shown: bool,
}
impl Drop for Column {
    fn drop(&mut self) {
        let id = self.id;
        std::thread::spawn(move || engine().close(id));
    }
}

type Cx<'a> = Context<'a, Shell>;

impl Shell {
    /// Opens the columns that belong to where the pane is now, and lets go of the others.
    pub fn set_columns(&mut self, _: &Window, _: &mut Cx) {
        let p = self.pane_mut();
        if !p.in_columns() {
            p.columns.clear();
            p.ahead = None;
            return;
        }
        let spec = ViewSpec { filter: String::new(), group: GroupBy::None, ..p.spec.clone() };
        let way = crumbs(p.path());
        let mut want: Vec<(String, Option<String>)> = way.windows(2).map(|w| (w[0].1.clone(), Some(w[1].0.clone()))).collect();
        let ahead = p.one().filter(|r| r.dir && !p.far()).map(|r| p.full(&r));
        want.extend(ahead.clone().map(|a| (a, None)));
        let mut old = std::mem::take(&mut p.columns);
        let moved = want.len() != old.len() || p.ahead != ahead;
        for (path, child) in want {
            let known = old.iter().position(|c| c.path == path && c.spec == spec);
            p.columns.push(match known {
                Some(i) => {
                    let mut c = old.swap_remove(i);
                    c.shown &= c.child == child;
                    c.child = child;
                    c
                }
                None => {
                    let id = engine::number();
                    let session = engine().session(id);
                    let (s, at, how) = (session.clone(), path.clone(), spec.clone());
                    std::thread::spawn(move || s.open(Path::new(&at), how));
                    Column { id, path, session, spec: spec.clone(), child, list: UniformListScrollHandle::new(), shown: false }
                }
            });
        }
        p.ahead = ahead;
        if moved {
            p.strip.scroll_to_item(p.columns.len());
        }
    }
    /// A column has its files now. False when it is none.
    pub fn column_changed(&mut self, id: u32) -> bool {
        let Some(c) = self.tabs.iter_mut().flat_map(|t| &mut t.panes).flat_map(|p| &mut p.columns).find(|c| c.id == id) else { return false };
        if !c.shown
            && let Some((at, _)) = c.child.as_ref().and_then(|n| c.session.locate(n))
        {
            c.shown = true;
            c.list.scroll_to_item(at, ScrollStrategy::Center);
        }
        true
    }
    pub fn draw_column(&self, col: &Column, cx: &Cx) -> AnyElement {
        let k = c();
        let s = col.session.status();
        let (session, path, child) = (col.session.clone(), col.path.clone(), col.child.clone());
        let list = uniform_list(("column", col.id as usize), s.count, cx.processor(move |me, r: std::ops::Range<usize>, _, cx| {
            session.rows(r.start, r.end).rows.into_iter().map(|r| {
                let on = child.as_ref() == Some(&r.name);
                let (dir, full, folder, name) = (r.dir, join(&path, &r.name), path.clone(), r.name.clone());
                let to = full.clone();
                let d = row()
                    .id(("beam", r.id as usize))
                    .role(Role::Button)
                    .aria_label(r.name.clone())
                    .h(px(30.))
                    .w_full()
                    .px(px(9.))
                    .gap(px(9.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(transparent_black())
                    .when(on, |d| d.bg(k.sel))
                    .when(!on, |d| d.hover(|d| d.bg(c().hover)))
                    .when(r.hidden, |d| d.opacity(0.6))
                    .child(file_icon(&r.name, dir, 18.))
                    .child(cut_off(div().flex_1()).child(face(r.name.clone())))
                    .when(dir, |d| d.child(icon("chevron-right", 13., k.soft)))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if dir {
                            s.go(to.clone(), w, cx);
                        } else {
                            s.go_to(&folder, &name, w, cx);
                        }
                    }));
                if dir { me.takes(d, &full, cx).seen() } else { d.seen() }
            }).collect::<Vec<_>>()
        }))
        .track_scroll(&col.list)
        .size_full();
        let empty = (!s.loading && s.count == 0).then(|| div().absolute().inset_0().flex().items_center().justify_center().text_color(k.soft).child(face(t(if s.error.is_some() { "This folder can’t be read." } else { "Empty" }))));
        let d = div().id(("column-box", col.id as usize)).role(Role::Group).aria_label(title(&col.path)).relative().w(px(220.)).flex_none().h_full().p(px(4.)).border_color(k.line).map(|d| if rtl() { d.border_l_1() } else { d.border_r_1() }).child(list).children(empty);
        self.takes(d, &col.path, cx).vertical_scrollbar(&col.list).seen()
    }
}
