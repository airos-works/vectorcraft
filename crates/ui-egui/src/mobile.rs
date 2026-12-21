//! The touch layout (air/OS Mobile, a phone or a tablet): what the window shows instead of the
//! menu bar, the control bar, the Tools panel, the dock and the status bar while the host says the
//! app is in its mobile view ([`Mobile::set_view`]). The documents, the selection, the tools and
//! the panels' own code are the desktop's; only the frame around them changes, and the desktop
//! layout comes back as it was when the host leaves the mobile view.
//!
//! - A metal top bar (Mobile Kit's look, [`metal`]): Documents, the document's name, Undo, Redo
//!   and ⋯, which asks the host for an action sheet with the File and View commands.
//! - Tablet (a window at least 18 touch targets wide): the tools in a rail on the left, and
//!   Layers, Properties, Appearance and Color in a column on the right, toggled from the top bar.
//! - Phone: the tool groups and the panels in a bottom bar; each opens a bottom sheet over the
//!   lower part of the window, the canvas staying in view above it.
//! - The document browser: open documents, new documents from presets, Open (the system file
//!   panel) and the recent files, as touch-sized cards and rows.
//!
//! A finger dragged on the canvas pans it (air/OS Mobile turns finger drags into touch scrolling);
//! a finger held still first draws or drags with the tool. Pinch zooms where the platform sends
//! multi-touch; the zoom buttons over the canvas work everywhere.

pub mod metal;

use egui::{Align2, Color32, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

use crate::VectorcraftApp;
use metal::{Face, Metrics, Segment, Shape2, Skin, glyph};

/// A page of the inspector (the tablet's side column, the phone's sheet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Layers,
    Properties,
    Appearance,
    Color,
}

impl Page {
    const ALL: [Page; 4] = [Page::Layers, Page::Properties, Page::Appearance, Page::Color];

    fn label(self) -> &'static str {
        match self {
            Page::Layers => "Layers",
            Page::Properties => "Properties",
            Page::Appearance => "Appearance",
            Page::Color => "Color",
        }
    }
}

/// The phone's bottom sheet: an inspector page or a tool group (index into
/// [`crate::toolbar::BASIC`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sheet {
    Page(Page),
    Tools(usize),
}

/// An action sheet the host shows natively (Mobile Kit's `ActionSheet`), answered with
/// [`VectorcraftApp::mobile_answer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetRequest {
    pub id: u32,
    pub title: String,
    pub items: Vec<String>,
    /// The item drawn as destructive (red), if any.
    pub destructive: Option<usize>,
}

/// What an item of the ⋯ sheet runs.
#[derive(Clone, Debug, PartialEq)]
enum Action {
    Command(&'static str),
    Close,
}

/// The touch layout's state. The host turns it on and off and answers its action sheets.
#[derive(Default)]
pub struct Mobile {
    on: bool,
    /// The touch target (`TargetSize()`) in physical pixels.
    target_px: f32,
    skin: Option<Skin>,
    /// The document browser is showing (also while no document is open).
    browsing: bool,
    /// The active document last frame, to leave the browser when one opens.
    last_doc: Option<u64>,
    sheet: Option<Sheet>,
    /// The tablet's side column.
    column: Option<Page>,
    /// The page the column or sheet showed last.
    last_page: Option<Page>,
    /// The tablet rail's slot whose other tools are listed beside it.
    flyout: Option<usize>,
    requests: Vec<SheetRequest>,
    toasts: Vec<String>,
    next_id: u32,
    pending: Option<(u32, Vec<Action>)>,
    /// Where a finger draws instead of panning, after the last pass (egui points).
    direct: Option<Rect>,
}

impl Mobile {
    /// The host's view changed: `on` for the touch layout (air/OS Mobile), with the touch target
    /// in physical pixels and the kit's colours (`None`: chosen from the interface's lightness).
    pub fn set_view(&mut self, on: bool, target_px: f32, skin: Option<Skin>) {
        if on && !self.on {
            self.browsing = false;
            self.sheet = None;
            self.flyout = None;
        }
        self.on = on;
        if target_px.is_finite() && target_px > 0.0 {
            self.target_px = target_px;
        }
        if skin.is_some() {
            self.skin = skin;
        }
    }

    /// Whether the touch layout is on.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Where on the window a finger is a mouse rather than a slide that pans (MobileShell's
    /// direct touch, Mobile Kit 4), in egui points: the canvas while a tool that draws, selects
    /// or moves is chosen. `None` with the Hand, Zoom and Rotate View tools (a finger pans the
    /// view), in the document browser, while a dialog or a pop-up covers the canvas, and on the
    /// desktop.
    pub fn direct_rect(&self) -> Option<Rect> {
        if self.on { self.direct } else { None }
    }

    /// The action sheets to show, in order.
    pub fn take_requests(&mut self) -> Vec<SheetRequest> {
        std::mem::take(&mut self.requests)
    }

    /// Short confirmations to show (Mobile Kit's `ShowToast`).
    pub fn take_toasts(&mut self) -> Vec<String> {
        std::mem::take(&mut self.toasts)
    }

    fn ask(&mut self, title: String, items: Vec<(String, Action)>, destructive: Option<usize>) {
        self.next_id = self.next_id.wrapping_add(1);
        let id = self.next_id;
        let (labels, actions): (Vec<String>, Vec<Action>) = items.into_iter().unzip();
        self.requests.push(SheetRequest { id, title, items: labels, destructive });
        self.pending = Some((id, actions));
    }
}

impl VectorcraftApp {
    /// The host's answer to action sheet `id`: the item's index, or -1 for Cancel.
    pub fn mobile_answer(&mut self, id: u32, index: i32) {
        let Some((pending, actions)) = self.mobile.pending.take() else { return };
        if pending != id {
            self.mobile.pending = Some((pending, actions));
            return;
        }
        let Some(action) = usize::try_from(index).ok().and_then(|i| actions.get(i)).cloned() else { return };
        match action {
            Action::Command(id) => {
                crate::menus::invoke(self, id, json!({}));
                if id == "file.save" && self.session.active().is_some_and(|d| !d.is_dirty()) {
                    self.mobile.toasts.push(tl!("Saved").to_string());
                }
            }
            Action::Close => {
                crate::menus::invoke(self, "file.close", json!({}));
            }
        }
    }
}

/// The colours and metrics of this pass.
struct Look {
    skin: Skin,
    m: Metrics,
    phone: bool,
}

fn look(app: &VectorcraftApp, ctx: &egui::Context, width: f32) -> Look {
    let ppp = ctx.pixels_per_point().max(0.1);
    let target = if app.mobile.target_px > 0.0 { app.mobile.target_px / ppp } else { 44.0 };
    let m = Metrics::new(target);
    let skin = app.mobile.skin.unwrap_or_else(|| Skin::for_dark(ctx.theme() == egui::Theme::Dark));
    Look { skin, m, phone: width < m.phone_below() }
}

/// Touch spacing for the desktop panels shown in a sheet or the column.
fn touch_spacing(ui: &mut Ui, m: &Metrics) {
    let s = ui.spacing_mut();
    s.interact_size = vec2(m.target, (m.target * 0.72).round());
    s.item_spacing = vec2(8.0, 8.0);
    s.button_padding = vec2(10.0, 7.0);
    s.icon_width = (m.target * 0.42).round();
    s.icon_spacing = 8.0;
    s.slider_width = (m.target * 4.0).round();
    s.combo_height = m.target * 6.0;
    s.scroll.bar_width = 6.0;
}

/// The window's pass in the touch layout: the bars, the canvas or the document browser, and the
/// sheets. Dialogs, progress windows and the like are drawn after it, as on the desktop.
pub(crate) fn frame(app: &mut VectorcraftApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    app.mobile.direct = None;
    let full = ui.max_rect();
    let lk = look(app, &ctx, full.width());
    // A document that opened or became active leaves the browser.
    let active = app.session.active().map(|d| d.uid);
    if active != app.mobile.last_doc {
        app.mobile.last_doc = active;
        if active.is_some() {
            app.mobile.browsing = false;
        }
    }
    let browsing = app.mobile.browsing || active.is_none();
    if !lk.phone {
        app.mobile.sheet = None;
    }
    let bar_h = lk.m.bar();
    let top = Rect::from_min_size(full.min, vec2(full.width(), bar_h));
    if browsing {
        top_bar_browser(app, ui, top, &lk);
        let body = Rect::from_min_max(pos2(full.left(), top.bottom()), full.max);
        browser(app, ui, body, &lk);
        return;
    }
    top_bar_canvas(app, ui, top, &lk);
    let mut body = Rect::from_min_max(pos2(full.left(), top.bottom()), full.max);
    if lk.phone {
        let bottom = Rect::from_min_max(pos2(full.left(), full.bottom() - bar_h), full.max);
        body.max.y = bottom.top();
        bottom_bar(app, ui, bottom, &lk);
        if let Some(sheet) = app.mobile.sheet {
            let h = (body.height() * 0.52).max(lk.m.target * 5.0).min(body.height() - lk.m.target * 2.0).max(0.0);
            // The sheet covers the bottom bar too, as it has its own switch and Done.
            let rect = Rect::from_min_max(pos2(body.left(), body.bottom() - h), full.max);
            body.max.y = rect.top();
            bottom_sheet(app, ui, rect, sheet, &lk);
        }
    } else {
        let rail = Rect::from_min_max(body.min, pos2(body.left() + (lk.m.target * 1.35).round(), body.bottom()));
        body.min.x = rail.right();
        if let Some(page) = app.mobile.column {
            let w = (lk.m.target * 7.5).min(body.width() * 0.45).round();
            let col = Rect::from_min_max(pos2(body.right() - w, body.top()), body.max);
            body.max.x = col.left();
            side_column(app, ui, col, page, &lk);
        }
        tool_rail(app, ui, rail, body, &lk);
    }
    canvas(app, ui, body, &lk);
}

// #pragma mark - Bars

fn back_button(ui: &mut Ui, rect: Rect, id: &str, label: &str, lk: &Look) -> bool {
    metal::button(ui, rect, egui::Id::unique(("mobile-back", id)), &Face::label(label), Shape2::Back, &lk.skin, &lk.m, false, true).clicked()
}

fn glyph_button(ui: &mut Ui, rect: Rect, id: &str, paint: &dyn Fn(&Ui, Rect, Color32), lk: &Look, on: bool, enabled: bool) -> bool {
    metal::button(ui, rect, egui::Id::unique(("mobile-glyph", id)), &Face::glyph(paint), Shape2::Plain, &lk.skin, &lk.m, on, enabled).clicked()
}

fn icon(name: &'static str) -> impl Fn(&Ui, Rect, Color32) {
    move |ui: &Ui, r: Rect, c: Color32| paint_icon(ui, name, r, c)
}

fn title(ui: &Ui, rect: Rect, text: &str, lk: &Look) {
    let painter = ui.painter_at(rect);
    metal::engraved_fit(
        &painter,
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        lk.m.title_font(),
        lk.skin.control_text,
        lk.skin.control_emboss,
        rect.width(),
    );
}

/// The browser's bar: its title, New and Open.
fn top_bar_browser(app: &mut VectorcraftApp, ui: &mut Ui, rect: Rect, lk: &Look) {
    metal::bar(ui.painter(), rect, &lk.skin, false);
    let t = lk.m.target;
    let inset = lk.m.inset();
    let mut right = rect.right() - inset;
    let slot = |right: &mut f32, w: f32| {
        *right -= w;
        Rect::from_min_size(pos2(*right, rect.top() + 1.0), vec2(w, t))
    };
    let more = slot(&mut right, t);
    if glyph_button(ui, more, "browser-more", &|ui: &Ui, r, c| glyph::more(ui.painter(), r, c), lk, false, true) {
        app.mobile.ask(
            tl!("VectorCraft").to_string(),
            vec![
                (tl!("New Document…").to_string(), Action::Command("file.newDialog")),
                (tl!("Open…").to_string(), Action::Command("file.open")),
                (tl!("Settings…").to_string(), Action::Command("edit.preferences")),
            ],
            None,
        );
    }
    let open = slot(&mut right, t);
    if glyph_button(ui, open, "browser-open", &icon("folder-open"), lk, false, true) {
        crate::menus::invoke(app, "file.open", json!({}));
    }
    let new = slot(&mut right, t);
    if glyph_button(ui, new, "browser-new", &|ui: &Ui, r, c| glyph::add(ui.painter(), r, c), lk, false, true) {
        crate::menus::invoke(app, "file.newDialog", json!({}));
    }
    let mut left = rect.left() + inset;
    if app.session.active().is_some() {
        // Back to the document that was showing.
        let name = app.session.active().map(|d| d.title()).unwrap_or_default();
        let w = metal::button_width(ui, &Face::label(&name), Shape2::Back, &lk.m).min(rect.width() * 0.3);
        let r = Rect::from_min_size(pos2(left, rect.top() + 1.0), vec2(w, t));
        if metal::button(ui, r, egui::Id::unique("mobile-browser-back"), &Face::label(&name), Shape2::Back, &lk.skin, &lk.m, false, true).clicked() {
            app.mobile.browsing = false;
        }
        left = r.right();
    }
    let room = (rect.center().x - left).min(right - rect.center().x) * 2.0 - inset * 2.0;
    let tr = Rect::from_center_size(rect.center(), vec2(room.max(0.0), t));
    title(ui, tr, &tl!("Documents"), lk);
}

/// The canvas's bar: Documents, the name, Undo, Redo, the tablet's panel toggles, and ⋯.
fn top_bar_canvas(app: &mut VectorcraftApp, ui: &mut Ui, rect: Rect, lk: &Look) {
    metal::bar(ui.painter(), rect, &lk.skin, false);
    let t = lk.m.target;
    let inset = lk.m.inset();
    let back_label = tl!("Documents").to_string();
    let bw = metal::button_width(ui, &Face::label(&back_label), Shape2::Back, &lk.m);
    let back = Rect::from_min_size(pos2(rect.left() + inset, rect.top() + 1.0), vec2(bw, t));
    if back_button(ui, back, "documents", &back_label, lk) {
        app.mobile.browsing = true;
        app.mobile.sheet = None;
        app.mobile.flyout = None;
    }
    let mut right = rect.right() - inset;
    let mut slot = |w: f32| {
        right -= w;
        Rect::from_min_size(pos2(right, rect.top() + 1.0), vec2(w, t))
    };
    let more = slot(t);
    if glyph_button(ui, more, "more", &|ui: &Ui, r, c| glyph::more(ui.painter(), r, c), lk, false, true) {
        more_sheet(app);
    }
    if !lk.phone {
        for page in [Page::Color, Page::Appearance, Page::Properties, Page::Layers] {
            let r = slot(t);
            let on = app.mobile.column == Some(page);
            if glyph_button(ui, r, page.label(), &page_glyph(page), lk, on, true) {
                app.mobile.column = if on { None } else { Some(page) };
                app.mobile.last_page = Some(page);
            }
        }
        slot(lk.m.inset() * 2.0);
    }
    let redo_enabled = crate::menus::enabled(app, "edit.redo");
    let undo_enabled = crate::menus::enabled(app, "edit.undo");
    let redo = slot(t);
    if glyph_button(ui, redo, "redo", &|ui: &Ui, r, c| glyph::undo(ui.painter(), r, c, true), lk, false, redo_enabled) {
        crate::menus::invoke(app, "edit.redo", json!({}));
    }
    let undo = slot(t);
    if glyph_button(ui, undo, "undo", &|ui: &Ui, r, c| glyph::undo(ui.painter(), r, c, false), lk, false, undo_enabled) {
        crate::menus::invoke(app, "edit.undo", json!({}));
    }
    let name = app.session.active().map(|d| if d.is_dirty() { format!("{} •", d.title()) } else { d.title() }).unwrap_or_default();
    let left = back.right() + inset;
    let room = (rect.center().x - left).min(right - rect.center().x) * 2.0 - inset;
    let tr = if room > t * 2.0 {
        Rect::from_center_size(rect.center(), vec2(room, t))
    } else {
        Rect::from_min_max(pos2(left, rect.top()), pos2(right - inset, rect.bottom()))
    };
    if tr.width() > t {
        title(ui, tr, &name, lk);
    }
}

fn page_glyph(page: Page) -> impl Fn(&Ui, Rect, Color32) {
    move |ui: &Ui, r: Rect, c: Color32| match page {
        Page::Layers => glyph::layers(ui.painter(), r, c),
        Page::Properties => glyph::sliders(ui.painter(), r, c),
        Page::Appearance => paint_icon(ui, "dc-appearance", r, c),
        Page::Color => glyph::colour_wheel(ui.painter(), r, c),
    }
}

/// ⋯ on the canvas: the File and View commands as the host's action sheet.
fn more_sheet(app: &mut VectorcraftApp) {
    let name = app.session.active().map(|d| d.title()).unwrap_or_else(|| tl!("VectorCraft").to_string());
    let items: Vec<(String, Action)> = vec![
        (tl!("New Document…").to_string(), Action::Command("file.newDialog")),
        (tl!("Open…").to_string(), Action::Command("file.open")),
        (tl!("Save").to_string(), Action::Command("file.save")),
        (tl!("Save As…").to_string(), Action::Command("file.saveAs")),
        (tl!("Export as PNG…").to_string(), Action::Command("file.export.png")),
        (tl!("Export as SVG…").to_string(), Action::Command("file.export.svg")),
        (tl!("Export as PDF…").to_string(), Action::Command("file.export.pdf")),
        (tl!("Print…").to_string(), Action::Command("file.print")),
        (tl!("Document Setup…").to_string(), Action::Command("file.documentSetup")),
        (tl!("Fit Artboard in Window").to_string(), Action::Command("view.fitArtboard")),
        (tl!("Fit All in Window").to_string(), Action::Command("view.fitAll")),
        (tl!("Actual Size").to_string(), Action::Command("view.actualSize")),
        (tl!("Settings…").to_string(), Action::Command("edit.preferences")),
        (tl!("Close Document").to_string(), Action::Close),
    ];
    let destructive = Some(items.len() - 1);
    app.mobile.ask(name, items, destructive);
}

/// The phone's bottom bar: the tool groups (the active one lit; a tap on it lists its tools), then
/// the inspector pages.
fn bottom_bar(app: &mut VectorcraftApp, ui: &mut Ui, rect: Rect, lk: &Look) {
    metal::bar(ui.painter(), rect, &lk.skin, true);
    let t = lk.m.target;
    let groups = crate::toolbar::BASIC.len();
    let items = groups + Page::ALL.len();
    let inset = lk.m.inset();
    let gap = inset;
    let cell = ((rect.width() - inset * 2.0 - gap) / items as f32).max(t * 0.8);
    let active = app.session.tool_id().to_string();
    let mut x = rect.left() + inset;
    for (k, (category, slots)) in crate::toolbar::BASIC.iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 1.0), vec2(cell, t));
        x += cell;
        let in_group = slots.iter().any(|s| s.contains(&active.as_str()));
        let shown = if in_group { active.clone() } else { group_tool(app, slots) };
        let open = app.mobile.sheet == Some(Sheet::Tools(k));
        let paint = tool_glyph(shown.clone(), slots.iter().map(|s| s.len()).sum::<usize>() > 1);
        let resp =
            metal::button(ui, r, egui::Id::unique(("mobile-group", k)), &Face::glyph(&paint), Shape2::Plain, &lk.skin, &lk.m, in_group || open, true);
        let resp = resp.on_hover_text(tl!(category));
        if resp.clicked() {
            if in_group || open {
                app.mobile.sheet = if open { None } else { Some(Sheet::Tools(k)) };
            } else {
                app.select_tool(&shown);
                remember(app, &shown);
            }
        }
    }
    x += gap;
    for page in Page::ALL {
        let r = Rect::from_min_size(pos2(x, rect.top() + 1.0), vec2(cell, t));
        x += cell;
        let open = app.mobile.sheet == Some(Sheet::Page(page));
        if glyph_button(ui, r, page.label(), &page_glyph(page), lk, open, true) {
            app.mobile.sheet = if open { None } else { Some(Sheet::Page(page)) };
            app.mobile.last_page = Some(page);
        }
    }
}

/// The tool a group shows when another group's tool is active: the one last chosen in it.
fn group_tool(app: &VectorcraftApp, slots: &[&[&'static str]]) -> String {
    let first = slots.first().and_then(|s| s.first()).copied().unwrap_or("selection");
    app.ui
        .tools_last_used
        .get(crate::toolbar::slot_id(first))
        .filter(|id| slots.iter().any(|s| s.contains(&id.as_str())))
        .cloned()
        .unwrap_or_else(|| first.to_string())
}

fn tool_glyph(tool: String, more: bool) -> impl Fn(&Ui, Rect, Color32) {
    move |ui: &Ui, r: Rect, c: Color32| {
        if let Some(info) = vectorcraft_tools::tool_info(&tool) {
            paint_icon(ui, crate::icons::tool_icon(info.icon), r, c);
        }
        if more {
            // The corner triangle of a tool with others in its group, as the desktop's.
            let k = r.right_bottom() + vec2(r.width() * 0.22, 0.0);
            let s = r.width() * 0.2;
            ui.painter().add(egui::Shape::convex_polygon(vec![k, k + vec2(-s, 0.0), k + vec2(0.0, -s)], c, egui::Stroke::NONE));
        }
    }
}

// #pragma mark - Tools

/// The tablet's tool rail: every slot of the Basic toolbar, the active one lit; a tap on the
/// active slot lists the other tools of its group beside the rail.
fn tool_rail(app: &mut VectorcraftApp, ui: &mut Ui, rect: Rect, canvas: Rect, lk: &Look) {
    let painter = ui.painter_at(rect);
    metal::fill_gradient(&painter, rect, 0.0, lk.skin.bar_bottom, lk.skin.bar_top);
    painter.vline(rect.right() - 0.5, rect.y_range(), egui::Stroke::new(1.0, lk.skin.bar_edge));
    let t = lk.m.target;
    let active = app.session.tool_id().to_string();
    let mut slots: Vec<(Option<&'static str>, &'static [&'static str])> = Vec::new();
    for (cat, ss) in crate::toolbar::BASIC {
        for (i, s) in ss.iter().enumerate() {
            slots.push((if i == 0 { Some(*cat) } else { None }, *s));
        }
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(0.0, 4.0))).id_salt("mobile-rail"));
    let mut flyout_at: Option<(usize, Rect)> = None;
    egui::ScrollArea::vertical().id_salt("mobile-rail-scroll").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(
        &mut child,
        |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for (k, (cat, slot)) in slots.iter().enumerate() {
                if cat.is_some() && k > 0 {
                    let (r, _) = ui.allocate_exact_size(vec2(rect.width(), 7.0), Sense::hover());
                    ui.painter().hline(r.left() + 8.0..=r.right() - 8.0, r.center().y, egui::Stroke::new(1.0, lk.skin.bar_edge.gamma_multiply(0.5)));
                }
                let (r, _) = ui.allocate_exact_size(vec2(rect.width(), t), Sense::hover());
                let is_active = slot.contains(&active.as_str());
                let shown = if is_active {
                    active.clone()
                } else {
                    app.ui
                        .tools_last_used
                        .get(crate::toolbar::slot_id(slot[0]))
                        .filter(|id| slot.contains(&id.as_str()))
                        .cloned()
                        .unwrap_or_else(|| slot[0].to_string())
                };
                let paint = tool_glyph(shown.clone(), slot.len() > 1);
                let resp =
                    metal::button(ui, r, egui::Id::unique(("mobile-rail", k)), &Face::glyph(&paint), Shape2::Plain, &lk.skin, &lk.m, is_active, true);
                let tip = vectorcraft_tools::tool_info(&shown).map(|i| tl!(i.label).to_string()).unwrap_or_default();
                let resp = resp.on_hover_text(tip);
                if resp.clicked() {
                    if is_active && slot.len() > 1 {
                        app.mobile.flyout = if app.mobile.flyout == Some(k) { None } else { Some(k) };
                    } else {
                        app.mobile.flyout = None;
                        app.select_tool(&shown);
                        remember(app, &shown);
                    }
                }
                if app.mobile.flyout == Some(k) {
                    flyout_at = Some((k, r));
                }
            }
        },
    );
    // The flyout: the group's tools, touch-sized, beside the rail.
    if let Some((k, anchor)) = flyout_at
        && let Some((_, slot)) = slots.get(k)
    {
        let rows = slot.len() as f32;
        let w = t * 5.0;
        let h = rows * t + 8.0;
        let y = anchor.top().min(canvas.bottom() - h).max(canvas.top());
        let area = Rect::from_min_size(pos2(canvas.left() + 4.0, y), vec2(w, h));
        let mut chosen = None;
        egui::Area::new(egui::Id::unique("mobile-tool-flyout")).order(egui::Order::Foreground).fixed_pos(area.min).show(ui.ctx(), |ui| {
            let painter = ui.painter();
            painter.rect_filled(area.translate(vec2(0.0, 3.0)), 8.0, Color32::from_black_alpha(60));
            metal::page(painter, area, &lk.skin);
            painter.rect_stroke(area, 8.0, egui::Stroke::new(1.0, lk.skin.bar_edge), egui::StrokeKind::Inside);
            let (text, _) = metal::row_text(&lk.skin);
            for (i, tool) in slot.iter().enumerate() {
                let r = Rect::from_min_size(pos2(area.left() + 4.0, area.top() + 4.0 + i as f32 * t), vec2(w - 8.0, t));
                let resp = ui.interact(r, egui::Id::unique(("mobile-flyout-tool", tool)), Sense::click());
                if *tool == active || resp.is_pointer_button_down_on() {
                    ui.painter().rect_filled(r, 6.0, lk.skin.display_active.gamma_multiply(0.85));
                }
                let colour = if *tool == active || resp.is_pointer_button_down_on() { Color32::WHITE } else { text };
                if let Some(info) = vectorcraft_tools::tool_info(tool) {
                    let ir = Rect::from_center_size(pos2(r.left() + t * 0.5, r.center().y), egui::Vec2::splat(t * 0.45));
                    paint_icon(ui, crate::icons::tool_icon(info.icon), ir, colour);
                    ui.painter().text(pos2(r.left() + t, r.center().y), Align2::LEFT_CENTER, tl!(info.label), lk.m.label_font(), colour);
                }
                if resp.clicked() {
                    chosen = Some(*tool);
                }
            }
        });
        if let Some(tool) = chosen {
            app.select_tool(tool);
            remember(app, tool);
            app.mobile.flyout = None;
        } else if ui.input(|i| i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| !area.contains(p) && !rect.contains(p))) {
            // A tap elsewhere puts it away.
            app.mobile.flyout = None;
        }
    }
}

/// The phone's sheet of a tool group: its tools as large buttons with their names.
fn tools_sheet(app: &mut VectorcraftApp, ui: &mut Ui, group: usize, lk: &Look) {
    let Some((_, slots)) = crate::toolbar::BASIC.get(group) else { return };
    let t = lk.m.target;
    let active = app.session.tool_id().to_string();
    let (text, _) = metal::row_text(&lk.skin);
    let cell = vec2(t * 2.2, t * 1.75);
    let per_row = ((ui.available_width() / cell.x).floor() as usize).max(1);
    let tools: Vec<&'static str> = slots.iter().flat_map(|s| s.iter().copied()).collect();
    let mut chosen = None;
    for row in tools.chunks(per_row) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), cell.y), Sense::hover());
        for (i, tool) in row.iter().enumerate() {
            let c = Rect::from_min_size(pos2(r.left() + i as f32 * cell.x, r.top()), cell).shrink(3.0);
            let resp = ui.interact(c, egui::Id::unique(("mobile-sheet-tool", *tool)), Sense::click());
            let lit = *tool == active;
            if lit || resp.is_pointer_button_down_on() {
                ui.painter().rect_filled(c, 8.0, lk.skin.display_active.gamma_multiply(if lit { 0.9 } else { 0.5 }));
            }
            let colour = if lit { Color32::WHITE } else { text };
            if let Some(info) = vectorcraft_tools::tool_info(tool) {
                let ir = Rect::from_center_size(pos2(c.center().x, c.top() + c.height() * 0.38), egui::Vec2::splat(t * 0.5));
                paint_icon(ui, crate::icons::tool_icon(info.icon), ir, colour);
                let painter = ui.painter_at(c);
                // "Ellipse Tool" is "Ellipse" under its icon (the English names' suffix).
                let label = tl!(info.label).to_string();
                let label = label.strip_suffix(" Tool").map(str::to_string).unwrap_or(label);
                metal::engraved_fit(
                    &painter,
                    pos2(c.center().x, c.bottom() - c.height() * 0.2),
                    Align2::CENTER_CENTER,
                    &label,
                    egui::FontId::proportional(lk.m.font() * 0.92),
                    colour,
                    Color32::TRANSPARENT,
                    c.width() - 4.0,
                );
            }
            if resp.clicked() {
                chosen = Some(*tool);
            }
        }
    }
    if let Some(tool) = chosen {
        app.select_tool(tool);
        remember(app, tool);
        app.mobile.sheet = None;
    }
}

// #pragma mark - Sheets and the column

/// The segmented control over a sheet or the column: the inspector's pages.
fn page_switch(app: &mut VectorcraftApp, ui: &mut Ui, rect: Rect, page: Page, lk: &Look) -> Option<Page> {
    let labels: Vec<String> = Page::ALL.iter().map(|p| tl!(p.label()).to_string()).collect();
    let glyphs: Vec<_> = Page::ALL.iter().map(|p| page_glyph(*p)).collect();
    let narrow = rect.width() < lk.m.target * 9.0;
    let segments: Vec<Segment<'_>> =
        labels.iter().zip(&glyphs).map(|(l, g)| Segment { face: if narrow { Face::glyph(g) } else { Face::label(l) }, enabled: true }).collect();
    let selected = Page::ALL.iter().position(|p| *p == page);
    let _ = app;
    metal::segmented(ui, rect, egui::Id::unique("mobile-pages"), &segments, selected, &lk.skin, &lk.m).and_then(|i| Page::ALL.get(i).copied())
}

/// An inspector page's contents: the desktop panels, with touch spacing.
fn page_body(app: &mut VectorcraftApp, ui: &mut Ui, page: Page, lk: &Look) {
    // The desktop panels on their own background, for their colours to read.
    let back = ui.max_rect();
    ui.painter().rect_filled(back, (lk.m.inset() * 1.5).round(), ui.visuals().panel_fill);
    touch_spacing(ui, &lk.m);
    match page {
        Page::Layers => crate::dock::panel_body(app, ui, "layers"),
        Page::Properties => crate::dock::panel_body(app, ui, "properties"),
        Page::Appearance | Page::Color => {
            egui::ScrollArea::vertical().id_salt(("mobile-page", page.label())).auto_shrink([false, false]).show(ui, |ui| {
                if page == Page::Appearance {
                    crate::dock::panel_body(app, ui, "appearance");
                    crate::dock::panel_body(app, ui, "stroke");
                    crate::dock::panel_body(app, ui, "transparency");
                } else {
                    crate::dock::panel_body(app, ui, "color");
                    crate::dock::panel_body(app, ui, "swatches");
                }
            });
        }
    }
}

fn panel_ui(ui: &mut Ui, rect: Rect, salt: &str) -> Ui {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(salt).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child
}

/// The phone's bottom sheet in `rect`: a page of the inspector or a tool group.
fn bottom_sheet(app: &mut VectorcraftApp, ui: &mut Ui, rect: Rect, sheet: Sheet, lk: &Look) {
    let radius = (lk.m.target * 0.28).round();
    // The sheet takes the taps over it: nothing under it is hit.
    let _ = ui.interact(rect, egui::Id::unique("mobile-sheet-back"), Sense::click_and_drag());
    metal::sheet(ui.painter(), rect, &lk.skin, radius, true);
    let t = lk.m.target;
    let inset = lk.m.inset() * 2.0;
    let head = Rect::from_min_size(pos2(rect.left() + inset, rect.top() + radius), vec2(rect.width() - inset * 2.0, t));
    let done_label = tl!("Done").to_string();
    let dw = metal::button_width(ui, &Face::label(&done_label), Shape2::Rounded, &lk.m);
    let done = Rect::from_min_size(pos2(head.right() - dw, head.top()), vec2(dw, t));
    if metal::button(ui, done, egui::Id::unique("mobile-sheet-done"), &Face::label(&done_label), Shape2::Rounded, &lk.skin, &lk.m, false, true)
        .clicked()
    {
        app.mobile.sheet = None;
        return;
    }
    let switch = Rect::from_min_max(head.min, pos2(done.left() - inset, head.bottom()));
    match sheet {
        Sheet::Page(page) => {
            if let Some(p) = page_switch(app, ui, switch, page, lk) {
                app.mobile.sheet = Some(Sheet::Page(p));
                app.mobile.last_page = Some(p);
            }
        }
        Sheet::Tools(group) => {
            let name = crate::toolbar::BASIC.get(group).map(|(c, _)| tl!(c).to_string()).unwrap_or_default();
            let painter = ui.painter_at(switch);
            painter.text(switch.left_center(), Align2::LEFT_CENTER, name, lk.m.title_font(), lk.skin.page_text);
        }
    }
    let body = Rect::from_min_max(pos2(rect.left() + 4.0, head.bottom() + 6.0), pos2(rect.right() - 4.0, rect.bottom() - 6.0));
    let mut child = panel_ui(ui, body, "mobile-sheet-body");
    match sheet {
        Sheet::Page(page) => page_body(app, &mut child, page, lk),
        Sheet::Tools(group) => tools_sheet(app, &mut child, group, lk),
    }
}

/// The tablet's column on the right: a page of the inspector.
fn side_column(app: &mut VectorcraftApp, ui: &mut Ui, rect: Rect, page: Page, lk: &Look) {
    let _ = ui.interact(rect, egui::Id::unique("mobile-column-back"), Sense::click_and_drag());
    metal::sheet(ui.painter(), rect, &lk.skin, 0.0, false);
    let inset = lk.m.inset() * 2.0;
    let head = Rect::from_min_size(pos2(rect.left() + inset, rect.top() + 6.0), vec2(rect.width() - inset * 2.0, lk.m.target));
    if let Some(p) = page_switch(app, ui, head, page, lk) {
        app.mobile.column = Some(p);
        app.mobile.last_page = Some(p);
    }
    let body = Rect::from_min_max(pos2(rect.left() + 2.0, head.bottom() + 6.0), pos2(rect.right() - 2.0, rect.bottom()));
    let mut child = panel_ui(ui, body, "mobile-column-body");
    page_body(app, &mut child, page, lk);
}

// #pragma mark - Canvas

/// The document's canvas in `rect`, without rulers, scroll bars or document tabs, and the zoom
/// buttons over its corner.
fn canvas(app: &mut VectorcraftApp, ui: &mut Ui, rect: Rect, lk: &Look) {
    ui.painter().rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
    let mut child = panel_ui(ui, rect, "mobile-canvas");
    // The canvas without its desktop chrome (Full Screen Mode's), for this pass only: the saved
    // view settings stay as the desktop has them.
    let (mode, rulers) = (app.ui.screen_mode, app.ui.view.rulers);
    app.ui.screen_mode = 2;
    app.ui.view.rulers = false;
    crate::canvas::show(app, &mut child);
    if app.ui.screen_mode == 2 {
        app.ui.screen_mode = mode;
    }
    if !app.ui.view.rulers {
        app.ui.view.rulers = rulers;
    }
    zoom_buttons(app, ui, rect, lk);
    app.mobile.direct = direct_rect(ui.ctx(), app.session.tool_id(), rect, lk.m.target * 3.0);
}

/// The canvas in `rect` for direct touch, unless the tool pans or zooms the view, or a dialog or
/// a pop-up (whose lists a finger scrolls) is over it: a window or area that covers at least
/// `big` points of the canvas both ways. Strips over the canvas (the contextual task bar, the
/// contour bar, the zoom buttons) take taps and drags as a mouse's either way.
fn direct_rect(ctx: &egui::Context, tool: &str, rect: Rect, big: f32) -> Option<Rect> {
    if matches!(tool, "hand" | "zoom" | "rotateView") || !rect.is_positive() {
        return None;
    }
    let covered = ctx.memory(|mem| {
        mem.areas().visible_layer_ids().into_iter().any(|layer| {
            matches!(layer.order, egui::Order::Middle | egui::Order::Foreground)
                && mem.area_rect(layer.id).is_some_and(|r| {
                    let over = r.intersect(rect);
                    over.width() >= big && over.height() >= big
                })
        })
    });
    (!covered).then_some(rect)
}

/// −, fit and + over the canvas's lower right corner.
fn zoom_buttons(app: &mut VectorcraftApp, ui: &mut Ui, rect: Rect, lk: &Look) {
    let t = lk.m.target;
    let size = vec2(t * 3.0, t);
    let at = pos2(rect.right() - size.x - lk.m.inset() * 2.0, rect.bottom() - size.y - lk.m.inset() * 2.0);
    if rect.width() < size.x * 2.0 || rect.height() < size.y * 3.0 {
        return;
    }
    let mut run = None;
    egui::Area::new(egui::Id::unique("mobile-zoom")).order(egui::Order::Foreground).fixed_pos(at).show(ui.ctx(), |ui| {
        let r = Rect::from_min_size(at, size);
        let minus = |ui: &Ui, r: Rect, c: Color32| glyph::minus(ui.painter(), r, c);
        let fit = |ui: &Ui, r: Rect, c: Color32| glyph::fit(ui.painter(), r, c);
        let plus = |ui: &Ui, r: Rect, c: Color32| glyph::add(ui.painter(), r, c);
        let segments = [
            Segment { face: Face::glyph(&minus), enabled: true },
            Segment { face: Face::glyph(&fit), enabled: true },
            Segment { face: Face::glyph(&plus), enabled: true },
        ];
        // A momentary control: no segment stays lit.
        if let Some(i) = metal::segmented(ui, r, egui::Id::unique("mobile-zoom-seg"), &segments, None, &lk.skin, &lk.m) {
            run = Some(["view.zoomOut", "view.fitArtboard", "view.zoomIn"][i.min(2)]);
        }
    });
    if let Some(cmd) = run {
        crate::menus::invoke(app, cmd, json!({}));
    }
}

// #pragma mark - Document browser

/// The documents: those open, new ones from presets, Open, and the recent files.
fn browser(app: &mut VectorcraftApp, ui: &mut Ui, rect: Rect, lk: &Look) {
    metal::page(ui.painter(), rect, &lk.skin);
    let mut child = panel_ui(ui, rect, "mobile-browser");
    let t = lk.m.target;
    let (text, detail) = metal::row_text(&lk.skin);
    let side = (lk.m.inset() * 3.0).max((rect.width() - t * 18.0) / 2.0);
    egui::ScrollArea::vertical().id_salt("mobile-browser-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
        let width = ui.available_width() - side * 2.0;
        let x0 = ui.max_rect().left() + side;
        let heading = |ui: &mut Ui, label: &str| {
            ui.add_space(t * 0.4);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), t * 0.7), Sense::hover());
            ui.painter().text(
                pos2(x0 + 4.0, r.bottom() - 4.0),
                Align2::LEFT_BOTTOM,
                label,
                egui::FontId::proportional(lk.m.font() * 1.05),
                lk.skin.page_secondary,
            );
        };
        // The open documents, as cards.
        let docs: Vec<(usize, String, bool)> = app.session.documents().iter().enumerate().map(|(i, d)| (i, d.title(), d.is_dirty())).collect();
        if !docs.is_empty() {
            heading(ui, &tl!("Open"));
            let card = vec2(t * 3.4, t * 3.0);
            let per_row = ((width / (card.x + 12.0)).floor() as usize).max(1);
            for row in docs.chunks(per_row) {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), card.y + 12.0), Sense::hover());
                for (k, (i, name, dirty)) in row.iter().enumerate() {
                    let c = Rect::from_min_size(pos2(x0 + k as f32 * (card.x + 12.0), r.top() + 6.0), card);
                    let resp = ui.interact(c, egui::Id::unique(("mobile-doc-card", *i)), Sense::click());
                    doc_card(ui, c, name, *dirty, app.session.active_index() == Some(*i), resp.is_pointer_button_down_on(), lk);
                    if resp.clicked() {
                        let _ = app.run("document.activate", json!({ "index": i }));
                        app.mobile.browsing = false;
                    }
                }
            }
        }
        // New: the presets, as the desktop Home screen's cards.
        heading(ui, &tl!("New"));
        let presets = ["Letter", "A4", "Web 1920×1080", "Phone 390×844", "Postcard", "Social Square Post 1080×1080"];
        let cards: Vec<_> = presets.iter().filter_map(|name| vectorcraft_engine::cmd::newdoc::find(&app.session, name)).collect();
        let card = vec2(t * 3.4, t * 1.5);
        let per_row = ((width / (card.x + 12.0)).floor() as usize).max(1);
        let mut entries: Vec<(String, String, Option<String>)> =
            cards.iter().map(|s| (s.name.clone(), format!("{} × {}", s.width.round(), s.height.round()), Some(s.name.clone()))).collect();
        entries.insert(0, (tl!("Custom…").to_string(), tl!("New Document").to_string(), None));
        for row in entries.chunks(per_row) {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), card.y + 12.0), Sense::hover());
            for (k, (name, size, preset)) in row.iter().enumerate() {
                let c = Rect::from_min_size(pos2(x0 + k as f32 * (card.x + 12.0), r.top() + 6.0), card);
                let resp = ui.interact(c, egui::Id::unique(("mobile-new", name.as_str())), Sense::click());
                metal::row_group(ui.painter(), c, &lk.skin, 8.0);
                if resp.is_pointer_button_down_on() {
                    ui.painter().rect_filled(c.shrink(1.0), 7.0, lk.skin.display_active.gamma_multiply(0.3));
                }
                let painter = ui.painter_at(c.shrink(4.0));
                painter.text(pos2(c.left() + 12.0, c.center().y - 2.0), Align2::LEFT_BOTTOM, name, lk.m.label_font(), text);
                painter.text(
                    pos2(c.left() + 12.0, c.center().y + 2.0),
                    Align2::LEFT_TOP,
                    size,
                    egui::FontId::proportional(lk.m.font() * 0.9),
                    detail,
                );
                if resp.clicked() {
                    match preset {
                        Some(p) => {
                            let _ = app.run("file.new", json!({ "preset": p }));
                        }
                        None => crate::menus::invoke(app, "file.newDialog", json!({})),
                    }
                }
            }
        }
        // Open… and the recent files, as a grouped table.
        heading(ui, &tl!("Recent"));
        let files: Vec<String> = crate::io::recent_files(app).iter().take(12).cloned().collect();
        let mut rows: Vec<(String, String, Option<String>)> = vec![(tl!("Open…").to_string(), tl!("Browse the disk").to_string(), None)];
        rows.extend(files.into_iter().map(|p| {
            let path = std::path::Path::new(&p);
            let name = path.file_name().map_or_else(|| p.clone(), |n| n.to_string_lossy().to_string());
            let folder = path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
            (name, folder, Some(p.clone()))
        }));
        let row_h = (t * 1.25).round();
        let (group, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h * rows.len() as f32), Sense::hover());
        let group = Rect::from_min_size(pos2(x0, group.top()), vec2(width, group.height()));
        metal::row_group(ui.painter(), group, &lk.skin, 8.0);
        let mut open = None;
        for (k, (name, folder, path)) in rows.iter().enumerate() {
            let r = Rect::from_min_size(pos2(group.left(), group.top() + k as f32 * row_h), vec2(group.width(), row_h));
            let resp = ui.interact(r, egui::Id::unique(("mobile-recent", k)), Sense::click());
            if resp.is_pointer_button_down_on() {
                ui.painter().rect_filled(r.shrink(1.0), 7.0, lk.skin.display_active);
            }
            let (tc, dc) = if resp.is_pointer_button_down_on() { (Color32::WHITE, Color32::WHITE) } else { (text, detail) };
            if k > 0 {
                ui.painter().hline(r.left() + t..=r.right(), r.top(), egui::Stroke::new(1.0, detail.gamma_multiply(0.4)));
            }
            let gr = Rect::from_center_size(pos2(r.left() + t * 0.55, r.center().y), egui::Vec2::splat(t * 0.55));
            if path.is_some() {
                glyph::document(ui.painter(), gr, tc);
            } else {
                glyph::folder(ui.painter(), gr, tc);
            }
            let painter = ui.painter_at(r.shrink2(vec2(t, 0.0)));
            painter.text(pos2(r.left() + t * 1.15, r.center().y - 1.0), Align2::LEFT_BOTTOM, name, lk.m.label_font(), tc);
            painter.text(pos2(r.left() + t * 1.15, r.center().y + 1.0), Align2::LEFT_TOP, folder, egui::FontId::proportional(lk.m.font() * 0.85), dc);
            glyph::chevron(ui.painter(), Rect::from_center_size(pos2(r.right() - t * 0.4, r.center().y), egui::Vec2::splat(t * 0.4)), dc, true);
            if resp.clicked() {
                open = Some(path.clone());
            }
        }
        ui.add_space(t);
        match open {
            Some(Some(path)) => {
                let _ = crate::io::open_reporting(app, &path);
            }
            Some(None) => crate::menus::invoke(app, "file.open", json!({})),
            None => {}
        }
    });
}

/// An open document's card: a sheet of paper with its name.
fn doc_card(ui: &Ui, rect: Rect, name: &str, dirty: bool, active: bool, pressed: bool, lk: &Look) {
    let painter = ui.painter();
    let (text, detail) = metal::row_text(&lk.skin);
    painter.rect_filled(rect.translate(vec2(0.0, 2.0)), 6.0, Color32::from_black_alpha(50));
    let paper = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - lk.m.target * 0.8));
    painter.rect_filled(paper, 6.0, Color32::WHITE);
    painter.rect_stroke(
        paper,
        6.0,
        egui::Stroke::new(if active { 3.0 } else { 1.0 }, if active { lk.skin.display_active } else { detail }),
        egui::StrokeKind::Inside,
    );
    glyph::document(painter, Rect::from_center_size(paper.center(), egui::Vec2::splat(paper.height() * 0.5)), Color32::from_gray(150));
    if pressed {
        painter.rect_filled(rect, 6.0, lk.skin.display_active.gamma_multiply(0.25));
    }
    let label = if dirty { format!("{name} •") } else { name.to_string() };
    let p = ui.painter_at(rect);
    metal::engraved_fit(
        &p,
        pos2(rect.center().x, paper.bottom() + lk.m.target * 0.4),
        Align2::CENTER_CENTER,
        &label,
        lk.m.label_font(),
        text,
        Color32::TRANSPARENT,
        rect.width(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skin_from_the_host_reads_the_kit_order() {
        let mut raw = [[0u8; 4]; metal::SKIN_COLOURS];
        raw[0] = [1, 2, 3, 255];
        raw[20] = [9, 8, 7, 255];
        raw[37] = [4, 5, 6, 255];
        let skin = Skin::from_rgba(&raw, true).unwrap();
        assert_eq!(skin.bar_top, Color32::from_rgb(1, 2, 3));
        assert_eq!(skin.display_active, Color32::from_rgb(9, 8, 7));
        assert_eq!(skin.page_secondary, Color32::from_rgb(4, 5, 6));
        assert!(Skin::from_rgba(&raw[..10], false).is_none());
    }

    #[test]
    fn a_720_pixel_phone_is_a_phone_at_the_default_font() {
        let m = Metrics::new(45.0);
        assert!(m.phone_below() > 720.0 && m.phone_below() < 1024.0);
        assert_eq!(m.bar(), 47.0);
    }

    #[test]
    fn sheet_answers_run_once_and_only_for_their_id() {
        let mut mobile = Mobile::default();
        mobile.ask("t".into(), vec![("Fit".into(), Action::Command("view.fitAll"))], None);
        let req = mobile.take_requests();
        assert_eq!(req.len(), 1);
        assert_eq!(req[0].items, vec!["Fit".to_string()]);
        assert!(mobile.pending.as_ref().is_some_and(|(id, _)| *id == req[0].id));
    }
}

fn paint_icon(ui: &Ui, name: &'static str, rect: Rect, color: Color32) {
    use craft::ui::{primitives::IconSpec, runtime::env::Env, style::DataColor};
    let icon = IconSpec::svg(craft::behavior::IconId::new(name)).data_color(DataColor::new(color));
    craft::ui::primitives::paint_icon(ui.painter(), &Env::of(ui).tokens, craft::i18n::Direction::Ltr, rect, &icon);
}

fn remember(app: &mut VectorcraftApp, id: &str) {
    for (_, slots) in crate::toolbar::slots(app) {
        if slots.contains(&id) {
            app.ui.tools_last_used.set(crate::toolbar::slot_id(slots[0]), id.into());
        }
    }
}
