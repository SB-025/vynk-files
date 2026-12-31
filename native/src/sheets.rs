//! The screens that open over the files: settings, tools, connections. Here is what they do; `sheetviews.rs` draws them.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use vynk_core::disk::{self, Block, KindRow, Space, SpaceView, Twins};
use vynk_core::library::{Settings, Version};
use vynk_core::nearby;
use vynk_core::ops::Ui;
use vynk_core::places;
use vynk_core::remote::{self, Wish};
use vynk_core::renames::{Plan, Rule};
use vynk_core::rules::{self, FolderRule, Step, Then, When};
use vynk_core::session::{Row, Session};

use crate::engine::{self, engine, or_cancelled};
use crate::keys;
use crate::look;
use crate::paths::*;
use crate::shell::*;
use crate::words::{self, items, t, tf, tn};

type Cx<'a> = Context<'a, Shell>;

/// A box to type in.
pub struct Field {
    pub input: Entity<InputState>,
    _watch: Subscription,
}
impl Field {
    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }
}

pub struct Open {
    /// Tells apart what comes back late for a screen that is gone.
    pub number: u32,
    pub kind: Sheet,
    /// What went wrong.
    pub note: String,
    /// What is being waited for; until then it can't be closed.
    pub busy: String,
    pub job: Option<u32>,
    pub scroll: ScrollHandle,
    pub list: UniformListScrollHandle,
}

pub enum Sheet {
    Settings { takes: bool, asking: bool },
    Keys { waiting: Option<&'static str> },
    Versions { row: Option<Row>, session: Arc<Session>, list: Option<Vec<Version>> },
    Rename(Box<Renames>),
    Space(Box<Fills>),
    Twins(Box<Doubles>),
    Rules(Box<Sorting>),
    Nearby(Box<Near>),
    Connect(Box<Wishes>),
}

pub struct Renames {
    pub session: Arc<Session>,
    pub ids: Vec<u32>,
    pub numbered: bool,
    pub find: Field,
    pub replace: Field,
    pub before: Field,
    pub after: Field,
    pub base: Field,
    pub start: Field,
    pub case: String,
    pub plan: Vec<Plan>,
    turn: u32,
}
impl Renames {
    fn rule(&self, cx: &App) -> Rule {
        if self.numbered {
            Rule { base: Some(self.base.text(cx)), start: digits(&self.start.text(cx)).min(999_999), case: self.case.clone(), ..Default::default() }
        } else {
            Rule { base: None, start: 1, find: self.find.text(cx), replace: self.replace.text(cx), before: self.before.text(cx), after: self.after.text(cx), case: self.case.clone() }
        }
    }
}
fn digits(s: &str) -> u32 {
    s.chars().filter(char::is_ascii_digit).take(9).collect::<String>().parse().unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    Folders,
    Types,
    Map,
}
/// What fills a folder or drive.
pub struct Fills {
    pub base: String,
    pub space: Option<Arc<Space>>,
    pub view: Option<SpaceView>,
    pub node: u32,
    pub way: Way,
    pub types: Option<Vec<KindRow>>,
    pub map: Option<Block>,
    pub open: &'static str,
    pub over: String,
}

pub struct Doubles {
    pub path: String,
    pub groups: Option<Arc<Vec<Twins>>>,
    /// Group, and which file of it; none is its heading.
    pub lines: Vec<(usize, Option<usize>)>,
    pub picked: HashSet<u32>,
    pub busy: bool,
}

pub struct Sorting {
    pub folder: String,
    pub rules: Vec<FolderRule>,
    pub plan: Option<Vec<Step>>,
    pub edited: Option<Edited>,
}
pub struct Condition {
    pub what: &'static str,
    pub kind: String,
    pub value: Field,
}
pub struct Edited {
    pub at: Option<usize>,
    pub name: Field,
    pub folder: Field,
    pub when: Vec<Condition>,
    pub then: &'static str,
    pub sub: String,
    pub to: Field,
    pub new_name: Field,
    pub auto: bool,
}

pub struct Near {
    /// What is to be sent, if that is why this was opened.
    pub parcel: Option<(Arc<Session>, Vec<u32>, String)>,
    pub state: Option<nearby::State>,
    pub address: Field,
    pub name: Field,
}

pub struct Wishes {
    pub kind: String,
    pub name: Field,
    pub host: Field,
    pub port: Field,
    pub user: Field,
    pub password: Field,
    pub key: Field,
    pub client: Field,
    pub secret: Field,
    pub tls: bool,
    pub ready: bool,
    keys: String,
    /// An SFTP server's identity, which the user is asked to accept.
    pub identity: String,
}
impl Wishes {
    pub fn server(&self) -> bool {
        self.kind == "sftp" || self.kind == "ftp"
    }
}
pub const CONNECTIONS: [(&str, &str); 5] = [("sftp", "SFTP server"), ("ftp", "FTP server"), ("drive", "Google Drive"), ("onedrive", "OneDrive"), ("dropbox", "Dropbox")];
pub fn connection_name(kind: &str) -> String {
    t(CONNECTIONS.iter().find(|c| c.0 == kind).map_or("", |c| c.1))
}

fn nothing(_: &mut Shell, _: &mut Window, _: &mut Cx) {}

impl Shell {
    #[allow(clippy::too_many_arguments)]
    fn field(&self, text: &str, hint: String, secret: bool, changed: fn(&mut Shell, &mut Window, &mut Cx), enter: fn(&mut Shell, &mut Window, &mut Cx), window: &mut Window, cx: &mut Cx) -> Field {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).masked(secret));
        if !text.is_empty() {
            input.update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
        }
        let watch = cx.subscribe_in(&input, window, move |s, _, e: &InputEvent, w, cx| {
            match e {
                InputEvent::Change => changed(s, w, cx),
                InputEvent::PressEnter { .. } => enter(s, w, cx),
                _ => return,
            }
            cx.notify();
        });
        Field { input, _watch: watch }
    }
    /// Opens a screen in place of the one that may be there. Returns its number.
    fn show(&mut self, kind: Sheet, window: &mut Window, cx: &mut Cx) -> u32 {
        self.close_sheet(window, cx);
        let number = engine::number();
        self.sheet = Some(Open { number, kind, note: String::new(), busy: String::new(), job: None, scroll: ScrollHandle::new(), list: UniformListScrollHandle::new() });
        cx.notify();
        number
    }
    pub fn close_sheet(&mut self, window: &mut Window, cx: &mut Cx) {
        if let Some(job) = self.sheet.take().and_then(|o| o.job) {
            engine().cancel(job);
        }
        self.menu = None;
        self.focus.focus(window, cx);
        cx.notify();
    }
    /// The screen of this number, when it is still there.
    fn sheet_of(&mut self, number: u32) -> Option<&mut Open> {
        self.sheet.as_mut().filter(|o| o.number == number)
    }
    fn note(&mut self, number: u32, e: String) {
        if let Some(o) = self.sheet_of(number) {
            o.note = words::told(&e);
        }
    }
    /// A folder chosen in Windows' own dialog.
    pub fn pick_folder(&mut self, then: impl FnOnce(&mut Shell, PathBuf, &mut Window, &mut Cx) + 'static, window: &Window, cx: &mut Cx) {
        let owner = self.window;
        self.run(window, cx, move || vynk_core::shell::pick_folder(owner).map_err(|e| e.to_string()), move |s, r, w, cx| match r {
            Ok(Some(p)) => then(s, p, w, cx),
            Ok(None) => {}
            Err(e) => s.say(e, false, cx),
        });
    }
    pub fn sheet_key(&mut self, keys: &str, window: &mut Window, cx: &mut Cx) {
        let Some(o) = &mut self.sheet else { return };
        if let Sheet::Keys { waiting } = &mut o.kind
            && let Some(c) = *waiting
        {
            cx.stop_propagation();
            cx.notify();
            if keys == "Escape" {
                return *waiting = None;
            }
            if let Some(why) = keys::unfit(keys) {
                return o.note = why;
            }
            *waiting = None;
            let before = keys::choose(&mut self.store.keys, c, keys);
            o.note = before.map_or(String::new(), |b| tf("{0} was “{1}” until now.", &[keys, &keys::name_of(b)]));
            return self.store.save();
        }
        match keys {
            "Tab" => window.focus_next(cx),
            "Shift+Tab" => window.focus_prev(cx),
            "Escape" if !o.busy.is_empty() => {}
            "Escape" => match &mut o.kind {
                Sheet::Rules(r) if r.edited.is_some() => {
                    r.edited = None;
                    o.note.clear();
                    self.focus.focus(window, cx);
                }
                _ => self.close_sheet(window, cx),
            },
            _ => return,
        }
        cx.notify();
        cx.stop_propagation();
    }

    // -------------------------------------------------------------- settings
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Cx) {
        let n = self.show(Sheet::Settings { takes: false, asking: false }, window, cx);
        self.look_at_library(window, cx);
        self.run(window, cx, || engine::takes_over(None), move |s, r, _, _| s.took(n, r));
    }
    fn took(&mut self, n: u32, r: engine::Res<bool>) {
        match r {
            Ok(on) => if let Some(Open { kind: Sheet::Settings { takes, .. }, .. }) = self.sheet_of(n) { *takes = on },
            Err(e) => self.note(n, e),
        }
    }
    pub fn take_over(&mut self, on: bool, window: &Window, cx: &mut Cx) {
        let Some(n) = self.sheet.as_ref().map(|o| o.number) else { return };
        self.note(n, String::new());
        self.run(window, cx, move || engine::takes_over(Some(on)), move |s, r, _, _| s.took(n, r));
    }
    /// How smart search and file history are doing.
    pub fn look_at_library(&mut self, window: &Window, cx: &mut Cx) {
        let at = self.wished;
        self.run(window, cx, || engine().library.clone().map(|l| l.info()), move |s, r, w, cx| if s.wished == at { s.learned(r, w, cx) });
    }
    fn learned(&mut self, r: engine::Res<vynk_core::library::Info>, window: &mut Window, cx: &mut Cx) {
        let Ok(new) = r else { return };
        let was = self.info.as_ref().is_some_and(|i| i.settings.smart && !i.doing.is_empty());
        let over = was && new.doing.is_empty();
        self.info = Some(new);
        // a search that ran meanwhile has missed some
        if over && self.pane().searching() {
            self.refresh(window, cx);
        }
    }
    pub fn set_library(&mut self, new: Settings, window: &Window, cx: &mut Cx) {
        if let Some(i) = &mut self.info {
            i.settings = new;
        }
        self.wished += 1;
        let at = self.wished;
        self.run(window, cx, move || engine().library.clone().and_then(|l| l.set(new).map(|()| l.info())), move |s, r, w, cx| match r {
            Err(e) => s.say(e, false, cx),
            r if s.wished == at => s.learned(r, w, cx),
            _ => {}
        });
    }
    pub fn forget_versions(&mut self, window: &Window, cx: &mut Cx) {
        if let Some(Open { kind: Sheet::Settings { asking, .. }, .. }) = &mut self.sheet {
            *asking = false;
        }
        self.run(window, cx, || engine().library.clone().and_then(|l| l.forget_versions().map(|()| l.info())), |s, r, w, cx| match r {
            Err(e) => s.say(e, false, cx),
            r => s.learned(r, w, cx),
        });
    }
    pub fn set_theme(&mut self, theme: &str, window: &Window, cx: &mut Cx) {
        self.store.theme = theme.into();
        self.store.save();
        self.wear(window, cx);
    }
    /// Puts the chosen colours on.
    pub fn wear(&self, window: &Window, cx: &mut App) {
        let light = match self.store.theme.as_str() {
            "light" => true,
            "system" => matches!(cx.window_appearance(), WindowAppearance::Light | WindowAppearance::VibrantLight),
            _ => false,
        };
        look::MOVES.store(!self.store.still, Ordering::Relaxed);
        look::set_light(light, cx);
        look::title_bar(self.window);
        let _ = window;
    }
    pub fn set_language(&mut self, l: &str, window: &mut Window, cx: &mut Cx) {
        self.store.language = l.into();
        self.store.save();
        words::start(l);
        self.reworded(window, cx);
        cx.refresh_windows();
    }

    // -------------------------------------------------------------- shortcuts
    pub fn open_keys(&mut self, window: &mut Window, cx: &mut Cx) {
        self.show(Sheet::Keys { waiting: None }, window, cx);
    }

    // -------------------------------------------------------------- versions
    pub fn open_versions(&mut self, row: Option<Row>, window: &mut Window, cx: &mut Cx) {
        let session = self.pane().session.clone();
        let (s, id) = (session.clone(), row.as_ref().map(|r| r.id));
        let n = self.show(Sheet::Versions { row, session, list: None }, window, cx);
        self.look_at_library(window, cx);
        self.run(window, cx, move || engine().versions(&s, id), move |s, r, _, _| match r {
            Ok(v) => if let Some(Open { kind: Sheet::Versions { list, .. }, .. }) = s.sheet_of(n) { *list = Some(v) },
            Err(e) => s.note(n, e),
        });
    }
    pub fn bring_back(&mut self, id: i64, window: &mut Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Versions { row, session, .. }, .. }) = &self.sheet else { return };
        let (s, whole) = (session.clone(), row.is_none());
        let pane = self.pane().id;
        self.close_sheet(window, cx);
        self.run(window, cx, move || engine().bring_back(&s, id), move |s, r, _, cx| match r {
            Ok(name) => {
                s.say(tf(if whole { "Brought back \"{0}\"." } else { "Saved as \"{0}\". Your current file is unchanged." }, &[&name]), false, cx);
                if let Some(p) = s.find(pane) {
                    p.pending = Some(Pending { name, rename: false });
                }
            }
            Err(e) => s.say(e, false, cx),
        });
    }

    // -------------------------------------------------------------- many new names
    pub fn rename_many(&mut self, window: &mut Window, cx: &mut Cx) {
        let (session, ids) = (self.pane().session.clone(), self.pane().chosen());
        let mut f = |text: &str, hint: String| self.field(text, hint, false, Self::plan_names, Self::rename_all, window, cx);
        let r = Renames {
            session, ids, numbered: false, find: f("", String::new()), replace: f("", String::new()), before: f("", String::new()), after: f("", String::new()), base: f("", t("Holiday")), start: f("1", String::new()), case: String::new(), plan: Vec::new(), turn: 0,
        };
        let first = r.find.input.clone();
        self.show(Sheet::Rename(Box::new(r)), window, cx);
        first.update(cx, |i, cx| i.focus(window, cx));
        self.plan_names(window, cx);
    }
    pub fn plan_names(&mut self, window: &mut Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Rename(r), number, .. }) = &mut self.sheet else { return };
        r.turn += 1;
        let (n, turn, s, ids, rule) = (*number, r.turn, r.session.clone(), r.ids.clone(), r.rule(cx));
        self.run(window, cx, move || engine().plan_names(&s, &ids, &rule), move |s, r, _, _| match r {
            Ok(plan) => if let Some(Open { kind: Sheet::Rename(r), .. }) = s.sheet_of(n)
                && r.turn == turn
            {
                r.plan = plan;
            },
            Err(e) => s.note(n, e),
        });
    }
    pub fn rename_all(&mut self, window: &mut Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Rename(r), .. }) = &self.sheet else { return };
        if r.plan.iter().any(|p| p.problem.is_some()) || r.plan.iter().all(|p| p.new == p.old) {
            return;
        }
        let (s, ids, rule, ui) = (r.session.clone(), r.ids.clone(), r.rule(cx), Ui::Window(self.window));
        self.close_sheet(window, cx);
        self.run(window, cx, move || engine().rename_all(&s, ids, &rule, ui), |s, r, _, cx| s.report(r, &t("Renamed #."), cx));
    }

    // -------------------------------------------------------------- what takes up space
    pub fn open_space(&mut self, path: String, window: &mut Window, cx: &mut Cx) {
        let base = if path.is_empty() { self.home.drives.first().map(|d| d.path.to_string_lossy().into_owned()).unwrap_or_default() } else { path };
        self.show(Sheet::Space(Box::new(Fills { base, space: None, view: None, node: 0, way: Way::Folders, types: None, map: None, open: "", over: String::new() })), window, cx);
        self.read_space(window, cx);
    }
    pub fn read_space(&mut self, window: &Window, cx: &mut Cx) {
        let job = engine::number();
        let Some(Open { kind: Sheet::Space(f), number, job: old, .. }) = &mut self.sheet else { return };
        if let Some(old) = old.replace(job) {
            engine().cancel(old);
        }
        (f.space, f.view, f.types, f.map, f.node) = (None, None, None, None, 0);
        let (n, base) = (*number, f.base.clone());
        self.run(window, cx, move || {
            let base = vynk_core::paths::parse(&base).ok_or("This folder can't be read.")?;
            Ok(engine().job(job, |step| Space::read(&base, &|n| step(n, 0))))
        }, move |s, r: engine::Res<Option<Space>>, w, cx| match r {
            Ok(Some(space)) => {
                if let Some(Open { kind: Sheet::Space(f), .. }) = s.sheet_of(n).filter(|o| o.job == Some(job)) {
                    f.space = Some(Arc::new(space));
                    s.space_at(0, w, cx);
                }
            }
            Ok(None) => {}
            Err(e) => s.note(n, e),
        });
    }
    /// Shows a folder that was read.
    pub fn space_at(&mut self, node: u32, window: &Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Space(f), scroll, .. }) = &mut self.sheet else { return };
        let Some(view) = f.space.as_ref().and_then(|s| s.view(node)) else { return };
        scroll.set_offset(point(px(0.), px(0.)));
        (f.view, f.node, f.types, f.map, f.open) = (Some(view), node, None, None, "");
        f.over.clear();
        self.space_way(window, cx);
    }
    /// Works out what the chosen way of looking needs.
    pub fn space_way(&mut self, window: &Window, cx: &mut Cx) {
        cx.notify();
        let Some(Open { kind: Sheet::Space(f), number, .. }) = &mut self.sheet else { return };
        let (Some(s), node, n) = (f.space.clone(), f.node, *number) else { return };
        match f.way {
            Way::Types if f.types.is_none() => self.run(window, cx, move || s.types(node), move |s, v, _, _| if let Some(Open { kind: Sheet::Space(f), .. }) = s.sheet_of(n)
                && f.node == node
            {
                f.types = v;
            }),
            Way::Map if f.map.is_none() => self.run(window, cx, move || s.map(node), move |s, v, _, _| if let Some(Open { kind: Sheet::Space(f), .. }) = s.sheet_of(n)
                && f.node == node
            {
                f.map = v;
            }),
            _ => {}
        }
    }
    /// Closes the screen and shows a folder, with a file in it chosen.
    pub fn leave_to(&mut self, folder: &str, name: &str, window: &mut Window, cx: &mut Cx) {
        self.close_sheet(window, cx);
        if name.is_empty() { self.go(folder, window, cx) } else { self.go_to(folder, name, window, cx) }
    }

    // -------------------------------------------------------------- files that are there twice
    pub fn open_twins(&mut self, path: String, window: &mut Window, cx: &mut Cx) {
        let n = self.show(Sheet::Twins(Box::new(Doubles { path: path.clone(), groups: None, lines: Vec::new(), picked: HashSet::new(), busy: false })), window, cx);
        let job = engine::number();
        if let Some(o) = &mut self.sheet {
            o.job = Some(job);
        }
        self.run(window, cx, move || {
            let roots = if path.is_empty() { places::places().into_iter().map(|p| p.path).collect() } else { vec![vynk_core::paths::parse(&path).ok_or("This folder can't be read.")?] };
            Ok(engine().job(job, |step| disk::twins(&roots, &|n| step(n, 0))))
        }, move |s, r: engine::Res<Option<Vec<Twins>>>, _, _| match r {
            Ok(Some(g)) => if let Some(Open { kind: Sheet::Twins(d), .. }) = s.sheet_of(n) { d.set(g) },
            Ok(None) => {}
            Err(e) => s.note(n, e),
        });
    }
    pub fn tick_twin(&mut self, group: usize, id: u32, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Twins(d), .. }) = &mut self.sheet else { return };
        if !d.picked.remove(&id) {
            d.picked.insert(id);
        }
        if d.groups.as_ref().is_some_and(|g| g[group].files.iter().all(|f| d.picked.contains(&f.id))) {
            d.picked.remove(&id);
            self.say(t("One copy of each file has to stay."), false, cx);
        }
        cx.notify();
    }
    pub fn recycle_twins(&mut self, window: &Window, cx: &mut Cx) {
        let ui = Ui::Window(self.window);
        let Some(Open { kind: Sheet::Twins(d), number, .. }) = &mut self.sheet else { return };
        let (Some(groups), n, ids) = (d.groups.clone(), *number, d.picked.iter().copied().collect::<Vec<_>>()) else { return };
        if ids.is_empty() || std::mem::replace(&mut d.busy, true) {
            return;
        }
        self.run(window, cx, move || engine().recycle_twins(&groups, &ids, ui), move |s, r, _, cx| {
            let done = r.as_ref().is_ok_and(|r| r.done);
            if let Some(Open { kind: Sheet::Twins(d), .. }) = s.sheet_of(n) {
                d.busy = false;
                if done && let Some(g) = d.groups.take() {
                    let left = g.iter().map(|g| Twins { size: g.size, files: g.files.iter().filter(|f| !d.picked.contains(&f.id)).cloned().collect() }).filter(|g| g.files.len() > 1).collect();
                    d.picked.clear();
                    d.set(left);
                }
            }
            match r {
                Ok(r) if r.done => s.say(tn(r.undoable, "Moved {0} copy to the Recycle Bin.", "Moved {0} copies to the Recycle Bin."), true, cx),
                Ok(_) => {}
                Err(e) => s.say(e, false, cx),
            }
        });
    }

    // -------------------------------------------------------------- folder rules
    pub fn open_rules(&mut self, path: String, window: &mut Window, cx: &mut Cx) {
        let usable = !path.is_empty() && parse_search(&path).is_none() && !is_place(&path) && path != BIN;
        let folder = if usable { path } else { self.home.places.iter().find(|p| p.kind == "downloads").map(|p| p.path.to_string_lossy().into_owned()).unwrap_or_default() };
        let rules = engine().rules.all();
        self.show(Sheet::Rules(Box::new(Sorting { folder, rules, plan: None, edited: None })), window, cx);
    }
    /// Shown at once, and taken back when it can't be saved.
    pub fn save_rules(&mut self, new: Vec<FolderRule>, window: &Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Rules(r), number, note, .. }) = &mut self.sheet else { return };
        note.clear();
        let (n, before) = (*number, std::mem::replace(&mut r.rules, new.clone()));
        self.run(window, cx, move || engine().rules.set(new), move |s, r, w, cx| {
            let Some(Open { kind: Sheet::Rules(sorting), note, .. }) = s.sheet_of(n) else { return };
            match r {
                Ok(()) => {
                    sorting.plan = None;
                    if sorting.edited.take().is_some() {
                        s.focus.focus(w, cx);
                    }
                }
                Err(e) => {
                    sorting.rules = before;
                    *note = words::told(&e);
                }
            }
        });
    }
    pub fn plan_rules(&mut self, window: &Window, cx: &mut Cx) {
        let Some(n) = self.sheet.as_ref().map(|o| o.number) else { return };
        self.run(window, cx, || rules::plan(&engine().rules.all().into_iter().enumerate().collect::<Vec<_>>(), &|_, _| false), move |s, plan, _, _| {
            if let Some(Open { kind: Sheet::Rules(r), .. }) = s.sheet_of(n) {
                r.plan = Some(plan);
            }
        });
    }
    /// Does exactly what was shown.
    pub fn apply_rules(&mut self, window: &Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Rules(r), .. }) = &mut self.sheet else { return };
        let Some(steps) = r.plan.take() else { return };
        let ui = Ui::Window(self.window);
        self.operate(t("Sorting files"), t("Sorted #."), window, cx, move |step| engine().run_rules(steps, ui, step));
    }
    pub fn edit_rule(&mut self, at: Option<usize>, window: &mut Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Rules(r), .. }) = &self.sheet else { return };
        let rule = at.and_then(|i| r.rules.get(i).cloned()).unwrap_or_else(|| FolderRule { name: String::new(), folder: r.folder.clone().into(), auto: false, when: vec![When::Ending(String::new())], then: Then::Move { to: PathBuf::new(), sub: String::new() } });
        let mut f = |text: &str, hint: String| self.field(text, hint, false, nothing, Self::save_rule, window, cx);
        let (then, sub, to, new) = match &rule.then {
            Then::Move { to, sub } => ("move", sub.clone(), to.to_string_lossy().into_owned(), "{date} {name}".to_string()),
            Then::Rename { name } => ("rename", String::new(), String::new(), name.clone()),
            Then::Recycle => ("recycle", String::new(), String::new(), "{date} {name}".to_string()),
        };
        let (name, folder, to, new_name) = (f(&rule.name, t("Bills")), f(&rule.folder.to_string_lossy(), String::new()), f(&to, String::new()), f(&new, String::new()));
        let when = rule.when.iter().map(|w| self.condition(w, window, cx)).collect();
        name.input.update(cx, |i, cx| i.focus(window, cx));
        let Some(Open { kind: Sheet::Rules(r), note, scroll, .. }) = &mut self.sheet else { return };
        note.clear();
        scroll.set_offset(point(px(0.), px(0.)));
        r.edited = Some(Edited { at, name, folder, when, then, sub, to, new_name, auto: rule.auto });
        cx.notify();
    }
    fn condition(&self, w: &When, window: &mut Window, cx: &mut Cx) -> Condition {
        let n = |v: &f64| v.to_string();
        let (what, text, kind) = match w {
            When::Any => ("any", String::new(), ""),
            When::Name(s) => ("name", s.clone(), ""),
            When::Ending(s) => ("ending", s.clone(), ""),
            When::Kind(k) => ("kind", String::new(), k.as_str()),
            When::Larger(v) => ("larger", n(v), ""),
            When::Smaller(v) => ("smaller", n(v), ""),
            When::Older(v) => ("older", n(v), ""),
            When::Newer(v) => ("newer", n(v), ""),
        };
        let hint = if what == "ending" { t("pdf, docx") } else { String::new() };
        Condition { what, kind: if kind.is_empty() { "document".into() } else { kind.into() }, value: self.field(&text, hint, false, nothing, Self::save_rule, window, cx) }
    }
    /// Another condition in place of one, or one more.
    pub fn set_condition(&mut self, at: Option<usize>, what: &str, window: &mut Window, cx: &mut Cx) {
        let new = self.condition(&first_of(what), window, cx);
        let Some(Open { kind: Sheet::Rules(r), .. }) = &mut self.sheet else { return };
        let Some(e) = &mut r.edited else { return };
        match at {
            Some(i) => e.when[i] = new,
            None => e.when.push(new),
        }
        cx.notify();
    }
    pub fn save_rule(&mut self, window: &mut Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Rules(r), .. }) = &self.sheet else { return };
        let Some(e) = &r.edited else { return };
        let when = e.when.iter().map(|w| {
            let text = w.value.text(cx);
            let n = text.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0).max(0.0);
            match w.what {
                "name" => When::Name(text),
                "ending" => When::Ending(text),
                "kind" => When::Kind(w.kind.clone()),
                "larger" => When::Larger(n),
                "smaller" => When::Smaller(n),
                "older" => When::Older(n),
                "newer" => When::Newer(n),
                _ => When::Any,
            }
        }).collect();
        let then = match e.then {
            "move" => Then::Move { to: e.to.text(cx).into(), sub: e.sub.clone() },
            "rename" => Then::Rename { name: e.new_name.text(cx) },
            _ => Then::Recycle,
        };
        let rule = FolderRule { name: e.name.text(cx), folder: e.folder.text(cx).into(), auto: e.auto, when, then };
        let mut all = r.rules.clone();
        match e.at {
            Some(i) => all[i] = rule,
            None => all.push(rule),
        }
        self.save_rules(all, window, cx);
    }

    // -------------------------------------------------------------- other PCs
    pub fn open_nearby(&mut self, send: bool, window: &mut Window, cx: &mut Cx) {
        let p = self.pane();
        let ids = p.chosen();
        let parcel = if send && !ids.is_empty() { Some((p.session.clone(), ids.clone(), if ids.len() == 1 { p.one().map(|r| r.name).unwrap_or_default() } else { items(ids.len()) })) } else { None };
        let address = self.field("", "192.168.1.20".into(), false, nothing, Self::pair_typed, window, cx);
        let name = self.field("", String::new(), false, nothing, Self::name_this_pc, window, cx);
        let n = self.show(Sheet::Nearby(Box::new(Near { parcel, state: None, address, name })), window, cx);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let on = this.update_in(cx, |s, w, cx| {
                    let there = s.sheet_of(n).is_some();
                    if there {
                        s.look_nearby(n, w, cx);
                    }
                    there
                });
                if !on.unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(1500)).await;
            }
        })
        .detach();
    }
    fn look_nearby(&mut self, n: u32, window: &Window, cx: &mut Cx) {
        self.run(window, cx, || engine().nearby.state(), move |s, new, w, cx| {
            let Some(Open { kind: Sheet::Nearby(near), .. }) = s.sheet_of(n) else { return };
            if near.state.is_none() {
                near.name.input.clone().update(cx, |i, cx| i.set_value(new.name.clone(), w, cx));
            }
            near.state = Some(new);
        });
    }
    /// Does something with the other PCs, and says what went wrong.
    fn attempt(&mut self, f: impl FnOnce() -> engine::Res<()> + Send + 'static, window: &Window, cx: &mut Cx) {
        let Some(Open { number, note, busy, .. }) = &mut self.sheet else { return };
        note.clear();
        *busy = " ".into();
        let n = *number;
        self.run(window, cx, f, move |s, r, w, cx| {
            if let Some(o) = s.sheet_of(n) {
                o.busy.clear();
            }
            if let Err(e) = r {
                s.note(n, e);
            }
            s.look_nearby(n, w, cx);
        });
    }
    pub fn set_nearby(&mut self, change: impl FnOnce(&mut nearby::State), window: &Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Nearby(near), .. }) = &self.sheet else { return };
        let Some(mut s) = near.state.clone() else { return };
        change(&mut s);
        self.attempt(move || engine().nearby.set(s.on, &s.name, &s.folder).map_err(|e| e.to_string()), window, cx);
    }
    pub fn name_this_pc(&mut self, window: &mut Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Nearby(near), .. }) = &self.sheet else { return };
        let name = near.name.text(cx);
        self.set_nearby(|s| s.name = name, window, cx);
    }
    pub fn forget_pc(&mut self, id: String, window: &Window, cx: &mut Cx) {
        self.attempt(move || engine().nearby.forget(&id).map_err(|e| e.to_string()), window, cx);
    }
    pub fn pair_typed(&mut self, window: &mut Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Nearby(near), .. }) = &self.sheet else { return };
        let to = near.address.text(cx).trim().to_string();
        if !to.is_empty() {
            self.pair(to, window, cx);
        }
    }
    pub fn pair(&mut self, to: String, window: &Window, cx: &mut Cx) {
        let Some(Open { number, note, busy, .. }) = &mut self.sheet else { return };
        if !busy.is_empty() {
            return;
        }
        note.clear();
        *busy = " ".into();
        let n = *number;
        self.work(t("Pairing"), window, cx, move |step| or_cancelled(engine().nearby.pair(&to, &mut || step(0, 0))).map(|r| r == Some(true)), move |s, r, w, cx| {
            if let Some(o) = s.sheet_of(n) {
                o.busy.clear();
                if let (Ok(true), Sheet::Nearby(near)) = (&r, &o.kind) {
                    near.address.input.clone().update(cx, |i, cx| i.set_value("", w, cx));
                }
            }
            match r {
                Ok(true) => s.say(t("The PCs are paired."), false, cx),
                Ok(false) => {}
                Err(e) => s.note(n, e),
            }
            s.look_nearby(n, w, cx);
        });
    }
    pub fn send_near(&mut self, id: String, to: String, window: &mut Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Nearby(near), .. }) = &mut self.sheet else { return };
        let Some((s, ids, name)) = near.parcel.take() else { return };
        self.close_sheet(window, cx);
        self.work(tf("Sending {0} to {1}", &[&name, &to]), window, cx, move |step| engine().send_near(engine::to_read(&s, &ids)?, &id, step), move |s, r, _, cx| match r {
            Ok(true) => s.say(tf("{0} has it.", &[&to]), false, cx),
            Ok(false) => s.say(t("Stopped. Nothing was sent."), false, cx),
            Err(e) => s.say(e, false, cx),
        });
    }

    // -------------------------------------------------------------- connections
    pub fn open_connect(&mut self, window: &mut Window, cx: &mut Cx) {
        let mut f = |text: &str, hint: String, secret: bool| self.field(text, hint, secret, Self::wish_changed, Self::connect, window, cx);
        let w = Wishes {
            kind: "sftp".into(), name: f("", t("My server"), false), host: f("", "files.example.com".into(), false), port: f("22", String::new(), false), user: f("", String::new(), false), password: f("", String::new(), true), key: f("", "C:\\Users\\me\\.ssh\\id_ed25519".into(), false),
            client: f("", String::new(), false), secret: f("", String::new(), true), tls: true, ready: true, keys: String::new(), identity: String::new(),
        };
        let first = w.host.input.clone();
        let n = self.show(Sheet::Connect(Box::new(w)), window, cx);
        first.update(cx, |i, cx| i.focus(window, cx));
        self.run(window, cx, remote::ready, move |s, on, _, _| if let Some(Open { kind: Sheet::Connect(w), .. }) = s.sheet_of(n) { w.ready = on });
    }
    /// What was accepted before counts no longer.
    pub fn wish_changed(&mut self, _: &mut Window, cx: &mut Cx) {
        if let Some(Open { kind: Sheet::Connect(w), .. }) = &mut self.sheet {
            w.keys.clear();
            w.identity.clear();
            cx.notify();
        }
    }
    pub fn wish_kind(&mut self, kind: &str, window: &mut Window, cx: &mut Cx) {
        if let Some(Open { kind: Sheet::Connect(w), .. }) = &mut self.sheet {
            w.kind = kind.into();
            w.port.input.clone().update(cx, |i, cx| i.set_value(if kind == "ftp" { "21" } else { "22" }, window, cx));
        }
        self.wish_changed(window, cx);
    }
    /// One step nearer to the connection: the helper, the server's identity, and then the connection itself.
    pub fn connect(&mut self, window: &mut Window, cx: &mut Cx) {
        let Some(Open { kind: Sheet::Connect(w), number, note, busy, .. }) = &mut self.sheet else { return };
        let text = |f: &Field| f.text(cx).trim().to_string();
        if !busy.is_empty() || (w.server() && text(&w.host).is_empty()) {
            return;
        }
        note.clear();
        let n = *number;
        let failed = move |s: &mut Shell, e: Option<String>| {
            if let Some(o) = s.sheet_of(n) {
                o.busy.clear();
                o.note = e.map(|e| words::told(&e)).unwrap_or_default();
            }
        };
        if !w.ready {
            *busy = t("Downloading the helper…");
            return self.work(t("Downloading the helper for connections"), window, cx, |step| or_cancelled(remote::install(&mut |a, b| step(a, b))), move |s, r, win, cx| {
                failed(s, r.as_ref().err().cloned());
                if let (Ok(Some(())), Some(Open { kind: Sheet::Connect(w), .. })) = (r, s.sheet_of(n)) {
                    w.ready = true;
                    s.connect(win, cx);
                }
            });
        }
        let (host, port) = (text(&w.host), text(&w.port));
        if w.kind == "sftp" && w.keys.is_empty() {
            *busy = t("Looking for the server…");
            return self.run(window, cx, move || remote::probe(&host, &port).map_err(|e| e.to_string()), move |s, r, _, _| {
                failed(s, r.as_ref().err().cloned());
                if let (Ok((keys, short)), Some(Open { kind: Sheet::Connect(w), .. })) = (r, s.sheet_of(n)) {
                    (w.keys, w.identity) = (keys, short);
                }
            });
        }
        *busy = t(if w.server() { "Connecting…" } else { "Sign in in your browser, then come back here…" });
        let name = [text(&w.name), if w.server() { host.clone() } else { connection_name(&w.kind) }].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
        let wish = Wish { name: name.clone(), kind: w.kind.clone(), host, port, user: text(&w.user), password: w.password.text(cx), key: text(&w.key), tls: w.tls, keys: w.keys.clone(), client: text(&w.client), secret: text(&w.secret) };
        self.work(tf("Connecting to {0}", &[&name]), window, cx, move |step| or_cancelled(remote::add(&wish, &mut |a, b| step(a, b))), move |s, r, w, cx| {
            failed(s, r.as_ref().err().cloned());
            if let Ok(Some(name)) = r {
                if s.sheet_of(n).is_some() {
                    s.close_sheet(w, cx);
                }
                s.load_home(w, cx);
                s.go(Path::new(remote::ROOT).join(name).to_string_lossy().into_owned(), w, cx);
            }
        });
    }
    pub fn disconnect(&mut self, name: String, path: String, cx: &mut Cx) {
        self.ask(tf("Remove {0}?", &[&name]), t("VynK Files forgets this connection and its password. Nothing on the server or in the account is deleted."), t("Remove"), act(move |s, w, cx| {
            // nothing may be open there any more
            let inside: Vec<(usize, usize)> = s.tabs.iter().enumerate().flat_map(|(i, t)| t.panes.iter().enumerate().map(move |(k, p)| (i, k, p))).filter(|(_, _, p)| Path::new(p.path()).starts_with(&path)).map(|x| (x.0, x.1)).collect();
            let front = (s.active, s.tab().focus);
            for (i, k) in inside {
                s.active = i;
                s.tabs[i].focus = k;
                s.go("", w, cx);
            }
            s.active = front.0;
            s.tabs[front.0].focus = front.1;
            s.settle(w, cx);
            let name = name.clone();
            s.run(w, cx, move || remote::remove(&name).map_err(|e| e.to_string()), |s, r, w, cx| {
                if let Err(e) = r {
                    s.say(e, false, cx);
                }
                s.load_home(w, cx);
            });
        }), cx);
    }
}

impl Doubles {
    fn set(&mut self, groups: Vec<Twins>) {
        self.lines = groups.iter().enumerate().flat_map(|(i, g)| std::iter::once((i, None)).chain((0..g.files.len()).map(move |f| (i, Some(f))))).collect();
        self.groups = Some(Arc::new(groups));
    }
}

/// A new condition of a sort.
fn first_of(what: &str) -> When {
    match what {
        "name" => When::Name(String::new()),
        "ending" => When::Ending(String::new()),
        "kind" => When::Kind("document".into()),
        "larger" => When::Larger(100.0),
        "smaller" => When::Smaller(100.0),
        "older" => When::Older(30.0),
        "newer" => When::Newer(30.0),
        _ => When::Any,
    }
}
