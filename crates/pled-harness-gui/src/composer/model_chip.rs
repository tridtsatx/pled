//! What the composer's model chip shows besides the model's name: the provider's
//! brand icon, and — while the provider's discount window is running — a flame
//! with the discount and when it ends.
//!
//! The window is a pure function of the clock, so nothing ticks: when a model
//! with a promo is selected one timer is armed for the next boundary (the
//! window's start or end), fires once, redraws and arms the next. A model without
//! a promo arms nothing, and selecting another model drops the armed timer.

use std::time::Duration;

use chrono::Local;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, EntityId, SharedString, Task, div, px};
use pled_harness_i18n::t;
use pled_harness_types::Promo;

use crate::icons::provider_icon;
use crate::theme::Theme;

use super::Composer;

/// The model chip's extras and the timer that keeps its promo part current.
#[derive(Default)]
pub(super) struct ModelBadge {
    /// `pled_harness_types::brand::icon_key` of the model's provider; `None` draws the
    /// neutral cloud.
    pub(super) icon: Option<&'static str>,
    pub(super) promo: Option<Promo>,
    /// Tooltip lines while the session runs in Fusion: what each half is and does.
    pub(super) fusion_tip: Option<Vec<SharedString>>,
    /// The armed one-shot wake; dropping it cancels it.
    wake: Option<Task<()>>,
}

fn now_secs() -> i64 {
    i64::try_from(pled_harness_types::now_ms() / 1000).unwrap_or(0)
}

impl Composer {
    /// Sets the provider icon and the promo window of the selected model.
    pub fn set_model_badge(
        &mut self,
        icon: Option<&'static str>,
        promo: Option<Promo>,
        cx: &mut Context<Self>,
    ) {
        if self.model_badge.icon == icon && self.model_badge.promo == promo {
            return;
        }
        let promo_changed = self.model_badge.promo != promo;
        self.model_badge.icon = icon;
        self.model_badge.promo = promo;
        if promo_changed {
            self.arm_promo_wake(cx);
        }
        cx.notify();
    }

    /// Sets the Fusion tooltip of the chip (`None` when Fusion is off).
    pub fn set_model_fusion_tip(&mut self, tip: Option<Vec<SharedString>>, cx: &mut Context<Self>) {
        if self.model_badge.fusion_tip != tip {
            self.model_badge.fusion_tip = tip;
            cx.notify();
        }
    }

    /// Arms one timer for the promo's next boundary, replacing any armed one.
    fn arm_promo_wake(&mut self, cx: &mut Context<Self>) {
        self.model_badge.wake = None;
        let Some(promo) = &self.model_badge.promo else {
            return;
        };
        let now = now_secs();
        // A second past the edge, so the redraw lands on the new side of it.
        let wait = u64::try_from(promo.phase(now).next_boundary() - now).unwrap_or(0) + 1;
        self.model_badge.wake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(wait))
                .await;
            let _ = this.update(cx, |composer, cx| {
                composer.arm_promo_wake(cx);
                cx.notify();
            });
        }));
    }
}

/// Widest the chip grows while it shows a Fusion pair; the label then ends in an ellipsis.
pub(super) const FUSION_CHIP_MAX_WIDTH: f32 = 340.0;

/// The Fusion chip's tooltip: both full routes and what each half does.
pub fn fusion_tooltip(pick: &pled_harness_types::FusionPick) -> Vec<SharedString> {
    vec![
        t!("composer-fusion-tip-lead", model = pick.lead.to_string()).into(),
        t!(
            "composer-fusion-tip-sidekick",
            model = pick.sidekick.to_string()
        )
        .into(),
    ]
}

/// The chip's content: icon, name, and the flame while the window runs.
pub(super) fn content(
    label: &SharedString,
    badge: &ModelBadge,
    entity_id: EntityId,
    theme: &Theme,
    cx: &App,
) -> AnyElement {
    let icon = provider_icon(badge.icon, theme.fg_dim, px(14.0));
    let promo = badge.promo.as_ref().and_then(|promo| {
        let view = crate::promo::view(promo, now_secs(), &Local);
        let text = view.chip_text.clone()?;
        Some(crate::promo::badge(
            ("composer-model-promo", entity_id),
            &view,
            text,
            cx,
        ))
    });
    // `min_w_0` lets the row shrink under the button's `max_w`, so a long Fusion
    // pair ends in an ellipsis instead of running over the effort button.
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s6)
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .child(icon)
        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
        .children(promo)
        .into_any_element()
}
