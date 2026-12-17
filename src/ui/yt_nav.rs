//! Navigation and pending requests belong to the video service, independently
//! of the Music queue, navigation stack and search results.

use crate::yt::{Slot, Ticket};

#[derive(Default)]
pub(super) struct Requests {
    sequence: u64,
    pending: std::collections::HashMap<Slot, Pending>,
}

struct Pending {
    ticket: Ticket,
    worker: Option<tokio::task::AbortHandle>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(worker) = &self.worker {
            worker.abort();
        }
    }
}

impl Requests {
    pub(super) fn start(&mut self, slot: Slot, service: u64, account: u64) -> Ticket {
        self.sequence += 1;
        let ticket = Ticket {
            slot,
            service,
            account,
            sequence: self.sequence,
        };
        self.pending.insert(slot, Pending { ticket, worker: None });
        ticket
    }

    pub(super) fn attach(&mut self, ticket: Ticket, handle: tokio::task::AbortHandle) {
        if ticket.slot.survives_switch() {
            return;
        }
        if let Some(entry) = self.pending.get_mut(&ticket.slot)
            && entry.ticket == ticket
        {
            entry.worker = Some(handle);
        } else {
            handle.abort();
        }
    }

    pub(super) fn accept(&mut self, ticket: Ticket, service: u64, account: u64) -> bool {
        if (ticket.service != service && !ticket.slot.survives_switch())
            || ticket.account != account
            || self.pending.get(&ticket.slot).map(|p| p.ticket) != Some(ticket)
        {
            return false;
        }
        self.pending.remove(&ticket.slot);
        true
    }

    // Comment reads and submitted drafts still belong to the retained
    // Watch route. Navigation and account reset invalidate all lanes.
    pub(super) fn suspend(&mut self) {
        self.pending.retain(|slot, _| slot.survives_switch());
    }

    pub(super) fn cancel(&mut self) {
        self.pending.clear();
    }

    pub(super) fn cancel_slot(&mut self, slot: Slot) {
        self.pending.remove(&slot);
    }

    pub(super) fn waiting(&self, slot: Slot) -> bool {
        self.pending.contains_key(&slot)
    }
}

#[derive(Default, PartialEq, Debug, Clone)]
pub(super) enum Route {
    #[default]
    Home,
    Search(crate::yt::SearchQuery),
    Watch(String),
    Shorts,
    Short(String),
    History,
    Browse(crate::yt::Section),
}

impl Route {
    pub(super) fn video(item: &crate::yt::VideoItem) -> Self {
        if item.short {
            Self::Short(item.id.clone())
        } else {
            Self::Watch(item.id.clone())
        }
    }

    pub(super) fn search(query: &str) -> (Self, f64) {
        if let Some(crate::link::Link::Page(target)) = crate::link::parse(query) {
            use crate::{model::Target, yt::Section};
            match target {
                Target::Artist(id) => return (Self::Browse(Section::Channel(id)), 0.0),
                Target::Playlist(id) => return (Self::Browse(Section::Playlist(id)), 0.0),
                _ => {}
            }
        }
        if let Some(crate::link::Link::Song { id, start, .. }) = crate::link::parse(query) {
            let path = query.split(['?', '#']).next().unwrap_or_default();
            let route = if path.contains("/shorts/") {
                Self::Short(id)
            } else {
                Self::Watch(id)
            };
            (route, f64::from(start.unwrap_or_default()))
        } else {
            (Self::Search(query.into()), 0.0)
        }
    }

    pub(super) fn shorts(&self) -> bool {
        matches!(self, Self::Shorts | Self::Short(_))
    }

    // A failed replacement needs an explicit Retry, even if metadata never arrived.
    pub(super) fn reload_watch(&self, loaded: bool, failed: bool) -> bool {
        matches!(self, Self::Watch(_) | Self::Short(_)) && !loaded && !failed
    }

    pub(super) fn interrupted_search(&self, loaded: Option<&crate::yt::SearchQuery>) -> Option<&crate::yt::SearchQuery> {
        match self {
            Self::Search(query) if loaded != Some(query) => Some(query),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Navigation {
    pub current: Route,
    back: Vec<Route>,
    forward: Vec<Route>,
    /// Only terms submitted in this window. Cleared on account change.
    pub(super) recent: Vec<String>,
}

impl Navigation {
    // Changing the active Short replaces the current entry. Back returns
    // to the source page even after scrolling through several videos.
    pub(super) fn reel(&mut self, id: String) {
        self.current = Route::Short(id);
        self.forward.clear();
    }

    fn visit(&mut self, route: Route) {
        if let Route::Search(q) = &route
            && q.params.is_none()
            && q.chip.is_none()
            && !q.text.trim().is_empty()
        {
            self.recent.retain(|s| !s.eq_ignore_ascii_case(&q.text));
            self.recent.insert(0, q.text.clone());
            self.recent.truncate(10);
        }
        if self.current != route {
            self.back.push(std::mem::replace(&mut self.current, route));
            self.forward.clear();
        }
    }

    fn step(&mut self, forward: bool) -> bool {
        let (from, to) = if forward {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        let Some(destination) = from.pop() else {
            return false;
        };
        to.push(std::mem::replace(&mut self.current, destination));
        true
    }
}

use super::{App, pages};
use crate::backend::Req;

impl App {
    pub(super) fn yt_rate(&mut self, ctx: &egui::Context, choice: crate::ytm::SongRating) {
        if !self.logged_in {
            self.start_sign_in(ctx);
            return;
        }
        if !self.yt_requests.waiting(Slot::Rating)
            && let Some(w) = &self.yt_watch
        {
            let target = if w.rating == Some(choice) {
                crate::ytm::SongRating::Indifferent
            } else {
                choice
            };
            self.yt_request(Req::YtRating(w.video_id.clone(), target));
        }
    }

    pub(super) fn yt_request(&mut self, req: Req) {
        let slot = match req {
            Req::YtMore(_) => Slot::More,
            Req::YtShelf(_) => Slot::Shelf,
            Req::YtSuggest(_) => Slot::Suggestions,
            Req::YtWatch(_) => Slot::Watch,
            Req::YtRating(..) => Slot::Rating,
            Req::YtPost { lane, .. } | Req::YtComments { lane, .. } => Slot::Comments(lane),
            Req::YtVideoStream(..) | Req::YtHdStream { .. } => Slot::Stream,
            Req::YtHome(_) | Req::YtBrowse(_) | Req::YtSearch(_) | Req::YtShorts(_) => Slot::Feed,
            _ => unreachable!("unexpected video request"),
        };
        let t = self
            .yt_requests
            .start(slot, self.service_gen, self.backend.api().epoch());
        let handle = self.backend.request_youtube(req, t);
        self.yt_requests.attach(t, handle);
    }

    pub(super) fn yt_visit(&mut self, route: Route) {
        let route = if route == Route::History {
            Route::Browse(crate::yt::Section::History)
        } else {
            route
        };
        if route == Route::Home {
            self.yt_topic = None;
        }
        let refresh = self.yt_nav.current == route || route == Route::Home;
        self.yt_nav.visit(route);
        self.yt_enter(refresh);
    }

    pub(super) fn yt_step(&mut self, forward: bool) {
        if self.yt_nav.step(forward) {
            self.yt_enter(false);
        }
    }

    pub(super) fn yt_watch_id(&self) -> Option<&str> {
        match &self.yt_nav.current {
            Route::Watch(id) | Route::Short(id) => Some(id),
            _ => None,
        }
    }

    pub(super) fn yt_take_audio(&mut self) {
        let music = crate::service::Service::YouTubeMusic.index();
        self.profiles[music].volume = Some(self.audio.own_volume());
        self.resume_at = Some(self.audio.status.position());
        self.resume_counts = false;
        self.clear_staged();
        self.resume_on_open_pending = false;
        self.offline_play_pending = None;
        self.audio.send(crate::audio::AudioCmd::Pause);
        pages::yt_stop(self);
        if let Some(v) = self.profiles[crate::service::Service::YouTube.index()].volume {
            self.audio.set_volume(v);
        }
    }

    pub(super) fn yt_enter(&mut self, refresh: bool) {
        let opening = self.yt_watch_id().is_some();
        let keep = self.yt_active()
            && self.yt_controls.started
            && self.yt_preferences.pip_back
            && !self.yt_requests.waiting(Slot::Stream)
            && self.yt_watch.as_ref().is_some_and(|w| {
                !opening || (!refresh && self.yt_watch_id() == Some(w.video_id.as_str()))
            });
        if keep && opening {
            self.yt_requests.cancel();
            self.yt_comments = Default::default();
            self.yt_failed = None;
            self.yt_preview = Default::default();
            self.yt_browse = None;
            return;
        }
        if opening {
            self.yt_history_play = HistoryPlay::default();
        }
        if opening && !self.yt_active() && self.current().is_some() && self.resume_at.is_none() {
            self.yt_take_audio();
        } else if !keep && (self.yt_active() || opening) {
            pages::yt_stop(self);
        }
        self.yt_preview = Default::default();
        self.yt_load_started = None;
        self.yt_requests.cancel();
        if !keep {
            self.yt_controls.reset();
            self.yt_watch = None;
        }
        self.yt_reel.clear_pending();
        self.yt_comments = Default::default();
        self.yt_browse = None;
        self.yt_initial_position = 0.0;
        self.yt_failed = None;
        self.settings_open = false;
        self.suggest_due = None;
        self.suggestions = Default::default();
        self.suggest_sel = None;
        self.autoscroll.cancel();
        match self.yt_nav.current.clone() {
            Route::Watch(id) | Route::Short(id) => {
                if super::dev::isolated_fixture("YTM_TEST_WATCH_OFFLINE") {
                    self.tour_offline_watch();
                    return;
                }
                self.yt_request(Req::YtWatch(id.clone()));
                // Metadata and playback are independent requests. The CPU engine
                // starts after the caller has supplied any chapter offset.
                #[cfg(feature = "mpv-hw")]
                if self.yt_mpv.is_some() {
                    self.yt_start(id);
                }
            }
            Route::Browse(section) => {
                if section == crate::yt::Section::Downloads {
                    self.yt_files = crate::yt::downloads_list(self.backend.data_dir());
                }
                if !matches!(
                    section,
                    crate::yt::Section::Channel(_) | crate::yt::Section::Playlist(_)
                ) {
                    self.search_text.clear();
                }
            }
            Route::Search(q) => {
                self.search_text.clone_from(&q.text);
                if refresh || self.yt_search.as_ref().is_none_or(|page| page.query != q) {
                    self.yt_request(Req::YtSearch(q));
                }
            }
            route => {
                self.search_text.clear();
                if refresh && route == Route::Home {
                    self.yt_home_epoch = self.yt_home_epoch.wrapping_add(1);
                    self.yt_previous_home = self
                        .yt_home
                        .take()
                        .into_iter()
                        .flat_map(|f| f.items)
                        .filter(|v| !v.short)
                        .take(6)
                        .map(|v| v.id)
                        .collect();
                }
                if refresh && route == Route::Shorts {
                    self.yt_shorts = None;
                    self.yt_reel_pager = Default::default();
                }
            }
        }
    }

    pub(super) fn yt_history_tick(&mut self, now: f64) {
        if !self.yt_preferences.report_plays
            || !self.logged_in
            || !self.yt_controls.started
            || self.yt_controls.paused
            || !self.yt_active()
        {
            self.yt_history_play.last = None;
            return;
        }
        let (pos, _) = self.yt_clock();
        if self.yt_history_play.advance(now, pos)
            && let Some(id) = self
                .yt_watch_id()
                .or_else(|| self.yt_watch.as_ref().map(|w| w.video_id.as_str()))
        {
            self.backend.report_video_play(id.to_owned());
        }
    }

    pub(super) fn yt_record_start(&mut self) {
        self.yt_controls.started = true;
    }

    pub(super) fn yt_restore(&mut self) {
        if self.service != crate::service::Service::YouTube {
            self.switch_service(crate::service::Service::YouTube);
        }
        if self.yt_watch_id().is_none()
            && let Some(w) = &self.yt_watch
        {
            let id = w.video_id.clone();
            let route = if self.yt_floating_short {
                Route::Short(id)
            } else {
                Route::Watch(id)
            };
            self.yt_visit(route);
        }
    }

    pub(super) fn yt_ended(&mut self) {
        self.yt_initial_position = 0.0;
        if self.service != crate::service::Service::YouTube || self.yt_watch_id().is_none() {
            pages::yt_stop(self);
        } else if let Route::Short(id) = self.yt_nav.current.clone() {
            pages::yt_stop(self);
            self.yt_start(id);
        } else if self.yt_autoplay
            && let Some(next) = self.yt_watch.as_ref().and_then(|p| p.up_next.first())
        {
            self.yt_visit(Route::video(next));
        } else {
            pages::yt_stop(self);
        }
    }

    pub(super) fn yt_reset_account(&mut self) {
        if self.yt_active() {
            pages::yt_stop(self);
        }
        if self.service == crate::service::Service::YouTube {
            self.search_text.clear();
        }
        self.yt_requests.cancel();
        self.yt_nav = Navigation::default();
        self.yt_history_play = HistoryPlay::default();
        self.yt_browse = None;
        self.yt_reel = Default::default();
        self.yt_comments = Default::default();
        self.yt_home = None;
        self.yt_topic = None;
        self.yt_topics.clear();
        self.yt_shorts = None;
        self.yt_reel_pager = Default::default();
        self.yt_search = None;
        self.yt_watch = None;
        self.yt_failed = None;
        self.service_queries[crate::service::Service::YouTube.index()].clear();
        self.yt_previous_home.clear();
    }
}

// A quality change, a loop or restoring the same player is not a new play.
// Measure real clock movement. Seeking, buffering and hovering do not count.
#[derive(Default)]
pub(super) struct HistoryPlay {
    last: Option<(f64, f32)>,
    watched: f64,
    sent: bool,
}

impl HistoryPlay {
    fn advance(&mut self, now: f64, position: f32) -> bool {
        let Some((time, pos)) = self.last.replace((now, position)) else {
            return false;
        };
        let dt = now - time;
        let delta = f64::from(position - pos);
        if !self.sent && (0.0..=1.0).contains(&dt) && delta > 0.0 && delta <= dt * 2.0 + 0.25 {
            self.watched += dt.min(delta * 2.0);
            if self.watched >= 2.0 {
                self.sent = true;
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_waits_for_real_playback_and_reports_once() {
        let mut play = HistoryPlay::default();
        for (time, position) in [(1., 0.), (2., 100.), (3., 100.), (4., 101.), (5., 15.)] {
            assert!(!play.advance(time, position));
        }
        assert!(play.advance(6., 16.));
        assert!(!play.advance(7., 17.));
        assert!(!play.advance(8., 18.));
    }

    #[test]
    fn recent_searches_exclude_filters_links_and_duplicate_terms() {
        let mut nav = Navigation::default();
        nav.visit(Route::Search("ambient".into()));
        nav.visit(Route::Watch("video".into()));
        nav.visit(Route::Search("Jazz".into()));
        nav.visit(Route::Search(crate::yt::SearchQuery {
            chip: Some("t".into()),
            .."other".into()
        }));
        nav.visit(Route::Search("Ambient".into()));
        assert_eq!(nav.recent, ["Ambient", "Jazz"]);
    }

    #[test]
    fn back_from_watch_restores_search_and_forward_keeps_the_id() {
        let mut nav = Navigation::default();
        let results = Route::Search("nature".into());
        nav.visit(results.clone());
        nav.visit(Route::Watch("video".into()));
        assert!(nav.step(false));
        assert_eq!(nav.current, results);
        assert!(nav.step(true));
        assert_eq!(nav.current, Route::Watch("video".into()));
    }

    #[test]
    fn returning_to_failed_watch_does_not_steal_resumed_music() {
        for route in [Route::Watch("video".into()), Route::Short("short".into())] {
            assert!(!route.reload_watch(false, true));
            assert!(!route.reload_watch(true, false));
            assert!(route.reload_watch(false, false));
        }
        assert!(!Route::Home.reload_watch(false, false));
    }

    #[test]
    fn interrupted_search_uses_the_submitted_filter_on_return() {
        let submitted = crate::yt::SearchQuery {
            text: "recordings".into(),
            params: Some("filter".into()),
            chip: None,
        };
        let route = Route::Search(submitted.clone());
        let draft = "recordings from 1960".into();
        assert_eq!(route.interrupted_search(None), Some(&submitted));
        assert_eq!(route.interrupted_search(Some(&draft)), Some(&submitted));
        assert_eq!(route.interrupted_search(Some(&submitted)), None);
        assert_eq!(Route::Home.interrupted_search(None), None);
    }

    #[test]
    fn a_related_short_uses_the_vertical_viewer() {
        let mut item = crate::yt::VideoItem {
            id: "short".into(),
            short: true,
            ..Default::default()
        };
        assert_eq!(Route::video(&item), Route::Short("short".into()));
        item.short = false;
        assert_eq!(Route::video(&item), Route::Watch("short".into()));
    }

    #[test]
    fn video_links_keep_their_surface_and_timestamp() {
        assert_eq!(
            Route::search("https://youtube.com/shorts/hhphQ8EyYG0"),
            (Route::Short("hhphQ8EyYG0".into()), 0.0)
        );
        assert_eq!(
            Route::search("https://youtu.be/hhphQ8EyYG0?t=1m5s"),
            (Route::Watch("hhphQ8EyYG0".into()), 65.0)
        );
        assert_eq!(
            Route::search("my #shorts"),
            (Route::Search("my #shorts".into()), 0.0)
        );
    }

    #[test]
    fn one_back_leaves_the_reel_even_after_advancing() {
        let mut nav = Navigation::default();
        nav.visit(Route::Shorts);
        nav.reel("a".into());
        nav.reel("b".into());
        assert!(nav.step(false));
        assert_eq!(nav.current, Route::Home);
        assert!(nav.step(true));
        assert_eq!(nav.current, Route::Short("b".into()));
    }

    #[test]
    fn repeated_open_drops_an_older_reply_even_for_the_same_video() {
        let mut requests = Requests::default();
        let first = requests.start(Slot::Watch, 3, 1);
        let last = requests.start(Slot::Watch, 3, 1);
        assert!(!requests.accept(first, 3, 1));
        assert!(requests.accept(last, 3, 1));
        assert!(!requests.accept(last, 3, 1));
    }

    #[test]
    fn hidden_comment_tickets_survive_only_the_same_route_and_account() {
        let mut requests = Requests::default();
        let comment = requests.start(Slot::Comments(1), 2, 7);
        let rating = requests.start(Slot::Rating, 2, 7);
        let preview = requests.start(Slot::Preview, 2, 7);
        requests.suspend();
        assert!(!requests.accept(preview, 2, 7));
        assert!(!requests.accept(rating, 3, 8));
        assert!(requests.accept(rating, 4, 7));
        assert!(!requests.accept(comment, 3, 8));
        assert!(requests.accept(comment, 4, 7));
        assert!(!requests.accept(comment, 4, 7));
        let stale = requests.start(Slot::Comments(1), 4, 7);
        requests.cancel();
        let current = requests.start(Slot::Comments(1), 4, 7);
        assert!(!requests.accept(stale, 4, 7));
        assert!(requests.accept(current, 4, 7));
    }

    #[tokio::test]
    async fn hidden_reads_stop_at_the_worker_and_posts_finish() {
        let mut requests = Requests::default();
        let preview = requests.start(Slot::Preview, 2, 7);
        let read = tokio::spawn(std::future::pending::<()>());
        requests.attach(preview, read.abort_handle());
        let comment = requests.start(Slot::Comments(2), 2, 7);
        let (tx, rx) = tokio::sync::oneshot::channel::<u8>();
        let write = tokio::spawn(rx);
        requests.attach(comment, write.abort_handle());
        requests.suspend();
        tokio::task::yield_now().await;
        assert!(read.is_finished());
        assert!(read.await.unwrap_err().is_cancelled());
        tx.send(42).unwrap();
        assert_eq!(write.await.unwrap().unwrap(), 42);
        assert!(requests.accept(comment, 4, 7));
        for mode in 0..3 {
            let ticket = requests.start(Slot::Feed, 4, 7);
            let task = tokio::spawn(std::future::pending::<()>());
            requests.attach(ticket, task.abort_handle());
            match mode {
                0 => { requests.start(Slot::Feed, 4, 7); }
                1 => requests.cancel(),
                _ => drop(std::mem::take(&mut requests)),
            }
            tokio::task::yield_now().await;
            assert!(task.is_finished());
            assert!(task.await.unwrap_err().is_cancelled());
        }
    }

    #[test]
    fn service_channel_and_back_cancel_pending_playback() {
        let mut requests = Requests::default();
        let stream = requests.start(Slot::Stream, 3, 1);
        assert!(!requests.accept(stream, 5, 1));
        assert!(!requests.accept(stream, 3, 2));
        let new_stream = requests.start(Slot::Stream, 5, 2);
        requests.cancel();
        assert!(!requests.accept(new_stream, 5, 2));
    }

    #[test]
    fn suggestions_never_displace_a_pending_watch() {
        let mut requests = Requests::default();
        let watch = requests.start(Slot::Watch, 1, 1);
        let suggestion = requests.start(Slot::Suggestions, 1, 1);
        assert!(requests.accept(suggestion, 1, 1));
        assert!(requests.accept(watch, 1, 1));
    }

    #[test]
    fn back_restores_filtered_search_and_forward_preserves_video_order() {
        let mut nav = Navigation::default();
        let search = Route::Search(crate::yt::SearchQuery {
            chip: Some("shorts".into()),
            .."rust".into()
        });
        nav.visit(search.clone());
        nav.visit(Route::Watch("one".into()));
        nav.visit(Route::Watch("two".into()));
        assert!(nav.step(false));
        assert_eq!(nav.current, Route::Watch("one".into()));
        assert!(nav.step(false));
        assert_eq!(nav.current, search);
        assert!(nav.step(true));
        assert_eq!(nav.current, Route::Watch("one".into()));
        nav.visit(Route::History);
        assert!(!nav.step(true));
    }
}
