//! Animate the contents as the viewport changes. Windows is still responsible
//! for maximizing, snapping, restoring and keeping the taskbar clear.
use crate::theme;
use egui::{Context, Id, Rect, Vec2, pos2, vec2};

#[derive(Clone, Copy)]
struct Resize {
    from: Vec2,
    to: Vec2,
    since: f64,
    maximized: bool,
}

impl Resize {
    fn sample(&self, now: f64, duration: f64) -> Vec2 {
        if duration <= 0. || now - self.since >= duration {
            return self.to;
        }
        let t = ((now - self.since) / duration).clamp(0., 1.) as f32;
        egui::lerp(self.from..=self.to, 1. - (1. - t).powi(3))
    }

    fn update(&mut self, target: Vec2, maximized: bool, now: f64, duration: f64) -> Vec2 {
        if target != self.to {
            let previous = self.sample(now, duration);
            let jump = maximized != self.maximized || (self.to - target).abs().max_elem() >= 80.;
            // Keep small incremental edge drags locked to the pointer. Bound
            // the initial offset on large jumps between monitors.
            let limit = target * 0.18;
            let delta = (previous - target).clamp(-limit, limit);
            let from = if jump { target + delta } else { target };
            *self = Self {
                from,
                to: target,
                since: now,
                maximized,
            };
        }
        self.maximized = maximized;
        self.sample(now, duration)
    }
}

/// Return a per-frame inset. The page and the WebView share the same clock.
pub(super) fn tick(ctx: &Context, enabled: bool) -> Vec2 {
    let (now, maximized) = ctx.input(|i| (i.time, i.viewport().maximized.unwrap_or_default()));
    let target = ctx.content_rect().size();
    let duration = if !enabled || theme::anim_off() {
        0.
    } else {
        theme::secs(0.22)
    };
    let size = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_insert_with(Id::unique("window-motion"), || Resize {
            from: target,
            to: target,
            since: now,
            maximized,
        });
        let size = state.update(target, maximized, now, duration);
        if duration == 0. {
            state.from = target;
        }
        size
    });
    if size != target {
        ctx.request_repaint();
    }
    // During a restore the outgoing page extends beyond the new clip.
    (target - size) * 0.5
}

pub(super) fn page(rect: Rect, inset: Vec2) -> Rect {
    let limit = rect.size().max(Vec2::ZERO) * 0.14;
    let delta = inset.clamp(-limit, limit);
    Rect::from_min_max(rect.min + vec2(delta.x, 0.), rect.max - delta)
}

/// Store the inline player's normalized bounds so a change of monitor size
/// between frames cannot put the first enlarged video outside the viewport.
pub(super) fn player(ctx: &Context, inline: Rect, full: bool) -> (Rect, f32) {
    let screen = ctx.content_rect();
    let id = Id::unique("inline-video-bounds");
    let small = if !full && screen.is_positive() {
        let rect = inline.intersect(screen);
        if rect.is_positive() {
            let relative = Rect::from_min_max(
                ((rect.min - screen.min) / screen.size()).to_pos2(),
                ((rect.max - screen.min) / screen.size()).to_pos2(),
            );
            ctx.data_mut(|d| d.insert_temp(id, relative));
        }
        inline
    } else {
        let r = ctx
            .data(|d| d.get_temp::<Rect>(id))
            .unwrap_or(Rect::from_min_max(pos2(0.1, 0.1), pos2(0.9, 0.9)));
        Rect::from_min_max(
            screen.min + r.min.to_vec2() * screen.size(),
            screen.min + r.max.to_vec2() * screen.size(),
        )
    };
    let t = theme::anim_bool_linear(ctx, "video-expand", full, 0.23).clamp(0., 1.);
    let amount = t * t * (3. - 2. * t);
    let rect = Rect::from_min_max(
        small.min.lerp(screen.min, amount),
        small.max.lerp(screen.max, amount),
    );
    (rect, amount)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maximize_reverses_from_current_frame_and_finishes_exactly() {
        let a = vec2(1200., 780.);
        let b = vec2(1400., 850.);
        let mut state = Resize {
            from: a,
            to: a,
            since: 0.,
            maximized: false,
        };
        assert_eq!(state.update(b, true, 1., 0.22), a);
        let midway = state.update(b, true, 1.09, 0.22);
        assert!(midway.x > a.x && midway.x < b.x);
        assert_eq!(state.update(a, false, 1.09, 0.22), midway);
        assert_eq!(state.update(a, false, 1.32, 0.22), a);
        assert_eq!(state.update(b, true, 1.4, 0.), b);
        assert_eq!(
            state.update(b + Vec2::splat(2.), true, 1.6, 0.22),
            b + Vec2::splat(2.)
        );
    }

    #[test]
    fn extreme_window_changes_never_collapse_the_page() {
        let r = Rect::from_min_size(pos2(248., 56.), vec2(480., 280.));
        for d in [-2000., 2000.] {
            let animated = page(r, Vec2::splat(d));
            assert!(animated.is_positive());
            assert_eq!(animated.top(), r.top());
            assert_eq!(animated.center().x, r.center().x);
        }
        assert_eq!(page(r, Vec2::ZERO), r);
    }
}
