//! What the model picker lists: the catalog under the current query and
//! filters ([`Catalog`]), the rows one scope shows ([`Catalog::rows`]) and the
//! sidebar of scopes ([`Catalog::sidebar`]).
//!
//! The sidebar reads `Roles`, `All models`, `Favourites`, then the providers
//! that are signed in, then the ones that need a sign-in. Its counts follow the
//! query and the filters, so a search shows where its matches are. A provider
//! that needs a sign-in lists nothing: its scope is the sign-in.

use pled_harness_i18n::t;
use pled_harness_types::{AuthState, ModelInfo, ProviderAuthInfo};

use crate::state::AppState;
use crate::ui::model_catalog::{Flags, fuzzy_score};
use crate::ui::model_palette::{ModelPalette, RECENT_CAP, Row};

/// What the palette reads from the app. Borrowed, so building rows costs no
/// copy of the catalog.
pub struct Sources<'a> {
    pub models: &'a [ModelInfo],
    pub flags: &'a Flags,
    pub auth: &'a [ProviderAuthInfo],
    /// Most recent first, `provider/model` keys.
    pub recent: &'a [String],
    /// Roles holding a model, and how many there are.
    pub roles: (usize, usize),
    /// Current config/session restriction, read again for every frame.
    pub zdr_only: bool,
    pub strict_zdr: bool,
}

impl<'a> Sources<'a> {
    pub fn of(state: &'a AppState) -> Self {
        Self {
            models: &state.models,
            flags: &state.model_flags,
            auth: &state.auth_providers,
            recent: &state.recent_models,
            roles: crate::ui::model_palette_roles::assigned_count(state),
            zdr_only: state.zdr_active() || state.config.privacy.zdr_only,
            strict_zdr: state.config.privacy.zdr_only,
        }
    }

    pub fn auth_for(&self, provider: &str) -> Option<&'a ProviderAuthInfo> {
        self.auth.iter().find(|info| info.id == provider)
    }
}

/// One sidebar entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    Roles,
    #[default]
    All,
    Favourites,
    /// One provider, by its auth/provider id.
    Provider(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SideRow {
    Entry(SideEntry),
    /// The rule between the fixed scopes, the signed-in providers and the
    /// ones that need a sign-in.
    Separator,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideEntry {
    pub scope: Scope,
    pub label: String,
    /// The right-hand annotation: a model count, `n/m` for Roles, empty for
    /// a provider that needs a sign-in.
    pub annotation: String,
    /// `false`: a provider that needs a sign-in, drawn dim with a hollow dot.
    pub signed_in: bool,
    /// Nothing under the current query (drawn dim, still selectable).
    pub empty: bool,
}

/// The catalog under the palette's query and filters.
pub struct Catalog<'a> {
    /// Models of signed-in providers that pass the filters and match.
    entries: Vec<Entry<'a>>,
    /// The recent routes that matched, most recent first, capped.
    recent: Vec<usize>,
    /// Every provider the sidebar names: (id, signed in), alphabetical.
    providers: Vec<(&'a str, bool)>,
    searching: bool,
    roles: (usize, usize),
}

struct Entry<'a> {
    model: &'a ModelInfo,
    score: i32,
    favorite: bool,
}

impl<'a> Catalog<'a> {
    /// Filter by kind tab, capability, ZDR and query; providers that need a
    /// sign-in contribute no models.
    pub fn build(palette: &ModelPalette, src: &Sources<'a>) -> Self {
        let query = palette.query.trim();
        let mut providers: Vec<(&'a str, bool)> = Vec::new();
        let ids = src
            .auth
            .iter()
            .map(|info| info.id.as_str())
            .chain(src.models.iter().map(|m| m.route.provider.as_str()));
        for id in ids {
            if !providers.iter().any(|(known, _)| *known == id) {
                providers.push((id, signed_in(src.auth_for(id))));
            }
        }
        providers.sort_by(|a, b| a.0.cmp(b.0));
        let mut entries = Vec::new();
        for model in src.models {
            let provider = model.route.provider.as_str();
            if !signed_in(src.auth_for(provider))
                || palette.kind.is_some_and(|kind| model.kind != kind)
                || !palette.capability.keeps(model)
            {
                continue;
            }
            let key = model.route.to_string();
            let flags = src.flags.get(&key).copied().unwrap_or_default();
            if (palette.zdr_only || src.zdr_only || src.strict_zdr)
                && !flags.allows_zdr(model.privacy.zdr, src.strict_zdr)
            {
                continue;
            }
            let label = src
                .auth_for(provider)
                .map_or(provider, |info| info.display_name.as_str());
            let Some(score) = [model.display_name.as_str(), key.as_str(), label]
                .iter()
                .filter_map(|text| fuzzy_score(query, text))
                .max()
            else {
                continue;
            };
            entries.push(Entry {
                model,
                score,
                favorite: flags.favorite,
            });
        }
        // Provider order, then favourites, then name: the order every list
        // falls back on. A search re-sorts by score on top of it.
        let rank = |provider: &str| providers.iter().position(|(id, _)| *id == provider);
        entries.sort_by(|a, b| {
            rank(&a.model.route.provider)
                .cmp(&rank(&b.model.route.provider))
                .then_with(|| b.favorite.cmp(&a.favorite))
                .then_with(|| a.model.display_name.cmp(&b.model.display_name))
                .then_with(|| a.model.route.model.cmp(&b.model.route.model))
        });
        let searching = !query.is_empty();
        if searching {
            entries.sort_by_key(|e| std::cmp::Reverse(e.score));
        }
        let recent = src
            .recent
            .iter()
            .filter_map(|key| {
                let (provider, id) = key.split_once('/')?;
                entries
                    .iter()
                    .position(|e| e.model.route.provider == provider && e.model.route.model == id)
            })
            .take(RECENT_CAP)
            .collect();
        Self {
            entries,
            recent,
            providers,
            searching,
            roles: src.roles,
        }
    }

    /// The rows `scope` lists. All: the recent routes, a rule, then the rest
    /// (a search ranks everything as one list). Favourites: the favourites.
    /// A provider: its models. Roles lists roles, not rows.
    pub fn rows(&self, scope: &Scope) -> Vec<Row<'a>> {
        let model = |entry: &Entry<'a>, recent: bool, qualified: bool| Row::Model {
            model: entry.model,
            recent,
            qualified,
        };
        match scope {
            Scope::Roles => Vec::new(),
            Scope::All if self.searching || self.recent.is_empty() => {
                self.entries.iter().map(|e| model(e, false, true)).collect()
            }
            Scope::All => {
                let mut rows: Vec<Row<'a>> = self
                    .recent
                    .iter()
                    .map(|at| model(&self.entries[*at], true, true))
                    .collect();
                let rest: Vec<Row<'a>> = self
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| !self.recent.contains(at))
                    .map(|(_, e)| model(e, false, true))
                    .collect();
                if !rest.is_empty() {
                    rows.push(Row::Separator);
                    rows.extend(rest);
                }
                rows
            }
            Scope::Favourites => self
                .entries
                .iter()
                .filter(|e| e.favorite)
                .map(|e| model(e, false, true))
                .collect(),
            Scope::Provider(id) => self
                .entries
                .iter()
                .filter(|e| e.model.route.provider == *id)
                .map(|e| model(e, false, false))
                .collect(),
        }
    }

    /// Models `scope` lists (a recent route counted once).
    pub fn count(&self, scope: &Scope) -> usize {
        match scope {
            Scope::Roles => 0,
            Scope::All => self.entries.len(),
            Scope::Favourites => self.entries.iter().filter(|e| e.favorite).count(),
            Scope::Provider(id) => self
                .entries
                .iter()
                .filter(|e| e.model.route.provider == *id)
                .count(),
        }
    }

    /// Whether `provider` is signed in (a provider with no auth record is).
    pub fn signed_in(&self, provider: &str) -> bool {
        self.providers
            .iter()
            .find(|(id, _)| *id == provider)
            .is_none_or(|(_, signed_in)| *signed_in)
    }

    /// The first provider that needs a sign-in, where `/login` lands.
    pub fn first_sign_in(&self) -> Option<Scope> {
        self.providers
            .iter()
            .find(|(_, signed_in)| !signed_in)
            .map(|(id, _)| Scope::Provider(id.to_string()))
    }

    /// The sidebar, top to bottom.
    pub fn sidebar(&self) -> Vec<SideRow> {
        let counted = |scope: Scope, label: &str| {
            let count = self.count(&scope);
            SideRow::Entry(SideEntry {
                scope,
                label: label.to_string(),
                annotation: count.to_string(),
                signed_in: true,
                empty: self.searching && count == 0,
            })
        };
        let (held, roles) = self.roles;
        let mut side = vec![
            SideRow::Entry(SideEntry {
                scope: Scope::Roles,
                label: t!("tui-models-scope-roles"),
                annotation: format!("{held}/{roles}"),
                signed_in: true,
                empty: self.searching,
            }),
            counted(Scope::All, &t!("tui-models-scope-all")),
            counted(Scope::Favourites, &t!("tui-models-scope-favourites")),
        ];
        for want in [true, false] {
            let section: Vec<SideRow> = self
                .providers
                .iter()
                .filter(|(_, signed_in)| *signed_in == want)
                .map(|(id, signed_in)| match signed_in {
                    true => counted(Scope::Provider(id.to_string()), id),
                    false => SideRow::Entry(SideEntry {
                        scope: Scope::Provider(id.to_string()),
                        label: id.to_string(),
                        annotation: String::new(),
                        signed_in: false,
                        empty: true,
                    }),
                })
                .collect();
            if !section.is_empty() {
                side.push(SideRow::Separator);
                side.extend(section);
            }
        }
        side
    }
}

/// The scope `delta` entries from `current` in `side`, clamped at the ends.
/// A scope the sidebar no longer names starts from `All`.
pub fn step_scope(side: &[SideRow], current: &Scope, delta: isize) -> Scope {
    let scopes: Vec<&Scope> = side
        .iter()
        .filter_map(|row| match row {
            SideRow::Entry(entry) => Some(&entry.scope),
            SideRow::Separator => None,
        })
        .collect();
    let at = scopes
        .iter()
        .position(|scope| *scope == current)
        .or_else(|| scopes.iter().position(|scope| **scope == Scope::All))
        .unwrap_or(0) as isize;
    let last = scopes.len() as isize - 1;
    scopes
        .get((at + delta).clamp(0, last.max(0)) as usize)
        .map_or(Scope::All, |scope| (*scope).clone())
}

/// No auth record (a config-only provider) counts as signed in.
fn signed_in(auth: Option<&ProviderAuthInfo>) -> bool {
    auth.is_none_or(|info| info.state == AuthState::Configured)
}
