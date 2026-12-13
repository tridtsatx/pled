//! The Fusion row's Lead and Sidekick selectors as pure state: which models each
//! half can take, what is picked, which half has the keyboard. Shared by the GUI
//! picker and the TUI palette, which draw it their own way.

use pled_harness_i18n::t;
use pled_harness_types::{FusionChoice, FusionPick, ModelInfo, ModelRoute};

use super::fusion::{default_fusion_choice, fusion_entry, fusion_selectable_models};

#[cfg(test)]
#[path = "fusion_selectors_tests.rs"]
mod fusion_selectors_tests;

/// One of the two selectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FusionHalf {
    Lead,
    Sidekick,
}

impl FusionHalf {
    pub fn label(self) -> String {
        match self {
            FusionHalf::Lead => t!("app-fusion-lead"),
            FusionHalf::Sidekick => t!("app-fusion-sidekick"),
        }
    }

    pub fn hint(self) -> String {
        match self {
            FusionHalf::Lead => t!("app-fusion-lead-hint"),
            FusionHalf::Sidekick => t!("app-fusion-sidekick-hint"),
        }
    }

    fn other(self) -> Self {
        match self {
            FusionHalf::Lead => FusionHalf::Sidekick,
            FusionHalf::Sidekick => FusionHalf::Lead,
        }
    }
}

/// Both selectors. Picks are routes, not indices, so a refreshed catalog keeps
/// them whenever the model is still listed. Rebuilt only on catalog changes.
#[derive(Clone, Debug, PartialEq)]
pub struct FusionSelectors {
    provider: Option<String>,
    options: Vec<ModelRoute>,
    lead: Option<ModelRoute>,
    sidekick: Option<ModelRoute>,
    focus: FusionHalf,
}

impl Default for FusionSelectors {
    fn default() -> Self {
        Self {
            provider: None,
            options: Vec::new(),
            lead: None,
            sidekick: None,
            focus: FusionHalf::Lead,
        }
    }
}

impl FusionSelectors {
    /// Selectors over `models`' Fusion provider, preselected from `current` (the
    /// session already in Fusion) or a frontier lead with an automatic sidekick.
    pub fn new(models: &[ModelInfo], current: Option<&FusionPick>) -> Self {
        let mut selectors = Self::default();
        selectors.reseed(models, current);
        selectors
    }

    /// Recomputes the options and puts the picks back on `current` / the defaults.
    pub fn reseed(&mut self, models: &[ModelInfo], current: Option<&FusionPick>) {
        self.rebuild_options(models);
        let Some(provider) = self.provider.as_deref() else {
            self.lead = None;
            self.sidekick = None;
            return;
        };
        let defaults = default_fusion_choice(models, provider);
        self.lead = current
            .map(|pick| pick.lead.clone())
            .filter(|route| self.listed(route))
            .or(defaults.lead);
        self.sidekick = current
            .map(|pick| pick.sidekick.clone())
            .filter(|route| self.listed(route))
            .or(defaults.sidekick);
    }

    /// The catalog changed: new options, the user's picks kept where still listed.
    pub fn refresh(&mut self, models: &[ModelInfo], current: Option<&FusionPick>) {
        let (lead, sidekick) = (self.lead.take(), self.sidekick.take());
        let keep_auto = lead.is_some() && sidekick.is_none();
        self.reseed(models, current);
        if let Some(route) = lead.filter(|route| self.listed(route)) {
            self.lead = Some(route);
        }
        if keep_auto {
            self.sidekick = None;
        } else if let Some(route) = sidekick.filter(|route| self.listed(route)) {
            self.sidekick = Some(route);
        }
    }

    fn rebuild_options(&mut self, models: &[ModelInfo]) {
        self.provider = fusion_entry(models).map(|entry| entry.route.provider.clone());
        self.options = match &self.provider {
            Some(provider) => fusion_selectable_models(models, provider)
                .into_iter()
                .map(|model| model.route.clone())
                .collect(),
            None => Vec::new(),
        };
    }

    fn listed(&self, route: &ModelRoute) -> bool {
        self.options.contains(route)
    }

    pub fn focus(&self) -> FusionHalf {
        self.focus
    }

    pub fn set_focus(&mut self, half: FusionHalf) {
        self.focus = half;
    }

    pub fn toggle_focus(&mut self) {
        self.focus = self.focus.other();
    }

    pub fn pick(&self, half: FusionHalf) -> Option<&ModelRoute> {
        match half {
            FusionHalf::Lead => self.lead.as_ref(),
            FusionHalf::Sidekick => self.sidekick.as_ref(),
        }
    }

    /// At least one model to cycle through, alongside the automatic sidekick.
    pub fn steppable(&self) -> bool {
        !self.options.is_empty()
    }

    /// Moves `half` through the models, wrapping; the sidekick also offers auto.
    pub fn step(&mut self, half: FusionHalf, forward: bool) {
        if self.options.is_empty() {
            return;
        }
        let auto = half == FusionHalf::Sidekick;
        let len = self.options.len() + usize::from(auto);
        let at = self
            .pick(half)
            .and_then(|route| self.options.iter().position(|o| o == route))
            .or(auto.then_some(len - 1));
        let next = match at {
            Some(ix) if forward => (ix + 1) % len,
            Some(ix) => (ix + len - 1) % len,
            None => 0,
        };
        let route = self.options.get(next).cloned();
        match half {
            FusionHalf::Lead => self.lead = route,
            FusionHalf::Sidekick => self.sidekick = route,
        }
    }

    /// Steps the half that has the keyboard.
    pub fn step_focused(&mut self, forward: bool) {
        self.step(self.focus, forward);
    }

    /// What confirming asks the daemon for; the unpicked sidekick follows its role.
    /// No choice is available until the catalog has a selectable lead.
    pub fn choice(&self) -> Option<FusionChoice> {
        Some(FusionChoice {
            provider: self.provider.clone(),
            lead: Some(self.lead.clone()?),
            sidekick: self.sidekick.clone(),
        })
    }
}
