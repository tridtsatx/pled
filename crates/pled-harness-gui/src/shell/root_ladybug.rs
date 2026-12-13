//! The shell's side of the ladybug easter egg: deciding at a turn end whether it walks.

use gpui::Context;
use pled_harness_types::time::now_ms;

use crate::ladybug;

use super::layout::ActiveView;
use super::root::Shell;

impl Shell {
    /// A turn ended normally: maybe let the ladybug walk the composer's border. Rare by
    /// design: only with the switch on, at most once in three days, one turn end in ten.
    pub(super) fn on_turn_completed(&mut self, cx: &mut Context<Self>) {
        // Nobody sees the composer behind the settings or the context page.
        if !matches!(self.active_view, ActiveView::Chat) {
            return;
        }
        let enabled = self.app.read(cx).core.config.ui.easter_eggs && !cx.reduce_motion();
        let now = now_ms();
        if !ladybug::due(enabled, self.ladybug_shown_ms, now) || !ladybug::rolled(ladybug::random())
        {
            return;
        }
        self.ladybug_shown_ms = Some(now);
        self.app.read(cx).persist_ladybug_shown(now);
        self.composer
            .update(cx, |composer, cx| composer.show_ladybug(cx));
    }
}
