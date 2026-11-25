//! Plays the strip for the daemon and the studio preview: [`Player::show`], then [`Player::render`],
//! then sleep until [`Player::next_due`].

use std::collections::HashSet;
use std::time::{Duration, Instant};

use opennexus_core::{AppConfig, ElementKind, Profile, ViewState};
use opennexus_render::{Live, Renderer, StripImage, WidgetContent};

use crate::Manifest;
use crate::runtime::Widgets;

const FILE_CHECK_INTERVAL: Duration = Duration::from_secs(1);

pub struct Player {
    renderer: Renderer,
    widgets: Widgets,
    epoch: Instant,
    profile: Option<usize>,
    frame_due: Option<Instant>,
    files_checked: Option<Instant>,
}

impl Player {
    pub fn new(widgets: Widgets, app: &AppConfig, now: Instant) -> Self {
        let mut player = Self {
            renderer: Renderer::new(),
            widgets,
            epoch: now,
            profile: None,
            frame_due: None,
            files_checked: None,
        };
        player.apply(app);
        player
    }

    /// Reads the OS reduce-motion setting again when the app follows it. Widgets restart only if the
    /// result changed.
    pub fn apply(&mut self, app: &AppConfig) {
        self.widgets.apply(app);
        self.renderer.animate = !app
            .reduce_motion
            .resolve(opennexus_platform::system_reduced_motion);
    }

    /// Widgets whose settings did not change are kept, unless a plugin folder changed: that restarts
    /// them all and returns true.
    pub fn reload(&mut self, app: &AppConfig, profile: &Profile) -> bool {
        self.renderer.clear_image_cache();
        let rescanned = self.widgets.rescan_if_changed();
        self.apply(app);
        self.sync(profile);
        rescanned
    }

    /// An edit may follow a new image file, so the next [`Player::files_changed`] looks at once.
    pub fn sync(&mut self, profile: &Profile) {
        self.widgets.sync(profile);
        self.files_checked = None;
    }

    pub fn restart(&mut self) {
        self.widgets.clear();
    }

    pub fn rescan_plugins(&mut self) {
        self.widgets.rescan();
    }

    pub fn manifests(&self) -> Vec<(Manifest, bool)> {
        self.widgets.manifests()
    }

    /// True if time or a new widget changed the picture. A screen switch alone is not reported, so
    /// callers redraw after one anyway.
    pub fn show(&mut self, profile: &Profile, view: ViewState, now: Instant) -> bool {
        if self
            .profile
            .replace(view.profile)
            .is_some_and(|p| p != view.profile)
        {
            self.widgets.clear();
        }
        let created = self.widgets.ensure_screen(profile, view.screen, now);
        let ticked = self.widgets.tick(view.screen, now);
        let next_frame = self.frame_due.is_some_and(|t| now >= t);
        if next_frame {
            self.frame_due = None;
        }
        created | ticked | next_frame
    }

    /// None: the picture stays as it is. `animating`: someone can see the strip, so background frames count.
    pub fn next_due(
        &mut self,
        profile: &Profile,
        view: ViewState,
        now: Instant,
        animating: bool,
    ) -> Option<Instant> {
        self.frame_due = None;
        if animating {
            self.renderer.set_clock(now - self.epoch);
            self.frame_due = self.renderer.next_frame_in(profile, view).map(|d| now + d);
        }
        [self.widgets.next_due(view.screen), self.frame_due]
            .into_iter()
            .flatten()
            .min()
    }

    pub fn render(&mut self, profile: &Profile, view: ViewState, now: Instant) -> &StripImage {
        self.renderer.set_clock(now - self.epoch);
        self.renderer.live = Live::default();
        let widgets = &mut self.widgets;
        self.renderer.render_with(profile, view, &mut |i, w, h| {
            widgets.content(view.screen, i, w, h)
        })
    }

    pub fn render_rgb(
        &mut self,
        profile: &Profile,
        view: ViewState,
        live: Live,
        now: Instant,
        out: &mut [u8],
    ) {
        self.renderer.set_clock(now - self.epoch);
        self.renderer.live = live;
        let widgets = &mut self.widgets;
        self.renderer.render_rgb_with(
            profile,
            view,
            &mut |i, w, h| widgets.content(view.screen, i, w, h),
            out,
        );
    }

    pub fn render_still(&mut self, profile: &Profile, view: ViewState) -> &StripImage {
        let animate = std::mem::replace(&mut self.renderer.animate, false);
        self.renderer.live = Live::default();
        self.renderer
            .render_with(profile, view, &mut |_, _, _| WidgetContent::Missing);
        self.renderer.animate = animate;
        self.renderer.picture()
    }

    /// Each widget is a one-off instance with default settings, whatever `profile` says; the running
    /// ones are left alone.
    pub fn render_sample(&mut self, profile: &Profile, view: ViewState) -> &StripImage {
        self.renderer.live = Live::default();
        let widgets = &mut self.widgets;
        self.renderer
            .render_with(profile, view, &mut |i, w, h| match profile.screens[view.screen]
                .elements
                .get(i)
                .map(|e| &e.kind)
            {
                Some(ElementKind::Widget { plugin, .. }) => widgets.render_alone(plugin, w, h),
                _ => WidgetContent::Missing,
            })
    }

    pub fn touch(&mut self, view: ViewState, element: usize, hold: bool, x: u32, now: Instant) -> bool {
        self.widgets.touch(view.screen, element, hold, x, now)
    }

    pub fn wake(&mut self, owners: &HashSet<u64>, now: Instant) {
        self.widgets.wake(owners, now);
    }

    /// For callers not told about file changes (the studio). Looks at the disk at most once per
    /// [`FILE_CHECK_INTERVAL`], and only when called.
    pub fn files_changed(&mut self, now: Instant) -> bool {
        if self.files_checked.is_some_and(|t| now < t + FILE_CHECK_INTERVAL) {
            return false;
        }
        self.files_checked = Some(now);
        self.renderer.forget_changed_images()
    }
}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player").finish_non_exhaustive()
    }
}
