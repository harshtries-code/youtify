//! Native read-only playlist browser. Playback stays with the selected service.
use super::{App, Page, transfer::spotify_thumbs, widgets};
use crate::{
    service::Service,
    theme::{self, icon},
    transfer::{
        Account,
        spotify::{Entry, Playlist, Source},
    },
};
use egui::{Color32, Rect, RichText, Sense, Ui, pos2, vec2};
use std::sync::Arc;

use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) static ACTIVE_READS: AtomicUsize = AtomicUsize::new(0);

struct ReadGuard;
impl Drop for ReadGuard {
    fn drop(&mut self) {
        ACTIVE_READS.fetch_sub(1, Ordering::Relaxed);
    }
}

type Pending<T> = tokio::sync::oneshot::Receiver<T>;

// Only speculative reads belong here. Dropping the page's receiver also
// drops the HTTP future, even while the request is awaiting its first byte.
async fn page_read<T>(
    mut sender: tokio::sync::oneshot::Sender<T>,
    read: impl std::future::Future<Output = T>,
) -> bool {
    ACTIVE_READS.fetch_add(1, Ordering::Relaxed);
    let _guard = ReadGuard;
    tokio::select! {
        biased;
        _ = sender.closed() => false,
        value = read => sender.send(value).is_ok(),
    }
}
const FEATURED: [&str; 12] = [
    "37i9dQZF1DXcBWIGoYBM5M",
    "37i9dQZEVXbMDoHDwVN2tF",
    "37i9dQZF1DX0XUsuxWHRQd",
    "37i9dQZF1DWXRqgorJj26U",
    "37i9dQZF1DX4sWSpwq3LiO",
    "37i9dQZF1DXbITWG1ZJKYt",
    "37i9dQZEVXbLZ52XmnySJg",
    "37i9dQZF1DX0XUfTFmNBRM",
    "37i9dQZF1DX5cZuAHLNjGz",
    "37i9dQZF1DWZeKCadgRdKQ",
    "37i9dQZF1DX4WYpdgoIcn6",
    "37i9dQZF1DX4JAvHpjipBk",
];

#[derive(Default)]
struct Location {
    library: bool,
    selection: Option<Source>,
    filter: String,
    find: String,
}

#[derive(Default)]
pub(super) struct Browser {
    past: Vec<Location>,
    future: Vec<Location>,
    pub library: bool,
    epoch: u64,
    featured: Option<Vec<Entry>>,
    tiles: Option<Pending<Vec<Entry>>>,
    filter: String,
    selection: Option<Source>,
    loading: Option<Pending<Option<Playlist>>>,
    interrupted: bool,
    tracks: Option<Arc<Playlist>>,
    find: String,
    error: Option<String>,
}

fn url(source: &Source) -> String {
    match source {
        Source::Liked => "https://open.spotify.com/collection/tracks".into(),
        Source::Playlist(id) => format!("https://open.spotify.com/playlist/{id}"),
    }
}

fn track_url(uri: &str) -> Option<String> {
    let id = uri.strip_prefix("spotify:track:")?;
    (id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| format!("https://open.spotify.com/track/{id}"))
}

fn plans_url(country: &str) -> &'static str {
    if country.eq_ignore_ascii_case("IN") {
        "https://www.spotify.com/in-en/premium/"
    } else {
        "https://www.spotify.com/premium/"
    }
}

// Only canonical item paths go to the browser. Playlist links retain
// their existing native browse action.
fn external_item(input: &str) -> Option<String> {
    let input = input.trim();
    let (kind, id) = if let Some(uri) = input.strip_prefix("spotify:") {
        uri.split_once(':')?
    } else {
        let path = input
            .strip_prefix("https://open.spotify.com/")?
            .split(['?', '#'])
            .next()?
            .trim_end_matches('/');
        let path = if path.starts_with("intl-") {
            path.split_once('/')?.1
        } else {
            path
        };
        path.split_once('/')?
    };
    (matches!(
        kind,
        "track" | "album" | "show" | "episode" | "artist" | "audiobook"
    ) && id.len() == 22
        && id.bytes().all(|c| c.is_ascii_alphanumeric()))
    .then(|| format!("https://open.spotify.com/{kind}/{id}"))
}

async fn tile(http: reqwest::Client, id: &str) -> Option<Entry> {
    let source = Source::Playlist(id.into());
    let data: serde_json::Value = http
        .get("https://open.spotify.com/oembed")
        .query(&[("url", url(&source))])
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    Some(Entry {
        source,
        name: data["title"].as_str()?.to_owned(),
        owner: String::new(),
        count: None,
        art: data["thumbnail_url"]
            .as_str()
            .filter(|v| v.starts_with("https://"))
            .map(str::to_owned),
    })
}

impl Browser {
    pub(super) fn tour_feed(&mut self, state: &str, labels: &[&str], epoch: u64) {
        self.epoch = epoch;
        match state {
            "loading" => {}
            "error" => self.featured = Some(Vec::new()),
            "empty" | "labels" => {
                if state == "empty" {
                    self.filter = "no matching titles".into();
                }
                self.featured = Some(labels.iter().enumerate().map(|(i, name)| Entry {
                    source: Source::Playlist(FEATURED[i].into()),
                    name: (*name).into(),
                    owner: labels[labels.len() - i - 1].into(),
                    count: None,
                    art: None,
                }).collect());
            }
            _ => panic!("unknown Spotify fixture"),
        }
    }

    pub(super) fn tour_playlist(&mut self, app: &App) {
        self.epoch = app.transfer.library_epoch();
        self.open(app, Source::Playlist(FEATURED[0].into()));
    }

    pub(super) fn suspend(&mut self) {
        self.tiles = None;
        self.interrupted |= self.loading.take().is_some();
    }

    pub fn refreshing(&self) -> bool {
        self.loading.is_some() || self.tiles.is_some()
    }

    fn location(&self) -> Location {
        Location {
            library: self.library,
            selection: self.selection.clone(),
            filter: self.filter.clone(),
            find: self.find.clone(),
        }
    }

    fn remember(&mut self) {
        if self.past.len() >= 32 {
            self.past.remove(0);
        }
        self.past.push(self.location());
        self.future.clear();
    }

    fn restore(&mut self, location: Location) {
        self.loading = None;
        self.tracks = None;
        self.library = location.library;
        self.selection = location.selection;
        self.filter = location.filter;
        self.find = location.find;
        self.error = None;
        self.interrupted = self.selection.is_some();
        if self.library || self.interrupted {
            self.tiles = None;
        }
    }

    pub fn back(&mut self) -> bool {
        if let Some(previous) = self.past.pop() {
            self.future.push(self.location());
            self.restore(previous);
            true
        } else if self.selection.is_some() || self.library {
            self.future.push(self.location());
            self.restore(Location::default());
            true
        } else {
            false
        }
    }

    pub fn forward(&mut self) {
        if let Some(next) = self.future.pop() {
            self.past.push(self.location());
            self.restore(next);
        }
    }

    pub fn go(&mut self, library: bool) {
        if self.library != library || self.selection.is_some() {
            self.remember();
        }
        self.restore(Location { library, ..Default::default() });
    }
    fn open(&mut self, app: &App, source: Source) {
        self.remember();
        self.find.clear();
        self.load(app, source);
    }
    fn load(&mut self, app: &App, source: Source) {
        self.tiles = None;
        self.interrupted = false;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let transfer = app.transfer.clone();
        let backend = app.backend.clone();
        self.selection = Some(source.clone());
        self.tracks = None;
        self.loading = Some(rx);
        self.error = None;
        let epoch = self.epoch;
        app.backend.spawn(async move {
            if page_read(tx, async {
                transfer.browse_tracks(&source, epoch).await.ok()
            })
            .await
            {
                backend.wake();
            }
        });
    }
    pub fn refresh(&mut self, app: &App) {
        if let Some(source) = self.selection.clone() {
            self.load(app, source);
        } else if self.library {
            app.transfer.load_account(&app.backend);
        } else {
            self.featured = None;
        }
    }
    fn poll(&mut self, app: &App) {
        let epoch = app.transfer.library_epoch();
        if epoch != self.epoch {
            self.restore(Location { library: self.library, ..Default::default() });
            self.past.clear();
            self.future.clear();
            self.epoch = epoch;
        }
        if self.interrupted
            && let Some(source) = self.selection.clone()
        {
            self.load(app, source);
        }
        if !self.library
            && self.selection.is_none()
            && self.featured.is_none()
            && self.tiles.is_none()
        {
            if super::dev::isolated_fixture("YTM_TEST_FEED") && super::dev::dev_var("YTM_FEED_STATE") == Some("loading") {
                return;
            }
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.tiles = Some(rx);
            let backend = app.backend.clone();
            app.backend.spawn(async move {
                if page_read(tx, async {
                    futures_util::future::join_all(
                        FEATURED.iter().map(|id| tile(backend.http(), id)),
                    )
                    .await
                    .into_iter()
                    .flatten()
                    .collect()
                })
                .await
                {
                    backend.wake();
                }
            });
        }
        use tokio::sync::oneshot::error::TryRecvError;
        if let Some(tiles) = &mut self.tiles {
            match tiles.try_recv() {
                Err(TryRecvError::Empty) => (),
                result => {
                    self.featured = Some(result.unwrap_or_default());
                    self.tiles = None;
                }
            }
        }
        if let Some(pending) = &mut self.loading {
            match pending.try_recv() {
                Err(TryRecvError::Empty) => (),
                result => {
                    self.loading = None;
                    self.tracks = result.ok().flatten().map(Arc::new);
                }
            }
        }
    }
}

fn open_player(app: &mut App, ui: &Ui, url: &str) {
    #[cfg(windows)]
    if super::dev::dev_var("YTM_TEST_NO_BROWSER").is_none() {
        app.spotify_web.navigate(url);
        ui.ctx().request_repaint();
        return;
    }
    open_link(ui, url);
}

pub(super) fn open_link(ui: &Ui, url: &str) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        use windows::core::{HSTRING, w};
        let id = egui::Id::unique("sp-browser-error");
        let test = super::dev::dev_var("YTM_BACKGROUND").is_some()
            && super::dev::dev_var("YTM_SCRIPT_DIR").is_some();
        if test && super::dev::dev_var("YTM_TEST_NO_BROWSER").is_some() {
            log::info!("tour external handoff unavailable (fixture)");
            ui.ctx().data_mut(|data| data.insert_temp(id, true));
            return;
        }
        // SAFETY: the URL is a complete, owned wide string for the call.
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &HSTRING::from(url),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        if test {
            log::info!("tour external host accepted={}", result.0 as isize > 32);
        }
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, result.0 as isize <= 32));
    }
}

pub(super) fn page(app: &mut App, ui: &mut Ui) {
    let mut b = std::mem::take(&mut app.spotify);
    if b.library {
        app.transfer.ensure_account(&app.backend);
    }
    b.poll(app);
    let mut transfer_requested = false;
    ui.add_space(10.);
    ui.horizontal_wrapped(|ui| {
        #[cfg(windows)]
        if widgets::pill(ui, crate::tr!("sp-web"), Some(icon::HEADPHONES), true).clicked() {
            app.spotify_web.return_to_player();
            ui.ctx().request_repaint();
        }
        if (!b.past.is_empty() || b.library || b.selection.is_some())
            && widgets::pill(ui, crate::tr!("nav-back"), Some(icon::CHEVRON_LEFT), false).clicked()
        {
            b.back();
        } else if !b.future.is_empty()
            && widgets::pill(ui, crate::tr!("nav-forward"), Some(icon::CHEVRON_RIGHT), false).clicked()
        {
            b.forward();
        }

        if b.selection.is_some()
            && widgets::pill(ui, crate::tr!("yt-spotify-open"), Some(icon::LINK), false).clicked() {
            open_player(
                app,
                ui,
                &b.selection
                    .as_ref()
                    .map(url)
                    .unwrap_or_else(|| "https://open.spotify.com/".into()),
            );
        }
        if widgets::pill(
            ui,
            crate::tr!("transfer-title"),
            Some(icon::LIST_MUSIC),
            false,
        )
        .clicked()
        {
            transfer_requested = true;
        }
        if b.library {
            let plans = widgets::pill(ui, crate::tr!("sp-plans"), Some(icon::LINK), false);
            super::dev::tour_target(ui, "plans", plans.rect);
            if plans.clicked() {
                open_link(ui, plans_url(app.locale.gl));
            }
            let account = widgets::pill(ui, crate::tr!("sp-account"), Some(icon::LINK), false);
            super::dev::tour_target(ui, "account", account.rect);
            if account.clicked() {
                open_link(ui, "https://www.spotify.com/account/");
            }
        }
    });
    if transfer_requested {
        // The common switch path must see the live receivers to cancel them.
        app.spotify = b;
        app.switch_service(Service::YouTubeMusic);
        app.go(Page::Transfer);
        return;
    }
    if b.library {
        ui.label(RichText::new(crate::tr!("sp-billing")).color(theme::text_dim()));
    }
    if ui
        .ctx()
        .data(|data| data.get_temp::<bool>(egui::Id::unique("sp-browser-error")))
        == Some(true)
    {
        ui.label(crate::tr!("sp-browser-error"));
    }
    ui.add_space(16.);
    if let Some(source) = b.selection.clone() {
        details(ui, app, &mut b, source);
    } else {
        overview(ui, app, &mut b);
    }
    app.spotify = b;
}

fn field(ui: &mut Ui, text: &mut String, hint: &str) -> bool {
    let width = (ui.available_width() - 190.).clamp(120., 560.);
    let r = ui
        .add(
            egui::TextEdit::singleline(text)
                .hint_text(hint)
                .desired_width(width)
                .margin(egui::Margin::symmetric(15, 10))
                .font(theme::regular(15.)),
        )
        .accessible_name(hint);
    super::dev::tour_target(ui, "filter", r.rect);
    r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

fn selection(ui: &Ui, response: &egui::Response, rect: Rect) {
    let p = crate::preset::active();
    let Some(d) = p.design else { return };
    let c = d.colors();
    let t = theme::anim_bool(ui.ctx(), response.id.with("highlight"), response.hovered() || response.has_focus(), d.seconds);
    let radius = p.app.card_radius;
    match d.transition {
        "ruler" => {
            ui.painter().rect_filled(rect, radius, theme::with_alpha(c.selected, t));
            let marker = Rect::from_center_size(rect.left_center(), vec2(3., rect.height() * t));
            ui.painter().rect_filled(marker, 1, c.accent);
        }
        "slide" => {
            ui.painter().rect_filled(rect, radius, c.panel);
            ui.painter().rect_filled(rect.with_min_x(rect.right() - rect.width() * t), radius, c.selected);
        }
        "wipe" => {
            ui.painter().rect_filled(rect, radius, c.panel);
            ui.painter().rect_filled(rect.with_max_x(rect.left() + rect.width() * t), radius, c.selected);
        }
        _ => {
            ui.painter().rect_filled(rect, radius, theme::lerp_color(c.panel, c.selected, t));
            ui.painter().rect_stroke(rect, radius, (1., theme::with_alpha(c.muted, 0.4)), egui::StrokeKind::Inside);
        }
    }
    widgets::focus_ring(ui, response, rect, radius);
}

fn playlist_grid(width: f32, height: f32, gap: f32) -> (usize, f32) {
    let minimum = if width >= 1000. { 6 } else if width >= 580. { 3 } else { 2 };
    let cap = (height - 56.).clamp(120., 246.);
    let columns = minimum.max(((width - gap) / (cap + gap)).ceil() as usize);
    (columns, ((width - gap) / columns as f32 - gap).clamp(80., cap))
}

fn placeholders(ui: &mut Ui, grid: bool) {
    let preset = crate::preset::active();
    let gap = preset.design.map_or(16., |d| d.gap);
    let area = ui.available_rect_before_wrap();
    let (count, width) = if grid {
        playlist_grid(area.width(), area.height(), gap)
    } else {
        (1, 44.)
    };
    let stride = width + if grid { 64. + gap } else { 20. };
    for row in 0..((area.height() / stride).ceil() as usize).min(20) {
        for col in 0..count {
            let at = area.min + vec2(col as f32 * (width + gap), row as f32 * stride);
            let art = Rect::from_min_size(at, vec2(width, width));
            ui.painter().rect_filled(art, preset.app.thumb_radius, theme::glass(0.08));
            let text = if grid { art.left_bottom() + vec2(0., 12.) } else { art.right_top() + vec2(12., 6.) };
            let len = if grid { width } else { (area.width() - 64.).clamp(32., 420.) };
            for (y, ratio) in [(0., 0.78), (20., 0.49)] {
                ui.painter().rect_filled(Rect::from_min_size(text + vec2(0., y), vec2(len * ratio, 11.)), 4, theme::glass(0.10));
            }
        }
    }
}

fn overview(ui: &mut Ui, app: &mut App, b: &mut Browser) {
    let preset = crate::preset::active();
    if let Some(d) = preset.design.filter(|d| d.layout == "inspector cards") {
        let c = d.colors();
        let area = ui.available_rect_before_wrap().with_max_y(ui.cursor().top() + 112.);
        let mut mesh = egui::Mesh::default();
        for (point, color) in [
            (area.left_top(), c.selected), (area.right_top(), c.panel),
            (area.left_bottom(), c.canvas), (area.right_bottom(), c.canvas),
        ] {
            mesh.colored_vertex(point, color);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(2, 1, 3);
        ui.painter().add(mesh);
    }
    ui.horizontal_wrapped(|ui| {
        let enter = field(ui, &mut b.filter, crate::tr!("sp-lookup"));
        let link = b.filter.trim();
        let pasted = link.contains("://") || link.starts_with("spotify:") || link.len() == 22;
        let destination = external_item(link);
        let label = if destination.is_some() {
            crate::tr!("yt-spotify-open")
        } else {
            crate::tr!("sp-load")
        };
        let click = ui
            .add_enabled_ui(pasted, |ui| {
                widgets::pill(ui, label, Some(icon::LINK), true).clicked()
            })
            .inner;
        if let Some(link) = destination {
            b.error = None;
            if click || enter {
                open_player(app, ui, &link);
            }
        } else if pasted && (click || enter) {
            match Source::parse(&b.filter) {
                Ok(source) => b.open(app, source),
                Err(e) => b.error = Some(e.to_string()),
            }
        } else if !pasted {
            b.error = None;
        }
    });
    if let Some(err) = &b.error {
        ui.label(err);
    }
    ui.add_space(16.);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(if b.library {
                crate::tr!("sp-library")
            } else {
                crate::tr!("sp-featured")
            })
            .font(theme::bold(23.)),
        );
        if widgets::pill(ui, crate::tr!("nav-refresh"), None, false).clicked() {
            if b.library {
                app.transfer.load_account(&app.backend);
            } else {
                b.featured = None;
                ui.ctx().request_repaint();
            }
        }
        if !b.library
            && widgets::pill(ui, crate::tr!("sp-library"), Some(icon::LIBRARY), false).clicked()
        {
            b.go(true);
        }
    });
    ui.add_space(12.);
    let transfer = app.transfer.clone();
    let account = transfer.account.lock().unwrap();
    let entries = if b.library {
        match &*account {
            Account::SignedIn { library, .. } => library,
            Account::Loading | Account::Unknown => {
                placeholders(ui, true);
                return;
            }
            Account::SignedOut | Account::Failed(_) => {
                if let Account::Failed(e) = &*account {
                    ui.label(e);
                }
                drop(account);
                ui.label(crate::tr!("sp-library-hint"));
                if widgets::pill(ui, crate::tr!("transfer-sign-in-spotify"), None, true).clicked() {
                    app.start_spotify_sign_in(ui.ctx());
                }
                return;
            }
        }
    } else if let Some(rows) = &b.featured {
        if rows.is_empty() {
            ui.label(crate::tr!("sp-catalog-error"));
            return;
        }
        rows
    } else {
        placeholders(ui, true);
        return;
    };
    let filter = b.filter.trim().to_lowercase();
    let mut pick = None;
    let width = ui.available_width();
    let gap = preset.design.map_or(16., |d| d.gap);
    let pad = preset.design.map_or(5., |d| d.inset);
    // Fit the owner and title under the first visible row on short windows.
    let (_, w) = playlist_grid(width, ui.available_height(), gap);
    egui::ScrollArea::vertical()
        .id_salt(("sp-grid", b.library, &filter))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap + 4.);
            ui.horizontal_wrapped(|ui| {
                let mut count = 0;
                for entry in entries.iter().filter(|e| {
                    filter.is_empty()
                        || e.name.to_lowercase().contains(&filter)
                        || e.owner.to_lowercase().contains(&filter)
                }) {
                    count += 1;
                    let (rect, r) = ui.allocate_exact_size(vec2(w, w + 60.), Sense::click());
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let r = widgets::named(r, &entry.name)
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    selection(ui, &r, rect);
                    let art = Rect::from_min_size(rect.min + vec2(pad, pad), vec2(w - 2. * pad, w - 2. * pad));
                    if entry.art.is_some() {
                        widgets::paint_cover(ui, art, &spotify_thumbs(&entry.art), preset.app.thumb_radius, 1.);
                    } else if matches!(entry.source, Source::Liked) {
                        ui.painter()
                            .rect_filled(art, 7, Color32::from_rgb(83, 58, 192));
                        widgets::icon_at(ui, art.center(), icon::HEART, w * 0.34, Color32::WHITE);
                    } else {
                        // A missing cover is not a Liked Songs collection.
                        ui.painter().rect_filled(art, preset.app.thumb_radius, theme::glass(0.08));
                        widgets::icon_at(ui, art.center(), icon::MUSIC, w * 0.32, theme::text_dim());
                    }
                    let at = art.left_bottom() + vec2(0., 10.);
                    widgets::text_at(
                        ui,
                        at,
                        &entry.name,
                        theme::semibold(15.),
                        theme::text(),
                        art.width(),
                    );
                    let sub = entry.count.map_or_else(
                        || {
                            if entry.owner.is_empty() {
                                "Spotify".to_owned()
                            } else {
                                entry.owner.clone()
                            }
                        },
                        |c| crate::tr!("sp-track-count", count = c.to_string()),
                    );
                    widgets::text_at(
                        ui,
                        at + vec2(0., 21.),
                        &sub,
                        theme::regular(13.),
                        theme::text_dim(),
                        art.width(),
                    );
                    if r.clicked() {
                        pick = Some(entry.source.clone());
                    }
                }
                if count == 0 {
                    ui.label(crate::tr!("sp-no-results"));
                }
            });
        });
    drop(account);
    if let Some(source) = pick {
        b.open(app, source);
    }
}

fn details(ui: &mut Ui, app: &mut App, b: &mut Browser, source: Source) {
    if b.loading.is_some() || b.interrupted {
        placeholders(ui, false);
        return;
    }
    let Some(playlist) = &b.tracks else {
        ui.label(crate::tr!("sp-list-error"));
        if widgets::pill(ui, crate::tr!("ui-try-again"), None, true).clicked() {
            b.load(app, source);
        }
        return;
    };
    let preset = crate::preset::active();
    let layout = preset.design.map_or("", |d| d.layout);
    let inset = preset.design.map_or(6., |d| d.inset);
    let art_size = if layout == "album ledger" && ui.available_height() > 420. { 116. } else { 86. };
    ui.horizontal(|ui| {
        if playlist.art.is_some() {
            let (r, _) = ui.allocate_exact_size(vec2(art_size, art_size), Sense::hover());
            widgets::paint_cover(ui, r, &spotify_thumbs(&playlist.art), preset.app.thumb_radius, 1.);
        }
        ui.vertical(|ui| {
            ui.label(RichText::new(&playlist.name).font(theme::bold(26.)));
            ui.label(crate::tr!(
                "sp-track-count",
                count = playlist.tracks.len().to_string()
            ));
            ui.label(RichText::new(crate::tr!("sp-external")).color(theme::text_dim()));
        });
    });
    if playlist.skipped > 0 {
        let count = playlist.skipped.to_string();
        ui.label(crate::tr!("sp-skipped", count = count));
    }
    ui.add_space(12.);
    field(ui, &mut b.find, crate::tr!("sp-find-track"));
    ui.add_space(12.);
    let q = b.find.trim().to_lowercase();
    let rows: Vec<_> = playlist
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            q.is_empty()
                || t.name.to_lowercase().contains(&q)
                || t.artists.iter().any(|a| a.to_lowercase().contains(&q))
        })
        .collect();
    if rows.is_empty() {
        ui.label(if q.is_empty() {
            crate::tr!("sp-empty")
        } else {
            crate::tr!("sp-no-results")
        });
    }
    let row_height = 44. + inset * 2.;
    egui::ScrollArea::vertical()
        .id_salt(("sp-tracks", source.key(), &q))
        .auto_shrink(false)
        .show_rows(ui, row_height, rows.len(), |ui, range| {
            for &(i, t) in &rows[range] {
                let target = t.uri.as_deref().and_then(track_url);
                let (rect, r) = ui.allocate_exact_size(
                    vec2(ui.available_width(), row_height),
                    if target.is_some() {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                selection(ui, &r, rect);
                let at = rect.left_top() + vec2(inset - 6., inset - 6.);
                widgets::text_at(
                    ui,
                    at + vec2(7., 20.),
                    &(i + 1).to_string(),
                    theme::regular(13.),
                    theme::text_dim(),
                    36.,
                );
                if t.art.is_some() {
                    widgets::paint_cover(
                        ui,
                        Rect::from_min_size(at + vec2(46., 6.), vec2(44., 44.)),
                        &spotify_thumbs(&t.art),
                        preset.app.thumb_radius.min(12.),
                        1.,
                    );
                }
                let w = (rect.right() - at.x - 205.).max(34.);
                let split = layout == "split console" && w > 360.;
                let title_width = if split { w * 0.55 - 12. } else { w };
                widgets::text_at(
                    ui,
                    at + vec2(104., if split { 18. } else { 8. }),
                    &t.name,
                    theme::semibold(15.),
                    theme::text(),
                    title_width,
                );
                widgets::text_at(
                    ui,
                    at + if split { vec2(104. + w * 0.55, 20.) } else { vec2(104., 30.) },
                    &t.artist_line(),
                    theme::regular(13.),
                    theme::text_dim(),
                    if split { w * 0.45 } else { w },
                );
                if let Some(d) = t.duration {
                    widgets::text_at(
                        ui,
                        pos2(rect.right() - 95., at.y + 20.),
                        &super::yt_player::fmt_time(d),
                        theme::regular(13.),
                        theme::text_dim(),
                        56.,
                    );
                }
                if let Some(link) = target {
                    widgets::icon_at(
                        ui,
                        rect.right_center() - vec2(21., 0.),
                        icon::LINK,
                        16.,
                        theme::text_dim(),
                    );
                    let r = widgets::named(r, &t.name)
                        .on_hover_text(crate::tr!("sp-track-link"))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if r.clicked() {
                        open_player(app, ui, &link);
                    }
                } else if t.local {
                    r.on_hover_text(crate::tr!("sp-local"));
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_playlist_row_fits_the_short_window_across_designs() {
        for preset in crate::preset::catalog(Service::Spotify) {
            let gap = preset.design.unwrap().gap;
            for (width, height) in [(640., 216.), (1080., 510.), (1600., 680.)] {
                let (n, w) = playlist_grid(width, height, gap);
                assert!(n >= 3);
                assert!(n as f32 * (w + gap) <= width);
                assert!(w + 56. <= height);
            }
        }
    }

    #[test]
    fn spotify_destinations_keep_item_identity_and_drop_tracking() {
        let id = FEATURED[0];
        for kind in ["track", "album", "show", "artist", "audiobook", "episode"] {
            let url = format!("https://open.spotify.com/{kind}/{id}");
            assert_eq!(
                external_item(&format!("spotify:{kind}:{id}")).as_ref(),
                Some(&url)
            );
            assert_eq!(
                external_item(&format!("{url}?si=test")).as_ref(),
                Some(&url)
            );
        }
        assert_eq!(
            external_item(&format!("https://example.com/track/{id}")),
            None
        );
        assert_eq!(external_item(&format!("spotify:playlist:{id}")), None);
        assert_eq!(external_item("spotify:track:bad"), None);
        assert_eq!(plans_url("in"), "https://www.spotify.com/in-en/premium/");
        assert_eq!(plans_url(""), "https://www.spotify.com/premium/");
    }
    #[test]
    fn navigation_restores_filters_but_new_destination_drops_forward() {
        let mut b = Browser { filter: "Jazz".into(), ..Default::default() };
        b.go(true);
        b.filter = "Saved".into();
        b.remember();
        b.selection = Some(Source::Liked);
        b.find = "Piano".into();
        assert!(b.back());
        assert_eq!(b.filter, "Saved");
        assert!(b.back());
        assert_eq!(b.filter, "Jazz");
        assert!(!b.back());
        b.forward();
        b.forward();
        assert_eq!(b.find, "Piano");
        assert!(b.interrupted);
        assert!(b.back());
        b.go(false);
        b.forward();
        assert!(!b.library);
        assert!(b.selection.is_none());
    }

    #[test]
    fn hidden_playlist_cancels_worker_and_preserves_route() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut browser = Browser {
            selection: Some(Source::Liked),
            loading: Some(rx),
            find: "piano".into(),
            ..Default::default()
        };
        let mut read = std::pin::pin!(page_read(tx, std::future::pending()));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(read.as_mut().poll(&mut cx).is_pending());
        browser.suspend();
        browser.suspend();
        assert_eq!(read.as_mut().poll(&mut cx), std::task::Poll::Ready(false));
        assert!(browser.interrupted);
        assert_eq!(browser.find, "piano");
        assert_eq!(browser.selection, Some(Source::Liked));
        assert!(browser.back());
        assert!(!browser.interrupted);
    }

    #[test]
    fn playlist_links_round_trip_and_tracks_never_open_local_or_external_uris() {
        for id in FEATURED {
            let s = Source::Playlist(id.into());
            assert_eq!(Source::parse(&url(&s)).unwrap(), s);
        }
        assert!(track_url("spotify:local:title").is_none());
        assert!(track_url("https://example.com").is_none());
        assert!(track_url("spotify:track:37i9dQZF1DXcBWIGoYBM5M").is_some());
    }
}
