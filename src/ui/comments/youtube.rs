//! Video comments share the entity parser with Music. No Music selection,
//! draft, network request or global panel state is involved.
use super::{App, Load, Node, Req, State, apply_page, widgets};
use crate::theme;
use egui::{Color32, Rect, RichText, Sense, Ui, pos2, vec2};
use std::collections::HashMap;

#[derive(Default)]
pub(in crate::ui) struct Panel {
    state: State,
    pending: HashMap<u64, String>,
    sequence: u64,
    pub(in crate::ui) open: bool,
}

impl Panel {
    fn load(&mut self, tag: String, token: String) -> Option<Req> {
        if !self.state.pending.insert(tag.clone()) {
            return None;
        }
        self.state.failed.remove(&tag);
        self.sequence += 1;
        self.pending.insert(self.sequence, tag);
        Some(Req::YtComments {
            lane: self.sequence,
            token,
        })
    }

    pub(in crate::ui) fn receive(&mut self, lane: u64, page: Option<serde_json::Value>) {
        if let Some(tag) = self.pending.remove(&lane) {
            if self.state.sorting.as_ref() == Some(&tag) && page.is_none() {
                self.state.newest = !self.state.newest;
            }
            if tag == "posted" || tag.starts_with("replied:") {
                let action = if tag == "posted" {
                    "createCommentAction"
                } else {
                    "createCommentReplyAction"
                };
                if !page.as_ref().is_some_and(|v| {
                    v["actions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|a| a[action]["contents"].is_object())
                }) {
                    self.state.sending = false;
                    self.state.note = Some(crate::tr!("yt-unconfirmed").into());
                    return;
                }
            }
            apply_page(&mut self.state, &tag, page);
        }
    }
}

enum Input {
    Reply(Option<String>),
    Post(String, Option<String>),
    Channel(String),
    Sort(bool),
    Toggle(String, String),
    Fetch(String),
}

fn compose(
    ui: &mut Ui,
    text: &mut String,
    params: &str,
    thread: Option<&str>,
    input: &mut Option<Input>,
) {
    let hint = if thread.is_some() {
        crate::tr!("comment-new-reply")
    } else {
        crate::tr!("comment-new")
    };
    let edit = ui.add(
        egui::TextEdit::multiline(text)
            .id_salt(("yt-draft", thread))
            .desired_rows(2)
            .desired_width(ui.available_width())
            .hint_text(hint),
    );
    if edit.gained_focus() {
        edit.scroll_to_me(Some(egui::Align::Center));
    }
    ui.horizontal_wrapped(|ui| {
        if thread.is_some() && ui.button(crate::tr!("ui-cancel")).clicked() {
            *input = Some(Input::Reply(None));
        }
        if ui
            .add_enabled(
                !text.trim().is_empty(),
                egui::Button::new(crate::tr!("yt-public-comment")),
            )
            .clicked()
        {
            *input = Some(Input::Post(params.to_owned(), thread.map(str::to_owned)));
        }
    });
    ui.add_space(8.0);
}

fn rows(
    ui: &mut Ui,
    state: &State,
    list: &[Node],
    input: &mut Option<Input>,
    reply: &mut String,
    signed: bool,
) {
    for node in list {
        match node {
            Node::Comment(c, depth) => {
                let side = if *depth == 0 { 40.0 } else { 26.0 };
                let gap = if *depth == 0 { 16.0 } else { 8.0 };
                // Expanded threads and the active editor can change height at
                // any time. Only reuse measured, collapsed comment geometry.
                let stable = !state.open.contains(&c.id) && state.reply_to.as_ref() != Some(&c.id);
                let key = ui.scope_id().with((
                    "comment-height",
                    &c.id,
                    *depth,
                    signed,
                    ui.available_width().to_bits(),
                ));
                if stable
                    && let Some(height) = ui.ctx().data(|d| d.get_temp::<f32>(key))
                    && !ui.is_rect_visible(Rect::from_min_size(
                        ui.next_widget_position(),
                        vec2(ui.available_width(), height),
                    ))
                {
                    ui.allocate_space(vec2(ui.available_width(), height));
                    ui.add_space(gap);
                    continue;
                }
                let row = ui.horizontal_top(|ui| {
                    let (avatar, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                    if !c.avatar.is_empty() && ui.is_rect_visible(avatar) {
                        widgets::paint_remote(
                            ui,
                            &c.avatar,
                            avatar,
                            side * 0.5,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else if ui.is_rect_visible(avatar) {
                        crate::ui::yt_feed::avatar(ui, avatar, &c.author, &[]);
                    }
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width().max(1.0));
                        ui.horizontal_wrapped(|ui| {
                            let label = RichText::new(&c.author)
                                .font(theme::semibold(13.0))
                                .color(theme::text());
                            if let Some(id) = &c.channel_id {
                                let name = ui
                                    .add(egui::Label::new(label).sense(Sense::click()))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let photo = widgets::named(
                                    ui.interact(
                                        avatar,
                                        ui.scope_id().with(("avatar", &c.id)),
                                        Sense::click(),
                                    ),
                                    &c.author,
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if name.clicked() || photo.clicked() {
                                    *input = Some(Input::Channel(id.clone()));
                                }
                            } else {
                                ui.label(label);
                            }
                            ui.label(
                                RichText::new(&c.published)
                                    .font(theme::regular(12.0))
                                    .color(theme::text_dim()),
                            );
                        });
                        ui.add(
                            egui::Label::new(
                                RichText::new(&c.text)
                                    .font(theme::regular(14.0))
                                    .color(theme::text()),
                            )
                            .wrap()
                            .selectable(true),
                        );
                        let can_reply = signed && *depth == 0 && c.reply_params.is_some();
                        if !c.likes.is_empty() || c.replies_token.is_some() || can_reply {
                            ui.horizontal_wrapped(|ui| {
                                if !c.likes.is_empty() {
                                    let (r, _) =
                                        ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
                                    widgets::icon_at(
                                        ui,
                                        r.center(),
                                        super::THUMBS_UP,
                                        15.0,
                                        theme::text(),
                                    );
                                    ui.label(
                                        RichText::new(&c.likes)
                                            .font(theme::regular(12.0))
                                            .color(theme::text_dim()),
                                    );
                                }
                                if can_reply
                                    && !state.sending
                                    && ui.link(crate::tr!("comment-reply")).clicked()
                                {
                                    *input = Some(Input::Reply(Some(c.id.clone())));
                                }
                                if let Some(token) = &c.replies_token {
                                    let label = if state.open.contains(&c.id) {
                                        crate::tr!("comment-hide-replies").to_owned()
                                    } else if c.replies.is_empty() {
                                        crate::tr!("yt-show-replies").to_owned()
                                    } else {
                                        crate::tr!("comment-reply-count", count = c.replies.clone())
                                    };
                                    let toggle = ui.link(label);
                                    super::super::dev::tour_target(ui, "replies", toggle.rect);
                                    if toggle.clicked() {
                                        log::debug!("YouTube replies toggled, opening={}", !state.open.contains(&c.id));
                                        *input = Some(Input::Toggle(c.id.clone(), token.clone()));
                                    }
                                }
                            });
                        }
                        if can_reply
                            && state.reply_to.as_ref() == Some(&c.id)
                            && let Some(params) = &c.reply_params
                        {
                            ui.add_enabled_ui(!state.sending, |ui| {
                                compose(ui, reply, params, Some(&c.id), input)
                            });
                        }
                        if state.open.contains(&c.id)
                            && let Some(replies) = state.threads.get(&c.id)
                        {
                            rows(ui, state, replies, input, reply, signed);
                        }
                    });
                });
                if stable {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(key, row.response.rect.height()));
                }
                ui.add_space(gap);
            }
            Node::More { token, label, .. } => {
                if state.pending.contains(token) {
                    ui.spinner();
                } else {
                    let name = if state.failed.contains(token) {
                        crate::tr!("comment-retry")
                    } else {
                        label
                    };
                    if ui.link(name).clicked() {
                        *input = Some(Input::Fetch(token.clone()));
                    }
                }
            }
        }
    }
}

/// Deliberately use the surrounding page's scroll area in Watch. Shorts
/// provides its own scroll area to the right of the active video.
pub(in crate::ui) fn show(app: &mut App, ui: &mut Ui) {
    let Some(watch) = &app.yt_watch else { return };
    let panel = &mut app.yt_comments;
    let st = &mut panel.state;
    let mut input = None;
    ui.add_space(12.0);
    let heading = if st.count.is_empty() {
        crate::tr!("player-comments")
    } else {
        &st.count
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(heading)
                .font(theme::bold(19.0))
                .color(theme::text()),
        );
        if !st.sending && st.sort.iter().all(Option::is_some) && st.sorting.is_none() {
            for (newest, name) in [
                (false, crate::tr!("comment-top")),
                (true, crate::tr!("comment-newest")),
            ] {
                if crate::ui::yt_feed::chip(ui, name, newest == st.newest).clicked()
                    && st.newest != newest
                {
                    input = Some(Input::Sort(newest));
                }
            }
        }
    });
    ui.add_space(14.0);
    let Some(initial) = &watch.comments else {
        ui.label(crate::tr!("yt-comments-unavailable"));
        return;
    };
    if st.video.as_ref() != Some(&watch.video_id)
        || st.load == Load::Failed && ui.link(crate::tr!("comment-retry")).clicked()
    {
        st.video = Some(watch.video_id.clone());
        st.load = Load::Loading;
        if let Some(req) = panel.load(format!("video:{}", watch.video_id), initial.clone()) {
            app.yt_request(req);
        }
        return;
    }
    if let Some(note) = &st.note {
        ui.label(note);
    }
    if st.load == Load::Loading || st.sorting.is_some() {
        ui.spinner();
        return;
    }
    if st.load == Load::Off {
        ui.label(crate::tr!("yt-comments-unavailable"));
        return;
    }
    if st.load == Load::Ready && st.root.is_empty() {
        ui.label(crate::tr!("comment-empty"));
    }
    if st.load == Load::Ready {
        if !app.logged_in {
            if ui.link(crate::tr!("comment-sign-in")).clicked() {
                app.start_sign_in(ui.ctx());
                return;
            }
        } else if let Some(params) = &st.create_params {
            ui.add_enabled_ui(!st.sending, |ui| {
                compose(ui, &mut st.draft, params, None, &mut input)
            });
        } else {
            ui.hyperlink_to(
                crate::tr!("yt-comment-web"),
                format!("https://www.youtube.com/watch?v={}", watch.video_id),
            );
        }
        ui.add_space(10.0);
    }
    let mut reply = std::mem::take(&mut st.reply_draft);
    rows(ui, st, &st.root, &mut input, &mut reply, app.logged_in);
    st.reply_draft = reply;
    let token = match input {
        Some(Input::Reply(id)) => {
            if st.reply_to != id {
                st.reply_draft.clear();
            }
            st.reply_to = id;
            return;
        }
        Some(Input::Post(params, thread)) => {
            if st.sending || !app.logged_in {
                return;
            }
            let reply = thread.is_some();
            let text = if reply { &st.reply_draft } else { &st.draft }
                .trim()
                .to_owned();
            if text.is_empty() {
                return;
            }
            st.sending = true;
            st.note = None;
            panel.sequence += 1;
            let lane = panel.sequence;
            panel.pending.insert(
                lane,
                thread.map_or_else(|| "posted".to_owned(), |id| format!("replied:{id}")),
            );
            app.yt_request(Req::YtPost {
                lane,
                params,
                text,
                reply,
            });
            return;
        }
        Some(Input::Channel(id)) => {
            app.actions
                .push(crate::ui::Action::Go(crate::ui::Page::YtBrowse(
                    crate::yt::Section::Channel(id),
                )));
            return;
        }
        Some(Input::Sort(newest)) => {
            let Some(token) = st.sort[usize::from(newest)].clone() else {
                return;
            };
            st.sorting = Some(token.clone());
            st.newest = newest;
            st.note = None;
            // A late reply to an expanded thread belongs to the previous sort.
            st.pending.clear();
            panel.pending.clear();
            token
        }
        Some(Input::Toggle(id, token)) => {
            if st.open.remove(&id) {
                return;
            }
            st.open.insert(id.clone());
            if st.threads.contains_key(&id) {
                return;
            }
            st.threads.insert(
                id,
                vec![Node::More {
                    token: token.clone(),
                    label: crate::tr!("comment-more-replies").into(),
                    depth: 1,
                }],
            );
            token
        }
        Some(Input::Fetch(token)) => token,
        None => return,
    };
    if let Some(req) = panel.load(token.clone(), token) {
        app.yt_request(req);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconfirmed_post_never_clears_draft() {
        let mut panel = Panel::default();
        panel.state.draft = "draft".into();
        panel.state.sending = true;
        panel.pending.insert(1, "posted".into());
        panel.receive(
            1,
            Some(serde_json::json!({"actions":[{"toast":{"contents":{}}}]})),
        );
        assert_eq!(panel.state.draft, "draft");
        assert!(!panel.state.sending);
        panel.pending.insert(2, "posted".into());
        panel.receive(2,Some(serde_json::json!({"actions":[{"createCommentAction":{"contents":{"commentRenderer":{}}}}]})));
        assert!(panel.state.draft.is_empty());
    }

    #[test]
    fn reversed_replies_keep_independent_pending_and_retry_states() {
        let mut panel = Panel::default();
        let a = "first".to_owned();
        let b = "second".to_owned();
        assert!(panel.load(a.clone(), a.clone()).is_some());
        assert!(panel.load(a.clone(), a.clone()).is_none());
        assert!(panel.load(b.clone(), b.clone()).is_some());
        panel.receive(2, None);
        assert!(panel.state.failed.contains(&b));
        assert!(panel.state.pending.contains(&a));
        panel.receive(1, Some(serde_json::json!({})));
        assert!(panel.state.pending.is_empty());
        assert!(panel.load(b.clone(), b.clone()).is_some());
        panel.receive(2, None);
        assert!(!panel.state.failed.contains(&b));
    }
}
