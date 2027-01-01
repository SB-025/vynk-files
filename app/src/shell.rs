//! The window: tabs with one or two panes, and everything that can be done in them. How it looks is in `draw.rs`.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::oneshot;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::VirtualListScrollHandle;
use gpui_kit::prelude::*;
use gpui_kit::*;
use vynk_core::ops::{Transfer, Ui};
use vynk_core::places::Place;
use vynk_core::session::{Row, Session, Status};
use vynk_core::view::{GroupBy, SortKey, ViewSpec};
use vynk_core::{ask::Ask as Query, shell as windows_shell, tags};

use crate::engine::{self, Hit, Home, News, Outcome, Res, Step, engine};
use crate::keys;
use crate::lines::Lines;
use crate::paths::*;
use crate::store::{Kept, Smart, Store};
use crate::words::{count, items, t, told, tf, tn};

pub type Act = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;

pub fn act(f: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) -> Act {
    Rc::new(f)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    List,
    Tiles,
    Columns,
}
impl Look {
    pub fn word(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Tiles => "tiles",
            Self::Columns => "columns",
        }
    }
}

/// The item to select once it shows up in the list, and whether to start renaming it.
#[derive(Clone)]
pub struct Pending {
    pub name: String,
    pub rename: bool,
}

pub struct Pane {
    pub id: u32,
    pub session: Arc<Session>,
    pub history: Vec<String>,
    pub at: usize,
    pub status: Status,
    pub spec: ViewSpec,
    pub look: Look,
    pub groups: Vec<(usize, String)>,
    pub lines: Lines,
    pub width: f32,
    pub ids: HashSet<u32>,
    pub anchor: usize,
    /// The focused item: its place and number.
    pub focus: Option<(usize, u32)>,
    pub pending: Option<Pending>,
    pub search: Entity<InputState>,
    pub address: Entity<InputState>,
    pub typing_path: bool,
    pub list: UniformListScrollHandle,
    pub tiles: VirtualListScrollHandle,
    pub understood: String,
    pub columns: Vec<crate::columns::Column>,
    /// The chosen folder that stands in the last column.
    pub ahead: Option<String>,
    pub strip: ScrollHandle,
    pub marks: HashMap<u32, &'static str>,
    /// How many view changes are on their way.
    busy: usize,
    /// Which archive was already asked about.
    asked: String,
    _watch: Vec<Subscription>,
}
impl Pane {
    pub fn path(&self) -> &str {
        &self.history[self.at]
    }
    pub fn is_bin(&self) -> bool {
        self.path() == BIN
    }
    pub fn searching(&self) -> bool {
        parse_search(self.path()).is_some()
    }
    /// The status, if it is about what this pane should show.
    pub fn shown(&self) -> Option<&Status> {
        (self.status.path == self.path()).then_some(&self.status)
    }
    pub fn total(&self) -> usize {
        self.shown().map_or(0, |s| s.count)
    }
    pub fn packed(&self) -> Option<&str> {
        self.shown().and_then(|s| s.packed.as_deref())
    }
    pub fn far(&self) -> bool {
        is_far(self.path())
    }
    /// Not a folder on the disk: an archive, a connection or a phone.
    pub fn away(&self) -> bool {
        self.packed().is_some() || self.far()
    }
    /// Nothing in a RAR can be changed.
    pub fn fixed(&self) -> bool {
        self.packed().is_some_and(|p| p.to_lowercase().ends_with(".rar"))
    }
    pub fn chosen(&self) -> Vec<u32> {
        self.ids.iter().copied().collect()
    }
    /// The chosen item, when there is just one.
    pub fn one(&self) -> Option<Row> {
        let id = if self.ids.len() == 1 { *self.ids.iter().next()? } else { return None };
        let at = self.focus.filter(|f| f.1 == id).map(|f| f.0).or_else(|| self.session.resync(vec![id], Some(id)).focus)?;
        self.row(at).filter(|r| r.id == id)
    }
    pub fn focused(&self) -> Option<Row> {
        let (at, id) = self.focus?;
        self.row(at).filter(|r| r.id == id)
    }
    pub fn row(&self, at: usize) -> Option<Row> {
        self.session.rows(at, at + 1).rows.into_iter().next()
    }
    pub fn full(&self, r: &Row) -> String {
        join(r.folder.as_deref().unwrap_or(self.path()), &r.name)
    }
    pub fn grouped(&self) -> bool {
        self.spec.group != GroupBy::None
    }
    pub fn in_columns(&self) -> bool {
        self.look == Look::Columns && !self.searching() && !self.is_bin() && !self.path().is_empty()
    }
    pub fn tiled(&self) -> bool {
        self.look == Look::Tiles
    }
    pub fn lay_out(&mut self) {
        let across = if self.tiled() { ((self.width - 16.0) / TILE.0).floor().max(1.0) as usize } else { 1 };
        self.lines = Lines::new(self.total(), across, if self.grouped() { &self.groups } else { &[] });
    }
    fn reveal(&self, at: usize) {
        let line = self.lines.line_of(at);
        if self.tiled() { self.tiles.scroll_to_item(line, ScrollStrategy::Nearest) } else { self.list.scroll_to_item(line, ScrollStrategy::Nearest) }
    }
    pub fn pick(&mut self, at: usize, id: u32) {
        self.ids = HashSet::from([id]);
        self.anchor = at;
        self.focus = Some((at, id));
        self.reveal(at);
    }
    fn extend(&mut self, at: usize) {
        self.ids = self.session.range(self.anchor, at).into_iter().collect();
        self.focus = self.session.range(at, at).first().map(|&id| (at, id));
        self.reveal(at);
    }
    fn move_to(&mut self, at: isize, extend: bool) {
        let n = self.total();
        if n == 0 {
            return;
        }
        let at = at.clamp(0, n as isize - 1) as usize;
        if extend {
            self.extend(at);
        } else if let Some(&id) = self.session.range(at, at).first() {
            self.pick(at, id);
        }
    }
}
pub const ROW: f32 = 32.0;
pub const TILE: (f32, f32) = (132.0, 148.0);

pub struct Tab {
    pub id: u32,
    pub panes: Vec<Pane>,
    pub focus: usize,
    pub pinned: bool,
    pub comparing: bool,
}

pub struct Work {
    pub job: u32,
    pub label: String,
    pub done: u64,
    pub total: u64,
    pub stopping: bool,
    pub pausable: bool,
    pub paused: bool,
    /// It is only shown when it takes longer than a moment.
    pub since: Instant,
}
pub struct Toast {
    pub text: String,
    pub undo: bool,
    pub number: u32,
}
pub struct Item {
    pub name: String,
    pub key: String,
    pub run: Act,
}
pub struct Menu {
    pub at: Point<Pixels>,
    /// None is a line.
    pub list: Vec<Option<Item>>,
    /// With a row of colours for tags below.
    pub dots: bool,
    pub on: Option<usize>,
}
pub enum Dialog {
    Ask { title: String, text: String, yes: String, no: String, run: Act },
    Password { title: String, id: Option<u32>, pane: u32, input: Entity<InputState>, wrong: bool, checking: bool, then: Act, _watch: Subscription },
}
pub struct Renaming {
    pub pane: u32,
    pub row: Row,
    pub input: Entity<InputState>,
    _watch: Subscription,
}
/// The box below the search on Home.
#[derive(Default)]
pub struct Finder {
    pub open: bool,
    pub recent: Vec<Hit>,
    pub hits: Vec<Hit>,
    pub on: Option<usize>,
    asked: u32,
}
/// Files being dragged inside the window.
#[derive(Clone)]
pub struct Dragged {
    pub pane: u32,
    pub text: SharedString,
}

/// What is known about the chosen item.
#[derive(Default)]
pub struct Facts {
    pub key: String,
    pub known: Option<vynk_core::details::Details>,
    pub job: Option<u32>,
    /// Bytes and files, added up.
    pub sum: Option<(u64, u64)>,
}

pub enum Picture {
    Asked,
    None,
    There(Arc<Image>),
}

pub struct Shell {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub closed: Vec<Kept>,
    pub store: Store,
    pub home: Home,
    pub phones: Vec<Place>,
    pub focus: FocusHandle,
    pub menu: Option<Menu>,
    pub dialog: Option<Dialog>,
    pub renaming: Option<Renaming>,
    pub toast: Option<Toast>,
    pub works: Vec<Work>,
    pub copies: Vec<(u32, String, bool)>,
    /// Copies that were cut short.
    pub halted: Vec<vynk_core::fastcopy::Note>,
    pub finder: Finder,
    pub pictures: HashMap<String, Picture>,
    /// In the order they were made, to let go of the oldest.
    pictured: std::collections::VecDeque<String>,
    typed: (String, Instant),
    pub press: Option<(usize, u32)>,
    /// Whether the press that is going on is on an item, and not on the empty place of the list.
    pub on_item: bool,
    /// What was pressed before.
    last: Option<(u32, u32)>,
    pub window: isize,
    pub sidebar: ScrollHandle,
    pub peek: Option<crate::peek::Peek>,
    pub facts: Facts,
    /// How far jobs without a bar of their own are.
    pub steps: HashMap<u32, u64>,
    pub sheet: Option<crate::sheets::Open>,
    /// How smart search and file history are doing.
    pub info: Option<vynk_core::library::Info>,
    /// Counts the changes of the library\'s settings: what was asked before one is out of date.
    pub wished: u32,
    /// What other PCs ask.
    pub asked: Vec<(u32, vynk_core::nearby::Question)>,
    /// The tab that is being dragged.
    pub pulled: Option<u32>,
    /// The folder that dragged files would go to, and whether they come from here.
    pub over: Option<(String, bool)>,
    _watch: Vec<Subscription>,
}
impl Drop for Shell {
    fn drop(&mut self) {
        let ids: Vec<u32> = self.tabs.iter().flat_map(|t| &t.panes).map(|p| p.id).collect();
        std::thread::spawn(move || ids.into_iter().for_each(|p| engine().close(p)));
    }
}

impl Shell {
    /// A window with these tabs; without any, with those of the last time.
    pub fn new(tabs: Option<Vec<Kept>>, first: Vec<String>, store: Store, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let halted = if store.second { Vec::new() } else { engine().cut_short() };
        let mut me = Self {
            tabs: Vec::new(),
            active: 0,
            closed: Vec::new(),
            store,
            home: Home::default(),
            phones: Vec::new(),
            focus,
            menu: None,
            dialog: None,
            renaming: None,
            toast: None,
            works: Vec::new(),
            copies: Vec::new(),
            halted,
            finder: Finder::default(),
            pictures: HashMap::new(),
            pictured: Default::default(),
            typed: (String::new(), Instant::now()),
            press: None,
            on_item: false,
            last: None,
            window: handle(window),
            sidebar: ScrollHandle::new(),
            peek: None,
            facts: Facts::default(),
            steps: HashMap::new(),
            sheet: None,
            info: None,
            wished: 0,
            asked: Vec::new(),
            pulled: None,
            over: None,
            _watch: vec![
                // another window may have changed what was chosen, and a USB stick may have come or gone
                cx.observe_window_activation(window, |s, w, cx| if w.is_window_active() {
                    s.store.sync();
                    s.wear(w, cx);
                    s.load_home(w, cx);
                    cx.notify();
                }),
                cx.observe_window_appearance(window, |s, w, cx| s.wear(w, cx)),
                // what had the keyboard is gone from the window, such as a button that was pressed: the shortcuts have to go on
                cx.on_focus_lost(window, |s, w, cx| s.focus.focus(w, cx)),
            ],
        };
        me.wear(window, cx);
        let (kept, front) = (std::mem::take(&mut me.store.tabs), me.store.active);
        if let Some(tabs) = tabs {
            for k in tabs {
                me.add_tab(k, window, cx);
            }
        } else {
            // pinned ones always come back
            for k in kept.iter().filter(|k| !k.paths.is_empty() && (me.store.keep_tabs || k.pinned)).cloned().collect::<Vec<_>>() {
                me.add_tab(k, window, cx);
            }
            me.active = front.min(me.tabs.len().saturating_sub(1));
            if !me.tabs.is_empty() {
                me.settle(window, cx);
            }
        }
        for p in &first {
            me.add_tab(Kept { paths: vec![p.clone()], pinned: false }, window, cx);
        }
        if me.tabs.is_empty() {
            me.add_tab(Kept { paths: vec![String::new()], pinned: false }, window, cx);
        }
        me.load_home(window, cx);
        let shell = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            shell.update(cx, |s, cx| s.may_close(window, cx)).unwrap_or(true)
        });
        // drives come and go
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                if this.update_in(cx, |s, w, cx| if w.is_window_active() { s.load_home(w, cx) }).is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            // closely while something goes on or was just changed, else only now and then
            let (mut tick, mut near, mut seen) = (0u32, 0u32, 0u32);
            loop {
                let on = this.update_in(cx, |s, w, cx| {
                    if s.wished != seen || s.info.as_ref().is_some_and(|i| !i.doing.is_empty()) {
                        (seen, near) = (s.wished, tick + 8);
                    }
                    tick += 1;
                    // where it says whether files can be searched by what is in them
                    let shown = matches!(s.sheet.as_ref().map(|o| &o.kind), Some(crate::sheets::Sheet::Settings { .. })) || s.tab().panes.iter().any(|p| p.path().is_empty() || p.searching());
                    if shown && (tick <= near || w.is_window_active() && tick.is_multiple_of(8)) || s.info.is_none() {
                        s.look_at_library(w, cx);
                    }
                });
                if on.is_err() {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(1200)).await;
            }
        })
        .detach();
        me
    }

    fn may_close(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        if engine::busy() && cx.windows().len() < 2 {
            self.dialog = Some(Dialog::Ask {
                title: t("Still working on your files"),
                text: t("If VynK Files closes now, a copy or move stops halfway and files may be incomplete."),
                yes: t("Close anyway"),
                no: t("Keep working"),
                run: act(|_, w, _| w.remove_window()),
            });
            cx.notify();
            return false;
        }
        true
    }

    // -------------------------------------------------------------- work away from the window
    /// Does something that may take a while, and goes on here with what came of it.
    pub fn run<T: Send + 'static>(&mut self, window: &Window, cx: &mut Context<Self>, work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static) {
        let (tell, told) = oneshot::channel();
        std::thread::spawn(move || _ = tell.send(work()));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(v) = told.await {
                let _ = this.update_in(cx, |s, w, cx| {
                    then(s, v, w, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }
    /// The same, with its progress on show and a way to stop it.
    pub fn work<T: Send + 'static>(&mut self, label: String, window: &Window, cx: &mut Context<Self>, work: impl FnOnce(Step) -> T + Send + 'static, then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static) {
        let job = engine::number();
        self.works.push(Work { job, label, done: 0, total: 0, stopping: false, pausable: false, paused: false, since: Instant::now() });
        self.run(window, cx, move || engine().job(job, work), move |s, v, w, cx| {
            s.works.retain(|w| w.job != job);
            then(s, v, w, cx);
        });
    }
    pub fn say(&mut self, text: impl AsRef<str>, undo: bool, cx: &mut Context<Self>) {
        let number = engine::number();
        self.toast = Some(Toast { text: told(text.as_ref()), undo, number });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(7)).await;
            let _ = this.update(cx, |s, cx| {
                if s.toast.as_ref().is_some_and(|t| t.number == number) {
                    s.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    /// Says what a file operation did, and offers to undo it. `#` in `what` stands for the items.
    pub fn report(&mut self, r: Res<Outcome>, what: &str, cx: &mut Context<Self>) {
        match r {
            Err(e) => self.say(e, false, cx),
            Ok(r) if r.kept => self.say(t("Copied. The originals are still where they were."), r.undoable > 0, cx),
            Ok(r) if r.lost > 0 => self.say(tf("{0} can't be undone: replaced a file, joined a folder or deleted for good.", &[&items(r.lost)]), false, cx),
            Ok(r) if r.undoable > 0 && !what.is_empty() => self.say(what.replace('#', &items(r.undoable)), true, cx),
            Ok(_) => {}
        }
    }
    /// A file operation with its progress, and what to say after it.
    pub fn operate(&mut self, label: String, what: String, window: &Window, cx: &mut Context<Self>, f: impl FnOnce(Step) -> Res<Outcome> + Send + 'static) {
        self.work(label, window, cx, f, move |s, r, _, cx| s.report(r, &what, cx));
    }

    pub fn heard(&mut self, n: News, window: &mut Window, cx: &mut Context<Self>) {
        match n {
            News::Status(s) => {
                if !self.column_changed(s.tab) {
                    self.changed(s.tab, window, cx);
                }
            }
            News::Step { job, done, total } => {
                if let Some(w) = self.works.iter_mut().find(|w| w.job == job) {
                    (w.done, w.total) = (done, total);
                } else {
                    self.steps.insert(job, done);
                }
            }
            News::CutShort => self.halted = engine().cut_short(),
            News::Sorted(n) => self.say(tf("Your folder rules sorted {0}.", &[&items(n)]), true, cx),
            News::Saved(copy, name, archive) => {
                self.copies.retain(|c| c.0 != copy);
                self.copies.push((copy, name, archive));
            }
            News::Picture(key, png) => {
                // asked for by another window
                if !self.pictures.contains_key(&key) {
                    return;
                }
                let p = png.map_or(Picture::None, Picture::There);
                self.pictures.insert(key.clone(), p);
                self.pictured.push_back(key);
                if self.pictured.len() > 500
                    && let Some(old) = self.pictured.pop_front()
                    && let Some(Picture::There(i)) = self.pictures.remove(&old)
                {
                    i.remove_asset(cx);
                }
            }
            News::Asks(id, q) => {
                self.asked.push((id, q));
                self.focus.focus(window, cx);
                window.request_attention();
            }
            News::Arriving(job, from) => self.works.push(Work { job, label: tf("Receiving from {0}", &[&from]), done: 0, total: 0, stopping: false, pausable: false, paused: false, since: Instant::now() }),
            News::Pausable(id) => self.works.iter_mut().filter(|w| w.job == id).for_each(|w| w.pausable = true),
            News::Over(id) => {
                self.asked.retain(|q| q.0 != id);
                self.works.retain(|w| w.job != id);
            }
            News::Arrived { problem: Some(p), .. } => self.say(p, false, cx),
            News::Arrived { from, items: n, folder, .. } => self.say(tf("{0} from {1} arrived in {2}.", &[&items(n), &from, &title(&folder.unwrap_or_default().to_string_lossy())]), true, cx),
            News::Open(path) => {
                if !path.is_empty() {
                    self.close_sheet(window, cx);
                    self.open_tab(&path, window, cx);
                }
                window.activate_window();
            }
        }
        cx.notify();
    }

    pub fn load_home(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.run(window, cx, engine::home, |s, h, _, _| s.home = h);
        self.run(window, cx, engine::phones, |s, p, _, _| s.phones = p);
    }

    // -------------------------------------------------------------- tabs and panes
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    pub fn pane(&self) -> &Pane {
        let t = self.tab();
        &t.panes[t.focus]
    }
    pub fn pane_mut(&mut self) -> &mut Pane {
        let t = &mut self.tabs[self.active];
        &mut t.panes[t.focus]
    }
    pub fn other(&self) -> Option<&Pane> {
        let t = self.tab();
        t.panes.get(1 - t.focus.min(1)).filter(|_| t.panes.len() == 2)
    }
    pub fn find(&mut self, id: u32) -> Option<&mut Pane> {
        self.tabs.iter_mut().flat_map(|t| &mut t.panes).find(|p| p.id == id)
    }

    fn new_pane(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) -> Pane {
        let id = engine::number();
        let search = cx.new(|cx| InputState::new(window, cx));
        let address = cx.new(|cx| InputState::new(window, cx));
        let watch = vec![
            cx.subscribe_in(&search, window, move |s: &mut Self, input, e: &InputEvent, window, cx| s.search_box(id, &input.read(cx).value().to_string(), e, window, cx)),
            cx.subscribe_in(&address, window, move |s: &mut Self, input, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => {
                    let text = input.read(cx).value().to_string();
                    s.submit_address(id, text, window, cx);
                }
                InputEvent::Blur if window.is_window_active() => {
                    if let Some(p) = s.find(id) {
                        p.typing_path = false;
                    }
                    cx.notify();
                }
                _ => {}
            }),
        ];
        let look = if self.store.layout == "tiles" { Look::Tiles } else if self.store.layout == "columns" { Look::Columns } else { Look::List };
        let session = engine().session(id);
        let mut p = Pane {
            id, status: session.status(), session, history: vec![path], at: 0, spec: ViewSpec::default(), look, groups: Vec::new(), lines: Lines::default(), width: 800.0, ids: HashSet::new(), anchor: 0, focus: None, pending: None,
            search, address, typing_path: false, list: UniformListScrollHandle::new(), tiles: VirtualListScrollHandle::new(), understood: String::new(), columns: Vec::new(), ahead: None, strip: ScrollHandle::new(), marks: HashMap::new(), busy: 0, asked: String::new(), _watch: watch,
        };
        self.arrive(&mut p, "", window, cx);
        p
    }
    pub fn add_tab(&mut self, k: Kept, window: &mut Window, cx: &mut Context<Self>) {
        let panes = k.paths.iter().take(2).map(|p| self.new_pane(p.clone(), window, cx)).collect();
        self.tabs.push(Tab { id: engine::number(), panes, focus: 0, pinned: k.pinned, comparing: false });
        self.active = self.tabs.len() - 1;
        self.settle(window, cx);
    }
    pub fn open_tab(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.add_tab(Kept { paths: vec![path.into()], pinned: false }, window, cx);
    }
    pub fn keep(tab: &Tab) -> Kept {
        Kept { paths: tab.panes.iter().map(|p| p.path().to_string()).collect(), pinned: tab.pinned }
    }
    pub fn show_tab(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i < self.tabs.len() {
            self.active = i;
            self.settle(window, cx);
        }
    }
    pub fn close_tab(&mut self, id: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let gone = self.tabs.remove(i);
        self.closed.push(Self::keep(&gone));
        let ids: Vec<u32> = gone.panes.iter().map(|p| p.id).collect();
        std::thread::spawn(move || ids.into_iter().for_each(|p| engine().close(p)));
        if self.tabs.is_empty() {
            return self.open_tab("", window, cx);
        }
        if i < self.active || self.active == self.tabs.len() {
            self.active -= 1;
        }
        self.settle(window, cx);
    }
    pub fn split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.active;
        if self.tabs[t].panes.len() == 2 {
            // the pane in use stays
            let other = 1 - self.tabs[t].focus;
            let gone = self.tabs[t].panes.remove(other);
            self.tabs[t].focus = 0;
            self.tabs[t].comparing = false;
            self.tabs[t].panes[0].marks.clear();
            std::thread::spawn(move || engine().close(gone.id));
        } else {
            let p = self.new_pane(self.pane().path().to_string(), window, cx);
            self.tabs[t].panes.push(p);
            self.tabs[t].focus = 1;
        }
        self.settle(window, cx);
    }
    /// After a change of what is in front: the list has the keyboard, and the tabs are noted.
    pub fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.renaming = None;
        self.peek = None;
        self.set_columns(window, cx);
        self.finder.open = false;
        self.focus.focus(window, cx);
        self.store.tabs = self.tabs.iter().map(Self::keep).collect();
        self.store.active = self.active;
        self.store.save();
        let p = title(self.pane().path());
        window.set_window_title(&format!("{p} – VynK Files"));
        cx.notify();
    }

    // -------------------------------------------------------------- going somewhere
    pub fn go(&mut self, path: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) {
        let path = path.into();
        let p = self.pane_mut();
        if p.path() == path {
            return;
        }
        p.history.truncate(p.at + 1);
        p.history.push(path);
        self.step(1, window, cx);
    }
    /// Back or forward in what was open.
    pub fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let (tab, at) = (self.active, self.tab().focus);
        let p = self.pane_mut();
        let to = p.at as isize + by;
        if to < 0 || to as usize >= p.history.len() {
            return;
        }
        let from = p.path().to_string();
        p.at = to as usize;
        let mut p = self.tabs[tab].panes.remove(at);
        self.arrive(&mut p, &from, window, cx);
        self.tabs[tab].panes.insert(at, p);
        self.settle(window, cx);
    }
    pub fn up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.pane().path().is_empty() {
            let to = parent(self.pane().path());
            self.go(to, window, cx);
        }
    }
    fn saved_view(&self) -> ViewSpec {
        let s = &self.store;
        ViewSpec {
            sort: match s.sort.as_str() { "modified" => SortKey::Modified, "type" => SortKey::Type, "size" => SortKey::Size, _ => SortKey::Name },
            desc: s.desc,
            filter: String::new(),
            show_hidden: s.hidden,
            group: match s.group.as_str() { "name" => GroupBy::Name, "modified" => GroupBy::Modified, "type" => GroupBy::Type, "size" => GroupBy::Size, _ => GroupBy::None },
        }
    }
    /// The pane goes to its new place. `from` is where it was.
    fn arrive(&mut self, p: &mut Pane, from: &str, window: &mut Window, cx: &mut Context<Self>) {
        let path = p.path().to_string();
        // going up selects the folder we came out of
        let keep = p.pending.take().filter(|w| !w.name.is_empty());
        p.pending = keep.or_else(|| (!from.is_empty() && !path.is_empty() && parse_search(from).is_none() && parent(from) == path).then(|| Pending { name: title(from), rename: false }));
        p.ids.clear();
        p.focus = None;
        p.anchor = 0;
        p.typing_path = false;
        p.understood.clear();
        p.marks.clear();
        p.asked.clear();
        p.groups.clear();
        p.list.scroll_to_item(0, ScrollStrategy::Top);
        p.tiles.scroll_to_item(0, ScrollStrategy::Top);
        let look = parse_search(&path).map(|(a, b)| (a.to_string(), b.to_string()));
        let text = look.as_ref().map_or(String::new(), |l| l.0.clone());
        let hint = Self::search_hint(&path);
        p.search.update(cx, |i, cx| {
            i.set_value(text.clone(), window, cx);
            i.set_placeholder(hint, window, cx);
        });
        p.spec = self.saved_view();
        p.lay_out();
        if path.is_empty() {
            let s = p.session.clone();
            std::thread::spawn(move || s.close());
            return;
        }
        if look.is_some() {
            (p.spec.sort, p.spec.desc) = (SortKey::Match, false);
            p.understood = Query::new(&text).map(|q| q.explain()).unwrap_or_default();
        }
        if p.is_bin() {
            (p.spec.sort, p.spec.desc) = (SortKey::Modified, true);
        }
        self.load(p, window, cx);
    }
    fn load(&mut self, p: &Pane, window: &Window, cx: &mut Context<Self>) {
        let (id, s, path, spec) = (p.id, p.session.clone(), p.path().to_string(), p.spec.clone());
        let look = parse_search(&path).map(|(a, b)| (a.to_string(), b.to_string()));
        let of = path.clone();
        self.run(
            window,
            cx,
            move || match look {
                Some((text, base)) => engine().search(&s, path, &base, &text, spec),
                None => {
                    s.open(Path::new(&path), spec);
                    Ok(())
                }
            },
            move |me, r, w, cx| {
                if let Err(e) = r {
                    me.say(e, false, cx);
                }
                // two quick steps may have reached the engine the other way round
                let again = me.find(id).filter(|p| p.path() == of && p.session.status().path != of).is_some();
                if again && let Some((t, i)) = me.tabs.iter().enumerate().find_map(|(t, tab)| tab.panes.iter().position(|p| p.id == id).map(|i| (t, i))) {
                    let p = me.tabs[t].panes.remove(i);
                    me.load(&p, w, cx);
                    me.tabs[t].panes.insert(i, p);
                }
            },
        );
    }
    /// The list of a pane is another one: forget what is gone, follow what moved, select what was just made.
    fn changed(&mut self, id: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.find(id) else { return };
        let s = p.session.status();
        if s.version < p.status.version && s.path == p.status.path {
            return;
        }
        p.status = s;
        if p.shown().is_none() {
            return;
        }
        p.groups = if p.grouped() { p.session.groups().groups } else { Vec::new() };
        p.lay_out();
        let mut rename = None;
        if let Some(want) = p.pending.clone()
            && let Some((at, n)) = p.session.locate(&want.name)
        {
            p.pending = None;
            p.pick(at, n);
            rename = want.rename.then_some(n);
        } else if !p.ids.is_empty() || p.focus.is_some() {
            let r = p.session.resync(p.chosen(), p.focus.map(|f| f.1));
            p.ids = r.ids.into_iter().collect();
            p.focus = r.focus.and_then(|at| p.focus.map(|f| (at, f.1)));
            p.anchor = r.focus.unwrap_or(p.anchor.min(p.total().saturating_sub(1)));
        }
        let secret = p.status.error.as_deref() == Some("password") && p.packed().is_some_and(|a| a != p.asked);
        if secret {
            p.asked = p.packed().unwrap_or_default().to_string();
        }
        if rename.is_some() {
            self.start_rename(window, cx);
        }
        if secret && self.pane().id == id {
            let name = title(self.pane().packed().unwrap_or_default());
            self.ask_password(id, None, &name, act(|_, _, _| {}), window, cx);
        }
        self.compare(window, cx);
        self.follow(window, cx);
    }
    /// Notes how the items of both panes differ.
    pub fn compare(&mut self, _: &Window, _: &mut Context<Self>) {
        let t = &mut self.tabs[self.active];
        if t.panes.len() != 2 {
            return;
        }
        let real = |p: &Pane| p.shown().is_some() && !p.searching() && !p.path().is_empty();
        let on = t.comparing && t.panes.iter().all(real);
        for i in 0..2 {
            t.panes[i].marks = if on { t.panes[i].session.compare(&t.panes[1 - i].session).into_iter().filter(|m| m.1 != "same").collect() } else { HashMap::new() };
        }
    }
    pub fn change_view(&mut self, id: u32, change: impl FnOnce(&mut ViewSpec), window: &Window, cx: &mut Context<Self>) {
        let Some(p) = self.find(id) else { return };
        let before = p.spec.clone();
        change(&mut p.spec);
        let (new, special) = (p.spec.clone(), p.searching() || p.is_bin());
        if before == new {
            return;
        }
        p.busy += 1;
        let (s, home, again) = (p.session.clone(), p.path().is_empty(), p.searching() && before.show_hidden != new.show_hidden);
        if !special {
            self.store.sort = match new.sort { SortKey::Modified => "modified", SortKey::Type => "type", SortKey::Size => "size", _ => "name" }.into();
            self.store.desc = new.desc;
        }
        self.store.hidden = new.show_hidden;
        self.store.group = match new.group { GroupBy::None => "none", GroupBy::Name => "name", GroupBy::Modified => "modified", GroupBy::Type => "type", GroupBy::Size => "size" }.into();
        self.store.save();
        cx.notify();
        if again {
            // hidden folders were not looked into, so this needs a new search
            self.refresh(window, cx);
        }
        self.run(window, cx, move || if !home { s.set_spec(new) }, move |me, (), _, _| {
            if let Some(p) = me.find(id) {
                p.busy -= 1;
                if p.busy == 0 && !p.path().is_empty() {
                    p.session.set_spec(p.spec.clone()); // does nothing unless two changes overtook each other
                }
            }
        });
    }
    pub fn sort_by(&mut self, id: u32, key: SortKey, window: &Window, cx: &mut Context<Self>) {
        self.change_view(id, |v| {
            v.desc = if v.sort == key { !v.desc } else { matches!(key, SortKey::Modified | SortKey::Size) };
            v.sort = key;
        }, window, cx);
    }
    pub fn look_like(&mut self, look: Look, window: &Window, cx: &mut Context<Self>) {
        self.store.layout = look.word().into();
        self.store.save();
        let p = self.pane_mut();
        p.look = look;
        p.lay_out();
        if let Some((at, _)) = p.focus {
            p.reveal(at);
        }
        self.set_columns(window, cx);
        cx.notify();
    }
    pub fn refresh(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.pane().searching() {
            let (t, i) = (self.active, self.tab().focus);
            let p = self.tabs[t].panes.remove(i);
            self.load(&p, window, cx);
            self.tabs[t].panes.insert(i, p);
        } else {
            let s = self.pane().session.clone();
            std::thread::spawn(move || s.refresh());
        }
    }

    // -------------------------------------------------------------- searching and typing paths
    fn search_box(&mut self, id: u32, text: &str, e: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.find(id) else { return };
        let (home, looking) = (p.path().is_empty(), p.searching());
        match e {
            InputEvent::Change if home => self.finder_types(text.trim().to_lowercase(), window, cx),
            InputEvent::Change if !looking => {
                let text = text.to_string();
                self.change_view(id, |v| v.filter = text, window, cx);
            }
            InputEvent::Focus if home => self.open_finder(window, cx),
            InputEvent::Focus => self.focus_pane(id, cx),
            InputEvent::PressEnter { .. } => {
                if home && let Some(i) = self.finder.on {
                    return self.finder_open(i, window, cx);
                }
                self.search_deep(window, cx);
            }
            _ => {}
        }
        cx.notify();
    }
    pub fn focus_pane(&mut self, id: u32, cx: &mut Context<Self>) {
        let t = &mut self.tabs[self.active];
        if let Some(i) = t.panes.iter().position(|p| p.id == id)
            && t.focus != i
        {
            t.focus = i;
            cx.notify();
        }
    }
    pub fn search_deep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.pane();
        let text = p.search.read(cx).value().trim().to_string();
        if text.is_empty() || p.far() {
            return;
        }
        let base = parse_search(p.path()).map_or(p.path(), |s| s.1).to_string();
        self.go(search_path(&base, &text), window, cx);
    }
    pub fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.pane();
        if let Some((_, base)) = parse_search(p.path()) {
            let base = base.to_string();
            return self.go(base, window, cx);
        }
        let (id, box_) = (p.id, p.search.clone());
        box_.update(cx, |i, cx| i.set_value("", window, cx));
        self.finder.hits.clear();
        self.change_view(id, |v| v.filter.clear(), window, cx);
        self.focus.focus(window, cx);
    }
    fn submit_address(&mut self, id: u32, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_pane(id, cx);
        let p = self.pane();
        let word = text.trim().to_lowercase();
        if word.is_empty() {
            return self.focus.focus(window, cx);
        }
        let base = parse_search(p.path()).map_or(p.path(), |s| s.1).to_string();
        let far = p.far();
        let known = if base.is_empty() { self.home.places.iter().map(|p| (&p.name, &p.path)).chain(self.home.drives.iter().map(|d| (&d.name, &d.path))).find(|(n, _)| n.to_lowercase() == word).map(|p| p.1.clone()) } else { None };
        let (b, text2) = (base.clone(), text.clone());
        self.run(window, cx, move || known.or_else(|| vynk_core::paths::resolve(&b, &text2)), move |s, to, w, cx| match to {
            Some(to) => s.go(to.to_string_lossy().into_owned(), w, cx),
            None if far => s.say(t("Searching in subfolders works only on this PC. Here you can filter the open folder."), false, cx),
            None => s.go(search_path(&base, text.trim()), w, cx),
        });
    }
    pub fn type_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.pane_mut();
        p.typing_path = true;
        let text = if p.searching() { String::new() } else { p.path().to_string() };
        p.address.clone().update(cx, |i, cx| {
            i.set_value(text, window, cx);
            i.focus(window, cx);
            i.select_all(window, cx);
        });
        cx.notify();
    }
    pub fn to_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pane().search.clone().update(cx, |i, cx| {
            i.focus(window, cx);
            i.select_all(window, cx);
        });
    }

    fn open_finder(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.finder.open = true;
        self.finder.on = None;
        if !self.store.recent {
            return self.finder.recent.clear();
        }
        self.run(window, cx, || vynk_core::recent::recent(12), |s, r, _, _| s.finder.recent = r.into_iter().map(|r| Hit { path: r.path, dir: false, at: r.at }).collect());
    }
    fn finder_types(&mut self, word: String, window: &Window, cx: &mut Context<Self>) {
        self.finder.open = true;
        self.finder.on = None;
        self.finder.asked += 1;
        if word.is_empty() {
            return self.finder.hits.clear();
        }
        let n = self.finder.asked;
        self.run(window, cx, move || engine().quick(&word), move |s, h, _, _| {
            if s.finder.asked == n {
                s.finder.hits = h;
            }
        });
    }
    /// What is in the box now: found names, or else the recent files that fit.
    pub fn found(&self, cx: &App) -> (bool, Vec<&Hit>) {
        if !self.finder.open {
            return (false, Vec::new());
        }
        let word = self.pane().search.read(cx).value().trim().to_lowercase();
        if !word.is_empty() && !self.finder.hits.is_empty() {
            return (true, self.finder.hits.iter().collect());
        }
        (false, self.finder.recent.iter().filter(|h| title(&h.path.to_string_lossy()).to_lowercase().contains(&word)).collect())
    }
    pub fn finder_open(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, dir)) = self.found(cx).1.get(i).map(|h| (h.path.clone(), h.dir)) else { return };
        self.finder.open = false;
        let text = path.to_string_lossy().into_owned();
        if dir || is_archive(&text) {
            return self.go(text, window, cx);
        }
        self.launch(path, window, cx);
    }
    fn launch(&mut self, path: PathBuf, window: &Window, cx: &mut Context<Self>) {
        self.run(window, cx, move || engine::launch(path), |s, r, w, cx| match r {
            Ok(Some(drive)) => {
                s.load_home(w, cx);
                s.go(drive.to_string_lossy().into_owned(), w, cx);
            }
            Ok(None) => {}
            Err(e) => s.say(e, false, cx),
        });
    }

    // -------------------------------------------------------------- passwords and questions
    pub fn ask(&mut self, title: String, text: String, yes: String, run: Act, cx: &mut Context<Self>) {
        self.dialog = Some(Dialog::Ask { title, text, yes, no: t("Cancel"), run });
        cx.notify();
    }
    /// Asks for the password of an archive, and goes on when it is right.
    fn ask_password(&mut self, pane: u32, id: Option<u32>, name: &str, then: Act, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).masked(true));
        input.update(cx, |i, cx| i.focus(window, cx));
        let watch = cx.subscribe_in(&input, window, |s: &mut Self, _, e: &InputEvent, w, cx| if let InputEvent::PressEnter { .. } = e { s.answer(true, w, cx) });
        self.dialog = Some(Dialog::Password { title: tf("Password for {0}", &[name]), id, pane, input, wrong: false, checking: false, then, _watch: watch });
        cx.notify();
    }
    /// Yes or no to the question on show.
    pub fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(Dialog::Password { id, pane, input, checking, .. }) = &mut self.dialog
            && yes
        {
            if std::mem::replace(checking, true) {
                return;
            }
            let (id, pane, word) = (*id, *pane, input.read(cx).value().to_string());
            let Some(s) = self.find(pane).map(|p| p.session.clone()) else { return self.dialog = None };
            return self.run(window, cx, move || engine().unlock(&s, id, &word), |s, r, w, cx| {
                let Some(Dialog::Password { wrong, checking, input, then, .. }) = &mut s.dialog else { return };
                *checking = false;
                match r {
                    Ok(false) => {
                        *wrong = true;
                        input.clone().update(cx, |i, cx| i.select_all(w, cx));
                    }
                    Ok(true) => {
                        let then = then.clone();
                        s.dialog = None;
                        s.focus.focus(w, cx);
                        then(s, w, cx);
                    }
                    Err(e) => {
                        s.dialog = None;
                        s.say(e, false, cx);
                    }
                }
            });
        }
        self.focus.focus(window, cx);
        if let Some(Dialog::Ask { run, .. }) = self.dialog.take()
            && yes
        {
            run(self, window, cx);
        }
    }
    /// What isn't on the disk is brought there before it can be used.
    pub fn fetched(&mut self, ids: Vec<u32>, look: bool, then: Act, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.pane();
        if !p.away() {
            return then(self, window, cx);
        }
        let (pane, s, name) = (p.id, p.session.clone(), title(p.packed().unwrap_or(p.path())));
        let label = if p.packed().is_some() { t("Unpacking") } else { t("Downloading") };
        let again = ids.clone();
        self.work(label, window, cx, move |step| engine().fetch(&s, &ids, look, step), move |me, r, w, cx| match r {
            Ok(true) => then(me, w, cx),
            Ok(false) => {}
            Err(e) if e == "password" => {
                let retry = act(move |me, w, cx| me.fetched(again.clone(), look, then.clone(), w, cx));
                me.ask_password(pane, None, &name, retry, w, cx);
            }
            Err(e) => me.say(e, false, cx),
        });
    }

    // -------------------------------------------------------------- what can be done with files
    pub fn open_row(&mut self, r: &Row, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.pane();
        if p.is_bin() {
            return self.say(t("Restore it first, then it can be opened."), false, cx);
        }
        if r.dir || (!p.away() && is_archive(&r.name)) {
            let to = p.full(r);
            return self.go(to, window, cx);
        }
        let (s, id) = (p.session.clone(), r.id);
        self.fetched(vec![id], true, act(move |me, w, cx| {
            let s = s.clone();
            me.run(w, cx, move || engine().open_file(&s, id), |me, r, w, cx| match r {
                Ok(Some(inner)) => {
                    me.load_home(w, cx); // it may be a new drive
                    me.go(inner.to_string_lossy().into_owned(), w, cx);
                }
                Ok(None) => {}
                Err(e) => me.say(e, false, cx),
            });
        }), window, cx);
    }
    fn label(&self, plain: &str) -> String {
        match self.pane().packed() {
            Some(p) => tf("Changing {0}", &[&title(p)]),
            None => t(plain),
        }
    }
    pub fn copy(&mut self, kind: Transfer, window: &mut Window, cx: &mut Context<Self>) {
        let (ids, s, owner) = (self.pane().chosen(), self.pane().session.clone(), self.window);
        if ids.is_empty() {
            return;
        }
        let then = {
            let ids = ids.clone();
            act(move |me, w, cx| {
                let (s, ids) = (s.clone(), ids.clone());
                me.run(w, cx, move || engine().copy(&s, &ids, kind, owner), |me, r, _, cx| if let Err(e) = r { me.say(e, false, cx) });
            })
        };
        if kind == Transfer::Copy { self.fetched(ids, false, then, window, cx) } else { then(self, window, cx) }
    }
    pub fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (s, owner) = (self.pane().session.clone(), self.window);
        let what = if self.pane().packed().is_some() { t("Added to the archive.") } else { String::new() };
        self.operate(self.label("Copying"), what, window, cx, move |step| engine().paste(&s, owner, step));
    }
    /// The chosen thing, or how many there are, for a question.
    fn named(&self) -> String {
        match self.pane().one() {
            Some(r) => format!("“{}”", r.name),
            None => items(self.pane().ids.len()),
        }
    }
    pub fn recycle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.pane();
        if p.ids.is_empty() {
            return;
        }
        if p.is_bin() {
            return self.erase(false, cx);
        }
        let (s, ids, ui) = (p.session.clone(), p.chosen(), Ui::Window(self.window));
        let (packed, far) = (p.packed().is_some(), p.far());
        let label = self.label("Deleting");
        let what = if packed { t("Deleted from the archive.") } else { t("Moved # to the Recycle Bin.") };
        let run = act(move |me, w, cx| {
            let (s, ids) = (s.clone(), ids.clone());
            me.operate(label.clone(), what.clone(), w, cx, move |step| engine().recycle(&s, &ids, ui, step));
        });
        if far {
            let top = crumbs(p.path()).first().map(|c| c.0.clone()).unwrap_or_default();
            return self.ask(tf("Delete {0}?", &[&self.named()]), tf("There is no Recycle Bin on {0}. This can’t be undone.", &[&top]), t("Delete for good"), run, cx);
        }
        run(self, window, cx);
    }
    pub fn erase(&mut self, all: bool, cx: &mut Context<Self>) {
        let (s, ids) = (self.pane().session.clone(), if all { Vec::new() } else { self.pane().chosen() });
        if !all && ids.is_empty() {
            return;
        }
        let what = if all { t("everything in the Recycle Bin") } else { self.named() };
        self.ask(tf("Delete {0} for good?", &[&what]), t("This can’t be undone."), t("Delete for good"), act(move |me, w, cx| {
            let (s, ids) = (s.clone(), ids.clone());
            me.work(t("Deleting for good"), w, cx, move |step| engine().erase(&s, &ids, step), |me, r, _, cx| match r {
                Ok(true) => me.say(t("Deleted for good."), false, cx),
                Ok(false) => me.say(t("Stopped. What was deleted until then is gone."), false, cx),
                Err(e) => me.say(e, false, cx),
            });
        }), cx);
    }
    pub fn restore(&mut self, all: bool, window: &Window, cx: &mut Context<Self>) {
        let (s, ids, ui) = (self.pane().session.clone(), if all { Vec::new() } else { self.pane().chosen() }, Ui::Window(self.window));
        if all || !ids.is_empty() {
            self.operate(t("Working"), t("Restored #."), window, cx, move |_| engine().restore(&s, &ids, ui));
        }
    }
    pub fn duplicate(&mut self, window: &Window, cx: &mut Context<Self>) {
        let p = self.pane();
        if !p.searching() && !p.ids.is_empty() {
            let (s, ids, ui) = (p.session.clone(), p.chosen(), Ui::Window(self.window));
            self.operate(t("Copying"), t("Copied #."), window, cx, move |_| engine().duplicate(&s, &ids, ui));
        }
    }
    /// Copies or moves what is chosen into the other pane.
    pub fn send_over(&mut self, kind: Transfer, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.other().filter(|o| !o.path().is_empty()) else { return };
        let (to, name, place) = (o.session.clone(), title(o.path()), is_place(o.path()));
        let (s, ids, ui) = (self.pane().session.clone(), self.pane().chosen(), Ui::Window(self.window));
        if ids.is_empty() {
            return;
        }
        let what = if kind == Transfer::Move { tf("Moved # to {0}.", &[&name]) } else if place { tf("Copied to {0}.", &[&name]) } else { tf("Copied # to {0}.", &[&name]) };
        let label = tf("Copying to {0}", &[&name]);
        let all = ids.clone();
        self.fetched(all, false, act(move |me, w, cx| {
            let (s, ids, to) = (s.clone(), ids.clone(), to.clone());
            me.operate(label.clone(), what.clone(), w, cx, move |step| engine().send_to(&s, &ids, &to, kind, ui, step));
        }), window, cx);
    }
    pub fn tag(&mut self, colour: Option<&'static str>, window: &Window, cx: &mut Context<Self>) {
        let (s, ids) = (self.pane().session.clone(), self.pane().chosen());
        if ids.is_empty() {
            return;
        }
        let list = self.pane().path().starts_with("search:tag:");
        self.run(window, cx, move || {
            let r = tags::set(&engine::chosen(&s, &ids)?, colour);
            engine().redraw_all();
            r
        }, move |me, r, w, cx| match r {
            Err(e) => me.say(e, false, cx),
            Ok(()) if list => me.refresh(w, cx),
            Ok(()) => {}
        });
    }
    pub fn new_folder(&mut self, window: &Window, cx: &mut Context<Self>) {
        let p = self.pane();
        if p.path().is_empty() || p.searching() || p.is_bin() || p.fixed() {
            return;
        }
        let (id, s, ui) = (p.id, p.session.clone(), Ui::Window(self.window));
        self.work(self.label("Working"), window, cx, move |step| engine().new_folder(&s, ui, step), move |me, r, w, cx| match r {
            Err(e) => me.say(e, false, cx),
            Ok(name) => {
                if let Some(p) = me.find(id) {
                    p.pending = Some(Pending { name, rename: true });
                }
                me.changed(id, w, cx);
            }
        });
    }
    pub fn new_text(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (id, s, name) = (self.pane().id, self.pane().session.clone(), t("New text file"));
        self.run(window, cx, move || engine().new_text(&s, &name), move |me, r, w, cx| match r {
            Err(e) => me.say(e, false, cx),
            Ok(name) => {
                if let Some(p) = me.find(id) {
                    p.pending = Some(Pending { name, rename: true });
                }
                me.changed(id, w, cx);
            }
        });
    }
    pub fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.pane();
        if p.is_bin() {
            return self.say(t("Restore it first, then it can be renamed."), false, cx);
        }
        if p.ids.len() > 1 {
            return if p.away() { self.say(t("Here, items are renamed one at a time."), false, cx) } else { self.rename_many(window, cx) };
        }
        let Some(row) = p.one().filter(|_| !p.fixed()) else { return };
        let pane = p.id;
        // without the ending, as that is seldom meant
        let stem = if row.dir { row.name.len() } else { row.name.rfind('.').filter(|&i| i > 0).unwrap_or(row.name.len()) };
        let name = row.name.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        input.update(cx, |i, cx| {
            i.focus(window, cx);
            i.set_selected_range(0..stem, cx);
        });
        let watch = cx.subscribe_in(&input, window, |s: &mut Self, _, e: &InputEvent, w, cx| match e {
            InputEvent::PressEnter { .. } => s.finish_rename(true, w, cx),
            // when the user only switches to another window, the box stays: a half-typed name must not be saved
            InputEvent::Blur if w.is_window_active() => s.finish_rename(true, w, cx),
            _ => {}
        });
        self.renaming = Some(Renaming { pane, row, input, _watch: watch });
        cx.notify();
    }
    pub fn finish_rename(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.renaming.take() else { return };
        cx.notify();
        if r.input.focus_handle(cx).is_focused(window) {
            self.focus.focus(window, cx);
        }
        let name = r.input.read(cx).value().trim().to_string();
        if !save || name.is_empty() || name == r.row.name {
            return;
        }
        let (label, ui) = (self.label("Working"), Ui::Window(self.window));
        let Some(p) = self.find(r.pane) else { return };
        let (s, id, pane, looking) = (p.session.clone(), r.row.id, p.id, p.searching());
        let new = name.clone();
        self.work(label, window, cx, move |step| engine().rename(&s, id, &new, ui, step), move |me, r, w, cx| match r {
            Err(e) => me.say(e, false, cx),
            Ok(r) if r.done && !looking => {
                if let Some(p) = me.find(pane) {
                    p.pending = Some(Pending { name, rename: false });
                }
                me.changed(pane, w, cx);
            }
            Ok(_) => {}
        });
    }
    /// Makes an archive of what is chosen, or unpacks one.
    pub fn zip(&mut self, unpack: bool, kind: &'static str, window: &Window, cx: &mut Context<Self>) {
        let p = self.pane();
        let packed = p.packed().map(str::to_string);
        let ids = if packed.is_some() { Vec::new() } else { p.chosen() };
        let row = p.one().filter(|_| packed.is_none());
        let from = packed.as_deref().map(title).or(row.as_ref().map(|r| r.name.clone())).unwrap_or_default();
        let (pane, s, id) = (p.id, p.session.clone(), row.map(|r| r.id));
        let label = if unpack { tf("Unpacking {0}", &[&from]) } else { tf("Making a {0} file", &[kind]) };
        self.work(label, window, cx, move |step| engine().zip(&s, &ids, unpack, kind, step), move |me, r, w, cx| match r {
            Err(e) if e == "password" => me.ask_password(pane, id, &from, act(move |me, w, cx| me.zip(unpack, kind, w, cx)), w, cx),
            Err(e) => me.say(e, false, cx),
            Ok(None) => me.say(t("Cancelled."), false, cx),
            Ok(Some(name)) => {
                me.say(if unpack { tf("Unpacked into \"{0}\".", &[&name]) } else { tf("Made \"{0}\".", &[&name]) }, true, cx);
                if let Some(p) = packed {
                    let to = join(&parent(&p), &name);
                    return me.go(to, w, cx);
                }
                if let Some(p) = me.find(pane).filter(|p| !p.searching()) {
                    p.pending = Some(Pending { name, rename: false });
                }
                me.changed(pane, w, cx);
            }
        });
    }
    pub fn convert(&mut self, to: &'static str, window: &Window, cx: &mut Context<Self>) {
        let (s, ids) = (self.pane().session.clone(), self.pane().chosen());
        let what = self.pane().one().map_or_else(|| items(ids.len()), |r| r.name);
        self.work(tf("Converting {0}", &[&what]), window, cx, move |step| engine().convert(&s, &ids, to, step), |me, r, _, cx| match r {
            Err(e) => me.say(e, false, cx),
            Ok(None) => me.say(t("Cancelled. What was finished is kept."), false, cx),
            Ok(Some(1)) => me.say(t("Made a new file beside the original."), true, cx),
            Ok(Some(n)) => me.say(tf("Made {0} new files beside the originals.", &[&count(n)]), true, cx),
        });
    }
    pub fn undo(&mut self, again: bool, window: &Window, cx: &mut Context<Self>) {
        let ui = Ui::Window(self.window);
        self.toast = None;
        self.run(window, cx, move || engine().undo(again, ui), |s, r, _, cx| s.say(r.unwrap_or_else(|e| e), false, cx));
    }
    pub fn save_back(&mut self, copy: u32, window: &Window, cx: &mut Context<Self>) {
        let Some(at) = self.copies.iter().position(|c| c.0 == copy) else { return };
        let (_, name, archive) = self.copies.remove(at);
        let what = tf(if archive { "\"{0}\" is saved in the archive." } else { "\"{0}\" is saved." }, &[&name]);
        let ui = Ui::Window(self.window);
        self.operate(t("Working"), what, window, cx, move |step| engine().save_back(copy, ui, step));
    }
    pub fn windows_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (s, ids, owner) = (self.pane().session.clone(), self.pane().chosen(), self.window);
        self.run(window, cx, move || windows_shell::show_menu(engine::chosen(&s, &ids)?, owner).map_err(|e| e.to_string()), |s, r, _, cx| if let Err(e) = r { s.say(e, false, cx) });
    }
    pub fn eject(&mut self, path: PathBuf, window: &Window, cx: &mut Context<Self>) {
        let drive = path.clone();
        self.run(window, cx, move || vynk_core::iso::eject(&path), move |s, (), w, cx| {
            if Path::new(s.pane().path()).starts_with(&drive) {
                s.go(String::new(), w, cx);
            }
            s.load_home(w, cx);
        });
    }
    pub fn favourite(&mut self, path: String, cx: &mut Context<Self>) {
        let f = &mut self.store.favourites;
        match f.iter().position(|p| *p == path) {
            Some(i) => _ = f.remove(i),
            None => f.push(path),
        }
        self.store.save();
        cx.notify();
    }
    pub fn smart(&self) -> Vec<Smart> {
        self.store.smart.clone().unwrap_or_else(|| {
            [("PDFs this month", "pdfs this month"), ("Photos this month", "photos this month"), ("Files over 500 MB", "files over 500 mb")].map(|(n, q)| Smart { name: t(n), path: search_path("", q) }).to_vec()
        })
    }
    pub fn keep_smart(&mut self, all: Vec<Smart>, cx: &mut Context<Self>) {
        self.store.smart = Some(all);
        self.store.save();
        cx.notify();
    }

    // -------------------------------------------------------------- dragging
    /// Files let go over a folder, a place or a tab. `inside`: they came from this window, and are moved.
    pub fn dropped(&mut self, files: Vec<PathBuf>, to: String, inside: bool, window: &Window, cx: &mut Context<Self>) {
        let m = window.modifiers();
        let kind = if to == BIN || (inside && !m.control) || (!inside && m.shift) { Transfer::Move } else { Transfer::Copy };
        // letting go where they already are is no wish
        if files.is_empty() || (kind == Transfer::Move && files.iter().all(|f| f.parent() == Some(Path::new(&to)))) || files.iter().any(|f| Path::new(&to).starts_with(f)) {
            return;
        }
        let name = title(&to);
        let what = if to == BIN { t("Moved # to the Recycle Bin.") } else if kind == Transfer::Move { tf("Put # into {0}.", &[&name]) } else { tf("Copied # into {0}.", &[&name]) };
        let label = if to == BIN { t("Deleting") } else { tf("Copying to {0}", &[&name]) };
        let ui = Ui::Window(self.window);
        self.operate(label, what, window, cx, move |step| engine().transfer(kind, &files, Path::new(&to), ui, step));
    }
    /// Goes on with a copy that was cut short, or leaves it.
    pub fn go_on(&mut self, id: &str, on: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(at) = self.halted.iter().position(|n| n.id == id) else { return };
        let note = self.halted.remove(at);
        let name = title(&note.dest.to_string_lossy());
        if on {
            self.operate(tf("Copying to {0}", &[&name]), tf("Copied # to {0}.", &[&name]), window, cx, move |step| engine().resume(&note, step));
        } else {
            self.run(window, cx, move || engine().leave(&note), |_, _, _, _| {});
        }
        cx.notify();
    }
    pub fn dropped_inside(&mut self, d: &Dragged, to: String, window: &mut Window, cx: &mut Context<Self>) {
        self.press = None;
        let Some(p) = self.find(d.pane) else { return };
        let (s, ids, away) = (p.session.clone(), p.chosen(), p.away());
        self.fetched(ids.clone(), false, act(move |me, w, cx| {
            let (s, ids, to) = (s.clone(), ids.clone(), to.clone());
            me.run(w, cx, move || engine::to_read(&s, &ids).and_then(|p| vynk_core::away::real(p, &mut |_, _| true).map_err(|e| e.to_string())), move |me, r, w, cx| match r {
                Ok(files) => me.dropped(files, to, !away, w, cx),
                Err(e) => me.say(e, false, cx),
            });
        }), window, cx);
    }

    // -------------------------------------------------------------- mouse
    pub fn mouse_down(&mut self, pane: u32, at: usize, row: &Row, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.as_ref().is_some_and(|r| r.row.id == row.id && r.pane == pane) {
            return;
        }
        self.focus_pane(pane, cx);
        self.focus.focus(window, cx);
        self.press = None;
        // twice on the same item, not on what moved to its place
        let twice = e.click_count > 1 && self.last == Some((pane, row.id));
        self.last = (!twice).then_some((pane, row.id));
        let p = self.pane_mut();
        let was = p.ids.contains(&row.id);
        match e.button {
            MouseButton::Right if !was => p.pick(at, row.id),
            MouseButton::Middle if row.dir && !p.is_bin() => {
                let to = p.full(row);
                self.open_tab(&to, window, cx);
            }
            MouseButton::Left if e.modifiers.shift => p.extend(at),
            MouseButton::Left if e.modifiers.control => {
                if !p.ids.remove(&row.id) {
                    p.ids.insert(row.id);
                }
                p.anchor = at;
                p.focus = Some((at, row.id));
            }
            MouseButton::Left if twice => self.open_row(row, window, cx),
            // a plain click on one of several chosen items chooses just that one, once the button is up again
            MouseButton::Left if was => self.press = Some((at, row.id)),
            MouseButton::Left => p.pick(at, row.id),
            _ => {}
        }
        self.follow(window, cx);
        cx.notify();
    }
    pub fn mouse_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((at, id)) = self.press.take() {
            self.pane_mut().pick(at, id);
            self.follow(window, cx);
            cx.notify();
        }
    }

    // -------------------------------------------------------------- pictures of files
    /// The picture of a file, asked for when it isn't known yet.
    pub fn picture(&mut self, path: String, modified: i64, size: i32, icon: bool) -> Option<Arc<Image>> {
        let key = format!("{size}{icon}{modified}{path}");
        match self.pictures.get(&key) {
            Some(Picture::There(i)) => Some(i.clone()),
            Some(_) => None,
            None => {
                engine::draw(key.clone(), path.into(), size, icon);
                self.pictures.insert(key, Picture::Asked);
                None
            }
        }
    }

    // -------------------------------------------------------------- menus
    pub fn open_menu(&mut self, at: Point<Pixels>, list: Vec<Option<Item>>, dots: bool, cx: &mut Context<Self>) {
        self.menu = Some(Menu { at, list, dots, on: None });
        cx.notify();
    }
    pub fn item(&self, name: &str, key: &str, run: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) -> Option<Item> {
        // a command's key, or a word to show in its place
        let key = if keys::ALL.iter().any(|k| k.0 == key) { keys::key_of(&self.store.keys, key) } else { key.into() };
        Some(Item { name: name.into(), key, run: act(run) })
    }
    pub fn file_menu(&mut self, row: Option<Row>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let p = self.pane();
        let (many, bin, looking, fixed, far) = (p.ids.len() > 1, p.is_bin(), p.searching(), p.fixed(), p.far());
        let away = p.away();
        let star_path = row.as_ref().filter(|_| !many).map_or_else(|| p.path().to_string(), |r| p.full(r));
        let star = self.item(&t(if self.store.favourites.contains(&star_path) { "Remove from favourites" } else { "Add to favourites" }), "", move |s, _, cx| s.favourite(star_path.clone(), cx));
        let refresh = self.item(&t("Refresh"), "refresh", |s, w, cx| s.refresh(w, cx));
        let group = self.item(&t("Group…"), "", move |s, _, cx| s.group_menu(at, cx));
        let unzip = self.item(&t("Unpack all"), "", |s, w, cx| s.zip(true, "zip", w, cx));
        let paste = self.item(&t("Paste"), "paste", |s, w, cx| s.paste(w, cx));
        let folder = self.item(&t("New folder"), "newFolder", |s, w, cx| s.new_folder(w, cx));
        let open = self.item(&t("Open"), "open", |s, w, cx| s.command("open", w, cx));
        let copy = self.item(&t("Copy"), "copy", |s, w, cx| s.copy(Transfer::Copy, w, cx));
        let rename = self.item(&t(if many { "Rename these…" } else { "Rename" }), "rename", |s, w, cx| s.start_rename(w, cx));
        let location = self.item(&t("Open file location"), "", |s, w, cx| s.location(w, cx));
        let other = self.other().map(|o| o.path().to_string()).filter(|o| !o.is_empty() && *o != BIN);
        let mut l: Vec<Option<Item>> = Vec::new();
        let Some(r) = row else {
            if bin {
                l.extend([group, refresh]);
            } else if looking {
                l.push(refresh);
            } else if away {
                if !fixed {
                    l.extend([paste, folder, None]);
                }
                if !far {
                    l.push(unzip);
                }
                l.push(refresh);
                if far {
                    l.push(star);
                }
            } else {
                let here = p.path().to_string();
                let (a, b, d) = (here.clone(), here.clone(), here);
                let text = self.item(&t("New text file"), "", |s, w, cx| s.new_text(w, cx));
                l.extend([paste, None, folder, text, refresh, group, None, star]);
                l.push(self.item(&t("Deleted files…"), "", |s, w, cx| s.open_versions(None, w, cx)));
                l.push(self.item(&t("What takes up space here…"), "", move |s, w, cx| s.open_space(a.clone(), w, cx)));
                l.push(self.item(&t("Find duplicates here…"), "", move |s, w, cx| s.open_twins(b.clone(), w, cx)));
                l.push(self.item(&t("Rules for this folder…"), "", move |s, w, cx| s.open_rules(d.clone(), w, cx)));
            }
            return self.open_menu(at, l, false, cx);
        };
        let look = self.item(&t("Preview"), "preview", |s, w, cx| s.preview(w, cx));
        if bin {
            l.push(self.item(&t("Restore"), "", |s, w, cx| s.restore(false, w, cx)));
            if !many {
                l.push(look);
            }
            l.extend([None, self.item(&t("Delete for good…"), "recycle", |s, _, cx| s.erase(false, cx))]);
            return self.open_menu(at, l, false, cx);
        }
        let over = other.as_ref().map(|o| self.item(&tf("Copy to {0}", &[&title(o)]), &t("Other pane"), |s, w, cx| s.send_over(Transfer::Copy, w, cx)));
        if !many {
            l.push(open);
            if !(away && r.dir) {
                l.push(look);
            }
        }
        if away {
            if r.folder.is_some() && !many {
                l.push(location);
            }
            l.push(copy);
            l.extend(over);
            if !fixed && !looking {
                l.push(None);
                if !many {
                    l.push(rename);
                }
                l.push(self.item(&t(if far { "Delete for good…" } else { "Delete from the archive" }), "recycle", |s, w, cx| s.recycle(w, cx)));
            }
            return self.open_menu(at, l, false, cx);
        }
        if r.dir && !many {
            let to = p.full(&r);
            l.push(self.item(&t("Open in new tab"), &t("Middle click"), move |s, w, cx| s.open_tab(&to, w, cx)));
        }
        if r.folder.is_some() && !many {
            l.push(location);
        }
        if !many {
            l.push(None);
        }
        l.push(self.item(&t("Cut"), "cut", |s, w, cx| s.copy(Transfer::Move, w, cx)));
        l.push(copy);
        if !looking {
            l.push(self.item(&t("Make a copy here"), "duplicate", |s, w, cx| s.duplicate(w, cx)));
        }
        l.extend(over);
        if let Some(o) = other.filter(|o| !is_place(o)) {
            l.push(self.item(&tf("Move to {0}", &[&title(&o)]), &t("Other pane"), |s, w, cx| s.send_over(Transfer::Move, w, cx)));
        }
        l.extend([rename, self.item(&t("Move to Recycle Bin"), "recycle", |s, w, cx| s.recycle(w, cx)), None]);
        if r.dir && !many {
            l.push(star);
        }
        if !many && !r.dir && is_archive(&r.name) {
            l.push(self.item(&t("Unpack here"), "", |s, w, cx| s.zip(true, "zip", w, cx)));
        } else {
            l.push(self.item(&t("Make a zip file"), "", |s, w, cx| s.zip(false, "zip", w, cx)));
            l.push(self.item(&t("Make another archive…"), "", move |s, _, cx| {
                let list = [("zip", "Zip: opens everywhere"), ("7z", "7z: the smallest"), ("tar.zst", "tar.zst: the quickest"), ("tar.gz", "tar.gz: for Linux and Mac"), ("tar", "tar: not made smaller")].map(|(k, n)| s.item(&t(n), "", move |s, w, cx| s.zip(false, k, w, cx)));
                s.open_menu(at, list.into(), false, cx);
            }));
        }
        let forms = forms_for(&r.name);
        if !r.dir && !forms.is_empty() {
            l.push(self.item(&t("Convert…"), "", move |s, _, cx| {
                let list = forms.iter().map(|&(to, n)| s.item(&tf("Make a {0}", &[&t(n)]), "", move |s, w, cx| s.convert(to, w, cx))).collect();
                s.open_menu(at, list, false, cx);
            }));
        }
        l.push(self.item(&t("Send to another PC…"), "", |s, w, cx| s.open_nearby(true, w, cx)));
        if !r.dir && !many {
            let r = r.clone();
            l.push(self.item(&t("Previous versions…"), "", move |s, w, cx| s.open_versions(Some(r.clone()), w, cx)));
        }
        l.extend([None, self.item(&t("More options…"), "", |s, w, cx| s.windows_menu(w, cx))]);
        self.open_menu(at, l, true, cx);
    }
    pub fn group_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let p = self.pane();
        let (id, now, date) = (p.id, p.spec.group, if p.is_bin() { "By day deleted" } else { "By date" });
        let list = [(GroupBy::None, "No groups"), (GroupBy::Name, "By name"), (GroupBy::Modified, date), (GroupBy::Type, "By type"), (GroupBy::Size, "By size")]
            .map(|(by, n)| self.item(&t(n), if by == now { "✓" } else { "" }, move |s, w, cx| s.change_view(id, |v| v.group = by, w, cx)));
        self.open_menu(at, list.into(), false, cx);
    }
    /// The buttons that have no room beside a second pane.
    pub fn more_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let p = self.pane();
        let shown = p.spec.show_hidden;
        let mut list = vec![
            self.item(&t("New folder"), "newFolder", |s, w, cx| s.new_folder(w, cx)),
            self.item(&t("Refresh"), "refresh", |s, w, cx| s.refresh(w, cx)),
            None,
        ];
        for (c, n) in [("list", "Show as a list"), ("tiles", "Show as pictures"), ("columns", "Show in columns"), ("hidden", if shown { "Hide hidden items" } else { "Show hidden items" })] {
            list.push(self.item(&t(n), c, move |s, w, cx| s.command(c, w, cx)));
        }
        list.push(self.item(&t("Group…"), "", move |s, _, cx| s.group_menu(at, cx)));
        self.open_menu(at, list, false, cx);
    }
    pub fn tab_menu(&mut self, id: u32, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else { return };
        let like = Kept { pinned: false, ..Self::keep(tab) };
        let mut list = vec![
            self.item(&t(if tab.pinned { "Unpin" } else { "Pin" }), "", move |s, w, cx| s.pin(id, w, cx)),
            self.item(&t("Open another like this"), "", move |s, w, cx| s.add_tab(like.clone(), w, cx)),
            self.item(&t("Reopen closed tab"), "reopenTab", |s, w, cx| s.command("reopenTab", w, cx)),
            None,
            self.item(&t("Close"), "closeTab", move |s, w, cx| s.close_tab(id, w, cx)),
            self.item(&t("Close the others"), "", move |s, w, cx| {
                let gone: Vec<u32> = s.tabs.iter().filter(|t| t.id != id && !t.pinned).map(|t| t.id).collect();
                gone.into_iter().for_each(|g| s.close_tab(g, w, cx));
            }),
        ];
        if self.tabs.len() > 1 {
            list.insert(3, self.item(&t("Move to a new window"), "", move |s, w, cx| s.pull_out(id, None, w, cx)));
        }
        self.open_menu(at, list, false, cx);
    }
    /// Gives a tab a window of its own.
    pub fn pull_out(&mut self, id: u32, at: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id).filter(|_| self.tabs.len() > 1) else { return };
        crate::open_window(Some(vec![Self::keep(tab)]), Vec::new(), at, cx);
        self.close_tab(id, window, cx);
        self.closed.pop();
    }
    /// Puts a tab at the place of another. Pinned ones stay first.
    pub fn move_tab(&mut self, id: u32, to: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.pulled = None;
        let at = |s: &Self, id: u32| s.tabs.iter().position(|t| t.id == id);
        let (Some(from), Some(to), front) = (at(self, id), at(self, to), self.tab().id) else { return };
        if from == to || self.tabs[from].pinned != self.tabs[to].pinned {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = at(self, front).unwrap_or(0);
        self.settle(window, cx);
    }
    /// The language is another one: also the words that were put somewhere before.
    pub fn reworded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for p in self.tabs.iter().flat_map(|t| &t.panes) {
            let hint = Self::search_hint(p.path());
            p.search.update(cx, |i, cx| i.set_placeholder(hint, window, cx));
        }
        engine().redraw_all();
        cx.notify();
    }
    fn search_hint(path: &str) -> String {
        let base = parse_search(path).map_or(path, |l| l.1);
        if !base.is_empty() { t("Search this folder") } else if path.is_empty() { t("Search this PC: a name, or what it’s about") } else { t("Search this PC") }
    }
    /// Pinned tabs stand first.
    pub fn pin(&mut self, id: u32, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.tab().id;
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
            t.pinned = !t.pinned;
        }
        self.tabs.sort_by_key(|t| !t.pinned);
        self.active = self.tabs.iter().position(|t| t.id == now).unwrap_or(0);
        self.settle(window, cx);
    }
    pub fn location(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.pane().one() else { return };
        let Some(to) = r.folder else { return };
        self.go_to(&to, &r.name, window, cx);
    }
    /// Opens a folder with one item in it chosen.
    pub fn go_to(&mut self, folder: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.pane_mut();
        p.pending = Some(Pending { name: name.into(), rename: false });
        if p.path() == folder {
            if let Some((at, id)) = p.session.locate(name) {
                p.pending = None;
                p.pick(at, id);
            }
            return self.follow(window, cx);
        }
        self.go(folder, window, cx);
    }

    // -------------------------------------------------------------- keyboard
    pub fn command(&mut self, c: &str, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.tabs.len();
        let id = self.pane().id;
        match c {
            "newTab" => self.open_tab("", window, cx),
            "closeTab" => self.close_tab(self.tab().id, window, cx),
            "reopenTab" => if let Some(k) = self.closed.pop() { self.add_tab(k, window, cx) },
            "nextTab" => self.show_tab((self.active + 1) % n, window, cx),
            "lastTab" => self.show_tab((self.active + n - 1) % n, window, cx),
            "panes" => self.split(window, cx),
            "otherPane" => if let Some(o) = self.other().map(|o| o.id) {
                self.focus_pane(o, cx);
                self.focus.focus(window, cx);
            },
            "compare" => {
                let t = &mut self.tabs[self.active];
                t.comparing = !t.comparing && t.panes.len() == 2;
                self.compare(window, cx);
            }
            "undo" => self.undo(false, window, cx),
            "redo" => self.undo(true, window, cx),
            "back" => self.step(-1, window, cx),
            "forward" => self.step(1, window, cx),
            "up" => self.up(window, cx),
            "home" => self.go("", window, cx),
            "address" => self.type_path(window, cx),
            "search" => self.to_search(window, cx),
            "refresh" => self.refresh(window, cx),
            "open" => if let Some(r) = self.pane().one() { self.open_row(&r, window, cx) },
            "preview" => self.preview(window, cx),
            "details" => {
                self.store.details = !self.store.details;
                self.store.save();
                self.facts = Facts::default();
                self.follow(window, cx);
            }
            "settings" => self.open_settings(window, cx),
            "newFolder" => self.new_folder(window, cx),
            "rename" => self.start_rename(window, cx),
            "copy" => self.copy(Transfer::Copy, window, cx),
            "cut" => self.copy(Transfer::Move, window, cx),
            "paste" => self.paste(window, cx),
            "duplicate" => self.duplicate(window, cx),
            "recycle" => self.recycle(window, cx),
            "selectAll" => {
                let p = self.pane_mut();
                p.ids = p.session.range(0, p.total().saturating_sub(1)).into_iter().collect();
                self.follow(window, cx);
            }
            "list" => self.look_like(Look::List, window, cx),
            "tiles" => self.look_like(Look::Tiles, window, cx),
            "columns" => self.look_like(Look::Columns, window, cx),
            "hidden" => self.change_view(id, |v| v.show_hidden = !v.show_hidden, window, cx),
            _ => {}
        }
        cx.notify();
    }
    pub fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = keys::pressed(&e.keystroke);
        if keys.is_empty() {
            return;
        }
        let mine = self.focus.is_focused(window);
        if let Some((id, _)) = self.asked.first() {
            // only a no: a yes must be meant
            if keys == "Escape" {
                self.answer_pc(*id, false, window, cx);
                cx.stop_propagation();
            } else if keys == "Tab" {
                window.focus_next(cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.dialog.is_some() {
            match keys.as_str() {
                "Escape" => self.answer(false, window, cx),
                "Enter" if mine => self.answer(true, window, cx),
                _ => return,
            }
            return cx.stop_propagation();
        }
        if let Some(m) = &mut self.menu {
            let n = m.list.len();
            let next = |from: Option<usize>, by: usize| {
                let mut i = from.map_or(if by == 1 { 0 } else { n - 1 }, |i| (i + by) % n);
                while m.list[i].is_none() {
                    i = (i + by) % n;
                }
                i
            };
            match keys.as_str() {
                "Down" => m.on = Some(next(m.on, 1)),
                "Up" => m.on = Some(next(m.on, n - 1)),
                "Enter" | "Space" => {
                    let run = m.on.and_then(|i| m.list[i].as_ref()).map(|i| i.run.clone());
                    self.menu = None;
                    if let Some(run) = run {
                        run(self, window, cx);
                    }
                }
                "Escape" => self.menu = None,
                _ => {}
            }
            cx.notify();
            return cx.stop_propagation();
        }
        if self.sheet.is_some() {
            return self.sheet_key(&keys, window, cx);
        }
        if self.renaming.is_some() && !mine {
            if keys == "Escape" {
                self.finish_rename(false, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.peek.is_some() && keys == "Escape" {
            self.close_peek(window, cx);
            return cx.stop_propagation();
        }
        let typing = !mine;
        let home = self.pane().path().is_empty();
        if typing {
            let searching = self.pane().search.focus_handle(cx).is_focused(window);
            let n = if home { self.found(cx).1.len() } else { 0 };
            match keys.as_str() {
                "Escape" if searching && home && self.finder.open => self.finder.open = false,
                "Escape" if searching => self.clear_search(window, cx),
                "Escape" => self.focus.focus(window, cx),
                "Down" if searching && home => self.finder.on = if n == 0 { None } else { Some(self.finder.on.map_or(0, |i| (i + 1).min(n - 1))) },
                "Up" if searching && home => self.finder.on = self.finder.on.and_then(|i| i.checked_sub(1)),
                "Down" if searching => {
                    self.focus.focus(window, cx);
                    self.pane_mut().move_to(0, false);
                }
                _ => {
                    // keys without Ctrl or Alt belong to the text box, and so does what edits text
                    let ours = keys::command_of(&self.store.keys, &keys).filter(|c| (keys.starts_with("Ctrl+") || keys.starts_with("Alt+") || is_f(&keys)) && !["copy", "cut", "paste", "undo", "redo", "selectAll", "duplicate", "recycle", "rename", "newFolder", "hidden", "list", "tiles", "columns", "open", "preview"].contains(c));
                    let Some(c) = ours else { return };
                    self.command(c, window, cx);
                }
            }
            cx.notify();
            return cx.stop_propagation();
        }
        let char = e.keystroke.key_char.clone().filter(|k| !e.keystroke.modifiers.control && !e.keystroke.modifiers.alt && !k.trim().is_empty());
        if home && let Some(k) = char {
            // on Home, typing starts a search
            self.pane().search.clone().update(cx, |i, cx| {
                i.focus(window, cx);
                i.set_value(k, window, cx);
            });
            return cx.stop_propagation();
        }
        if let Some(c) = keys::command_of(&self.store.keys, &keys) {
            let list_only = ["open", "preview", "newFolder", "rename", "copy", "cut", "paste", "duplicate", "recycle", "selectAll"];
            if !(home && list_only.contains(&c)) {
                self.command(c, window, cx);
            }
            return cx.stop_propagation();
        }
        if home {
            return;
        }
        let shift = e.keystroke.modifiers.shift;
        let plain = keys.strip_prefix("Shift+").unwrap_or(&keys);
        let rtl = crate::words::rtl();
        let p = self.pane_mut();
        let at = p.focus.map(|f| f.0);
        let tiles = p.tiled();
        if p.in_columns() && matches!(plain, "Left" | "Right") {
            let to = if (plain == "Right") != rtl { p.one().filter(|r| r.dir).map(|r| p.full(&r)) } else { Some(parent(p.path())).filter(|p| !p.is_empty()) };
            if let Some(to) = to {
                self.go(to, window, cx);
            }
            return cx.stop_propagation();
        }
        let page = (if tiles { p.tiles.bounds().size.height / px(TILE.1) } else { p.list.0.borrow().base_handle.bounds().size.height / px(ROW) - 1.0 }).max(1.0) as isize * p.lines.across as isize;
        let here = at.map_or(-1, |a| a as isize);
        match plain {
            "Down" => p.move_to(at.map_or(0, |a| p.lines.beside(a, true)) as isize, shift),
            "Up" => p.move_to(at.map_or(0, |a| p.lines.beside(a, false)) as isize, shift),
            "Right" | "Left" if tiles => p.move_to(here + if (plain == "Right") != rtl { 1 } else { -1 }, shift),
            "PageDown" => p.move_to(here + page, shift),
            "PageUp" => p.move_to(here - page, shift),
            "Home" => p.move_to(0, shift),
            "End" => p.move_to(isize::MAX, shift),
            "Escape" => p.ids.clear(),
            _ => {
                let Some(k) = char else { return };
                let fresh = self.typed.1.elapsed() > Duration::from_millis(900);
                self.typed = (if fresh { k } else { format!("{}{k}", self.typed.0) }, Instant::now());
                // the first letter moves on to the next match, further letters narrow it down
                let text = self.typed.0.clone();
                let p = self.pane_mut();
                let from = (here + isize::from(fresh)).max(0) as usize;
                if let Some((at, id)) = p.session.find_prefix(&text, from) {
                    p.pick(at, id);
                }
            }
        }
        self.follow(window, cx);
        cx.notify();
        cx.stop_propagation();
    }
    /// How many of the marks are of this kind.
    pub fn differ(p: &Pane, how: &str) -> Vec<u32> {
        p.marks.iter().filter(|m| *m.1 == how).map(|m| *m.0).collect()
    }
    /// What stands at the foot of a pane.
    pub fn foot(p: &Pane) -> String {
        let n = count(p.total());
        match (p.shown(), p.searching()) {
            (Some(s), true) if s.loading => tf("Searching… {0} found", &[&n]),
            (Some(s), true) => tf("{0} found", &[&if s.limited { format!("{n}+") } else { n }]),
            (Some(s), false) if !s.loading => tn(s.count, "{0} item", "{0} items"),
            _ => tf("Reading… {0}", &[&n]),
        }
    }
}

fn is_f(keys: &str) -> bool {
    keys.rsplit('+').next().is_some_and(|k| k.len() > 1 && k.starts_with('F') && k[1..].parse::<u8>().is_ok())
}

type Forms = &'static [(&'static str, &'static str)];
/// What a file can be made into: ending and name.
fn forms_for(name: &str) -> Vec<(&'static str, &'static str)> {
    let e = ext(name);
    let all: Forms = match e.as_str() {
        "png" | "jpg" | "jpeg" | "jfif" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "avif" | "ico" | "cr2" | "nef" | "arw" | "dng" => &[("jpg", "JPG picture"), ("png", "PNG picture"), ("tiff", "TIFF picture")],
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "wma" => &[("mp3", "MP3 sound"), ("m4a", "M4A sound"), ("wav", "WAV sound")],
        "mp4" | "mov" | "mkv" | "avi" | "wmv" | "m4v" | "webm" | "3gp" => &[("mp4", "MP4 film"), ("mp3", "MP3, only the sound")],
        _ => &[],
    };
    all.iter().copied().filter(|f| f.0 != e).collect()
}

/// The window as Windows knows it, for its own dialogs.
fn handle(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}
